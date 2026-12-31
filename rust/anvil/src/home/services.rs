//! Audio and media commands run on a worker, with snapshots delivered to Home.
pub(super) mod spotify;
mod sources;
pub(super) use sources::preview_source;

use std::{
    process::Command,
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use smithay::{
    input::keyboard::Keysym,
    reexports::calloop::channel::{channel, Event},
};

use super::status::VolumeNotice;
use crate::{state::Backend, AnvilState};

#[derive(Clone, Copy, Debug)]
pub(crate) enum VolumeKey {
    Up,
    Down,
    Mute,
}

impl VolumeKey {
    pub(crate) fn from_keysym(sym: Keysym) -> Option<Self> {
        match sym {
            Keysym::XF86_AudioRaiseVolume => Some(Self::Up),
            Keysym::XF86_AudioLowerVolume => Some(Self::Down),
            Keysym::XF86_AudioMute => Some(Self::Mute),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Audio {
    Output,
    Input,
}

// GNOME's amplified limit is PulseAudio's +11 dB UI maximum. Its native
// value is 99957/65536, which rounds to 153% on the mixer and in pactl.
const AMPLIFIED_PERCENT: u16 = 153;
const AMPLIFIED_PULSE: &str = "99957";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(super) enum VolumeChange {
    Up,
    Down,
    Set(u16),
}

impl Audio {
    pub(super) fn limit(self) -> u16 {
        match self {
            Self::Output => AMPLIFIED_PERCENT,
            Self::Input => 100,
        }
    }

    pub(super) fn fraction(self, level: u16) -> f64 {
        f64::from(level.min(self.limit())) / f64::from(self.limit())
    }

    fn next_level(self, level: u16, change: VolumeChange) -> u16 {
        // Land on normal volume before crossing it in either direction.
        match change {
            VolumeChange::Up if level >= self.limit() => level,
            VolumeChange::Up if level < 100 => (level + 5).min(100),
            VolumeChange::Up => (level + 5).min(self.limit()),
            VolumeChange::Down if level > 100 => (level - 5).max(100).min(self.limit()),
            VolumeChange::Down => level.saturating_sub(5),
            VolumeChange::Set(target) => target.min(self.limit()),
        }
    }

    fn devices(self) -> &'static str {
        match self {
            Self::Output => "sinks",
            Self::Input => "sources",
        }
    }

    fn device(self) -> &'static str {
        match self {
            Self::Output => "sink",
            Self::Input => "source",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Device {
    pub id: String,
    pub name: String,
    pub volume: u16,
    pub muted: bool,
    pub default: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Media {
    pub player: String,
    pub app_name: String,
    pub accent: Option<[u8;3]>,
    pub stream: Option<sources::Stream>,
    pub artist: String,
    pub title: String,
    pub playing: bool,
    pub spotify: Option<spotify::Track>,
    pub(super) artwork: Option<std::path::PathBuf>,
}

impl Media {
    pub(super) fn is_spotify(&self) -> bool {
        self.spotify.is_some() || self.player.eq_ignore_ascii_case("spotify")
    }

    pub(super) fn name(&self) -> &str {
        if self.is_spotify() { return "Spotify"; }
        if !self.app_name.is_empty() {return &self.app_name;}
        let app=self.player.split(".instance").next().unwrap_or("");
        match app {
            "firefox"=>"Firefox", "chromium"=>"Chromium","chrome"=>"Chrome","vlc"=>"VLC","red"=>"Red",
            "brave"=>"Brave", "zen"=>"Zen", ""=>"Music", _=>app
        }
    }

    fn cover_key(&self) -> Option<&str> {
        self.spotify.as_ref()?.image.as_deref()
    }

    fn same_cover(&self, other: &Self) -> bool {
        self.player == other.player && self.artwork == other.artwork
            && self.cover_key() == other.cover_key()
            && (self.cover_key().is_some() || (self.title == other.title && self.artist == other.artist))
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub output: Vec<Device>,
    pub input: Vec<Device>,
    pub media: Option<Media>,
    pub playlists: Vec<spotify::Playlist>,
}

impl Snapshot {
    pub(super) fn devices(&self, audio: Audio) -> &[Device] {
        match audio {
            Audio::Output => &self.output,
            Audio::Input => &self.input,
        }
    }
}

#[derive(Debug)]
pub(super) enum Request {
    Watch(bool),
    RefreshSpotify,
    CancelPlaylist,
    Spotify(spotify::Action),
    Select(Audio, String),
    Volume(Audio, String, VolumeChange),
    Mute(Audio, String),
    OutputKey(VolumeKey),
    Stream(u32,i8),
    Transport(String, &'static str),
    PauseRed,
}

fn command(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new("timeout")
        .args(["-k", "0.2s", "0.9s", program])
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

const DEFAULT_SINK: &str = "@DEFAULT_SINK@";

fn read_level(kind: Audio, id: &str) -> Option<u16> {
    average_level(&command("pactl", &[&format!("get-{}-volume", kind.device()), id])?)
}

fn change_level(kind: Audio, id: &str, change: VolumeChange) -> Option<u16> {
    // Resolve each key repeat on the worker against the mixer. The panel's
    // previous snapshot can lag several presses behind the actual volume.
    let current = match change {
        VolumeChange::Set(_) => None,
        _ => Some(read_level(kind, id)?),
    };
    let target = kind.next_level(current.unwrap_or_default(), change);
    if current != Some(target) {
        let value = if target == AMPLIFIED_PERCENT {
            AMPLIFIED_PULSE.to_owned()
        } else {
            format!("{target}%")
        };
        command("pactl", &[&format!("set-{}-volume", kind.device()), id, &value])?;
    }
    Some(target)
}

pub(super) fn has_pactl() -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join("pactl").is_file()))
}

fn reset_output_level() -> Option<()> {
    // Pulse can briefly expose a dummy output before the real device is ready.
    let sink = command("pactl", &["get-default-sink"])?;
    if sink.is_empty() || sink == "auto_null" {
        return None;
    }
    // Avoid cycling the hardware mixer when WirePlumber already restored
    // the desired volume. Always address the same sink throughout the check.
    let volume = command("pactl", &["get-sink-volume", &sink])?;
    if average_level(&volume) != Some(100) {
        command("pactl", &["set-sink-volume", &sink, "100%"])?;
    }
    if command("pactl", &["get-sink-mute", &sink])? != "Mute: no" {
        command("pactl", &["set-sink-mute", &sink, "0"])?;
        if command("pactl", &["get-sink-mute", &sink])? != "Mute: no" { return None; }
    }
    (command("pactl", &["get-default-sink"])? == sink).then_some(())
}

fn average_level(text: &str) -> Option<u16> {
    let (sum, count) = text
        .split_whitespace()
        .filter_map(|part| part.strip_suffix('%')?.parse::<u16>().ok())
        .fold((0u32, 0u32), |(sum, count), level| (sum + u32::from(level), count + 1));
    (count > 0).then(|| (sum / count) as u16)
}

fn adjust_output(key: VolumeKey) -> Option<VolumeNotice> {
    let (percent, muted) = match key {
        VolumeKey::Mute => {
            let level = read_level(Audio::Output, DEFAULT_SINK)?;
            command("pactl", &["set-sink-mute", DEFAULT_SINK, "toggle"])?;
            let muted = command("pactl", &["get-sink-mute", DEFAULT_SINK])? == "Mute: yes";
            (level, muted)
        }
        VolumeKey::Up | VolumeKey::Down => {
            let change = if matches!(key, VolumeKey::Up) { VolumeChange::Up } else { VolumeChange::Down };
            let percent = change_level(Audio::Output, DEFAULT_SINK, change)?;
            command("pactl", &["set-sink-mute", DEFAULT_SINK, "0"])?;
            (percent, false)
        }
    };
    Some(VolumeNotice { percent, muted })
}

pub(super) fn audio_devices(audio: Audio) -> Vec<Device> {
    let default = command("pactl", &[&format!("get-default-{}", audio.device())]);
    let Some(text) = command("pactl", &["list", audio.devices()]) else {
        return Vec::new();
    };
    parse_devices(&text, default.as_deref(), audio)
}

fn parse_devices(text: &str, default: Option<&str>, audio: Audio) -> Vec<Device> {
    let mut devices = Vec::new();
    for block in text.split("\n\n") {
        let mut id = "";
        let mut name = "";
        let mut monitor = false;
        let mut muted = false;
        let mut volume = 0;
        for line in block.lines().map(str::trim) {
            if let Some(value) = line.strip_prefix("Name: ") {
                id = value;
            } else if let Some(value) = line.strip_prefix("Description: ") {
                name = value;
            } else if let Some(value) = line.strip_prefix("Mute: ") {
                muted = value == "yes";
            } else if let Some(value) = line.strip_prefix("Volume: ") {
                volume = average_level(value).unwrap_or(0);
            } else if line
                .strip_prefix("Monitor of Sink: ")
                .is_some_and(|value| value != "n/a")
            {
                monitor = true;
            }
        }
        if id.is_empty() || (audio == Audio::Input && (monitor || id.ends_with(".monitor"))) {
            continue;
        }
        devices.push(Device {
            id: id.into(),
            name: if name.is_empty() { id } else { name }.into(),
            volume,
            muted,
            default: default == Some(id),
        });
    }
    // Keep positions stable when the default changes under the cursor.
    devices.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    devices
}

fn media() -> Option<Media> {
    let data = command(
        "playerctl",
        &[
            "-a",
            "metadata",
            "--format",
            "{{playerInstance}}\t{{status}}\t{{mpris:artUrl}}\t{{artist}}\t{{title}}",
        ],
    )?;
    media_track(&data)
}

fn local_art(url: &str) -> Option<std::path::PathBuf> {
    use gio::prelude::FileExt;
    url.starts_with("file:///").then(|| gio::File::for_uri(url).path()).flatten()
}

fn media_track(data: &str) -> Option<Media> {
    data.lines()
        .filter_map(|line| {
            let columns: Vec<_> = line.splitn(5, '\t').collect();
            let [player, status, url, artist, title] = columns[..] else {
                return None;
            };
            if player.is_empty() || player == "spotify" || title.is_empty() || !matches!(status, "Playing" | "Paused") {
                return None;
            }
            Some(Media {
                player: player.into(),
                artist: artist.into(),
                title: title.into(),
                playing: status == "Playing",
                artwork: local_art(url),
                ..Default::default()
            })
        })
        .max_by_key(|track| track.playing)
}

// Decode only a bounded, local raster on the service worker. A player may
// supply remote URLs or reuse the same temporary file across many tracks.
fn album_cover(path: &std::path::Path) -> Option<cairo::ImageSurfaceDataOwned> {
    use std::io::Read;
    const MAX_BYTES: u64 = 8 * 1024 * 1024;
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let mut data = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_BYTES).read_to_end(&mut data).ok()?;
    decode_cover(&data)
}

fn decode_cover(data: &[u8]) -> Option<cairo::ImageSurfaceDataOwned> {
    let reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?;
    let (w, h) = reader.into_dimensions().ok()?;
    if w.checked_mul(h)? > 4096 * 1024 || w.max(h) > 4096 {
        return None;
    }
    let decoded = image::load_from_memory(data).ok()?;
    let pixels = if w.max(h) > 720 { decoded.thumbnail(720, 720) } else { decoded };
    super::native::rgba_surface(pixels.into_rgba8())?.take_data().ok()
}

pub(super) fn select_device(kind: Audio, id: &str) -> Option<String> {
    command("pactl", &[&format!("set-default-{}", kind.device()), id])
}

fn perform(request: Request, watch: &mut bool, bus: Option<&gio::DBusConnection>) -> Result<Option<VolumeNotice>, &'static str> {
    const UNAVAILABLE: &str = "The device or media player is unavailable.";
    let result = match request {
        Request::Watch(active) => {
            *watch = active;
            return Ok(None);
        }
        Request::RefreshSpotify | Request::CancelPlaylist => return Ok(None),
        Request::Spotify(action) => return bus.and_then(|b| spotify::perform(b, action))
            .map(|_| None).ok_or("Spotify could not perform this action."),
        Request::Select(kind, id) => select_device(kind, &id),
        Request::Volume(kind, id, change) => {
            return change_level(kind, &id, change).map(|_| None).ok_or(UNAVAILABLE);
        }
        Request::Mute(kind, id) => command(
            "pactl",
            &[&format!("set-{}-mute", kind.device()), &id, "toggle"],
        ),
        Request::OutputKey(key) => return Ok(adjust_output(key)),
        Request::Stream(index, change) => sources::adjust(index,change),
        Request::Transport(player, action) => command("playerctl", &["--player", &player, action]),
        Request::PauseRed => {
            // Red may already have closed by the time Home requests a pause.
            let _ = command("playerctl", &["--player", "red", "pause"]);
            return Ok(None);
        }
    };
    result.map(|_| None).ok_or(UNAVAILABLE)
}

enum Update {
    Player(Option<spotify::Player>),
    StartSpotify,
    Cover(String, cairo::ImageSurfaceDataOwned),
    Snapshot(Snapshot, Option<cairo::ImageSurfaceDataOwned>),
    Error(&'static str),
    Volume(VolumeNotice),
}

// Remote art is restricted to validated Spotify image IDs. Skip obsolete
// jobs and never hold up playback, volume keys or the compositor for HTTP.
fn covers(jobs: Receiver<String>, updates: smithay::reexports::calloop::channel::Sender<Update>) {
    while let Ok(first) = jobs.recv() {
        let key = jobs.try_iter().last().unwrap_or(first);
        let Ok(output) = Command::new("curl").args([
            "-q", "-fsS", "--proto", "=https", "--max-time", "4", "--max-filesize", "4194304",
            &format!("https://i.scdn.co/image/{key}"),
        ]).output() else { continue };
        if !output.status.success() || output.stdout.len() > 4194304 { continue; }
        if let Some(cover) = decode_cover(&output.stdout) {
            if updates.send(Update::Cover(key, cover)).is_err() { return; }
        }
    }
}

fn watch(
    requests: Receiver<Request>,
    updates: smithay::reexports::calloop::channel::Sender<Update>,
    reset_volume: bool,
    audio: Option<super::audio::Audio>,
) {
    // Don't make the first sound wait for D-Bus or media player discovery.
    let mut reset_attempts = if !reset_volume || !has_pactl() {
        0
    } else if reset_output_level().is_some() {
        if let Some(audio) = &audio { audio.output_ready(); }
        0
    } else {
        36
    };
    let mut reset_at = Instant::now() + Duration::from_millis(60);
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok();
    let (art, jobs) = mpsc::channel();
    let sender = updates.clone();
    thread::spawn(move || covers(jobs, sender));
    let mut player = None;
    let mut active = false;
    let mut cached = Snapshot::default();
    let mut sources = sources::Sources::default();
    let mut playlists_at = Instant::now();
    let mut pending_playlist: Option<(String, Option<Instant>)> = None;
    loop {
        let timeout = if reset_attempts > 0 {
            Some(reset_at.saturating_duration_since(Instant::now()))
        } else {
            if pending_playlist.is_some() {
                Some(Duration::from_millis(400))
            } else {
                active.then_some(Duration::from_secs(1))
            }
        };
        let request = if let Some(timeout) = timeout {
            match requests.recv_timeout(timeout) {
                Ok(request) => Some(request),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            let Ok(request) = requests.recv() else { break };
            Some(request)
        };
        let mut refresh = false;
        let mut seek = false;
        let mut opened = false;
        let mut devices = request.is_none();
        for request in request.into_iter().chain(requests.try_iter().take(16)) {
            if reset_attempts > 0 && matches!(
                &request,
                Request::OutputKey(_) | Request::Volume(Audio::Output, _, _) | Request::Mute(Audio::Output, _)
            ) {
                // Manual control supersedes the startup reset, including its mixer gate.
                reset_attempts = 0;
                if let Some(audio) = &audio { audio.output_ready(); }
            }
            devices |= matches!(request, Request::Watch(true) | Request::Select(..)
                | Request::Volume(..) | Request::Mute(..) | Request::OutputKey(_));
            if matches!(request, Request::Watch(true)) { opened = true; }
            seek |= matches!(request, Request::Spotify(spotify::Action::Seek(..)));
            refresh |= matches!(request, Request::RefreshSpotify | Request::Spotify(_));
            if matches!(request, Request::CancelPlaylist) {
                pending_playlist = None;
                continue;
            }
            if let Request::Spotify(spotify::Action::OpenPlaylist(uri)) = request {
                // Coalesce repeated presses while the desktop client is starting.
                let deadline = pending_playlist.take().and_then(|(_, deadline)| deadline);
                pending_playlist = Some((uri, deadline));
                continue;
            }
            let update = match perform(request, &mut active, bus.as_ref()) {
                Ok(Some(volume)) => Update::Volume(volume),
                Ok(None) => continue,
                Err(error) => Update::Error(error),
            };
            if updates.send(update).is_err() {
                return;
            }
        }
        if reset_attempts > 0 && Instant::now() >= reset_at {
            reset_attempts -= 1;
            if reset_output_level().is_some() {
                if let Some(audio) = &audio {
                    audio.output_ready();
                }
                reset_attempts = 0;
            }
            reset_at = Instant::now() + Duration::from_millis(if reset_attempts > 6 { 80 } else { 500 });
        }
        if !active && !refresh && pending_playlist.is_none() { continue; }
        let (current, spotify) = bus.as_ref().and_then(spotify::read)
            .map_or((None, None), |(status, track)| (Some(status), track));
        if let Some((uri, deadline)) = pending_playlist.take() {
            if current.is_some() {
                if bus.as_ref().and_then(|b| spotify::perform(b, spotify::Action::OpenPlaylist(uri))).is_none() {
                    let _ = updates.send(Update::Error("Spotify could not play this playlist."));
                }
            } else if bus.is_none() || deadline.is_some_and(|end| Instant::now() >= end) {
                let _ = updates.send(Update::Error("Spotify did not respond. Check the desktop app."));
            } else {
                let deadline = deadline.unwrap_or_else(|| {
                    let _ = updates.send(Update::StartSpotify);
                    Instant::now() + Duration::from_secs(15)
                });
                pending_playlist = Some((uri, Some(deadline)));
            }
        }
        if player != current {
            if player.is_some() != current.is_some() { playlists_at = Instant::now(); }
            player = current;
            if updates.send(Update::Player(player)).is_err() { break; }
        }
        if !active { continue; }
        let playlists = if Instant::now() >= playlists_at {
            playlists_at = Instant::now() + Duration::from_secs(30);
            spotify::library(bus.as_ref().filter(|_| player.is_some()))
        } else {
            cached.playlists.clone()
        };
        let snapshot = Snapshot {
            output: if devices { audio_devices(Audio::Output) } else { cached.output.clone() },
            input: if devices { audio_devices(Audio::Input) } else { cached.input.clone() },
            media: sources.current(spotify, cached.media.as_ref().filter(|_| !opened)),
            playlists,
        };
        if seek || snapshot != cached {
            let new_art = snapshot.media.as_ref().filter(|track| {
                !cached.media.as_ref().is_some_and(|old| old.same_cover(track))
            });
            let cover = new_art.and_then(|track| track.artwork.as_deref()).and_then(album_cover);
            let key = new_art.and_then(Media::cover_key).map(str::to_owned);
            cached = snapshot;
            if updates.send(Update::Snapshot(cached.clone(), cover)).is_err() { break; }
            if let Some(key) = key { let _ = art.send(key); }
        }
    }
}

pub(super) fn install<B: Backend + 'static>(state: &mut AnvilState<B>, reset_volume: bool) {
    let (updates, receive) = channel();
    if let Err(error) = state.handle.insert_source(receive, |event, _, state| {
        if let Event::Msg(update) = event {
            match update {
                Update::StartSpotify => {
                    // Use the compositor's client environment, including its
                    // Wayland socket and Xwayland display, without hiding Home.
                    let action = state.home.start_spotify_minimized();
                    state.apply_home_action(action);
                }
                Update::Player(player) => {
                    if player.is_some() && state.home.control_message.as_deref() == Some("Starting Spotify…") {
                        state.home.control_message = None;
                    }
                    state.home.spotify_player = player;
                    state.home.sync_music();
                    state.home.refresh_music_focus(false);
                    if state.home.control_open() { state.home.changed(); }
                }
                Update::Cover(key, cover) => {
                    if state.home.services.media.as_ref().and_then(Media::cover_key) == Some(&key) {
                        state.home.album_cover = Some(cover.into_inner());
                        if state.home.control_open() { state.home.changed(); }
                    }
                }
                Update::Snapshot(snapshot, cover) => {
                    // A clock tick changes the panel's time-based revision only.
                    // Preserve the live card, artwork and underlying scene caches.
                    if let Some((next, current)) = snapshot.media.as_ref()
                        .and_then(|m| m.spotify.as_ref())
                        .zip(state.home.services.media.as_mut().and_then(|m| m.spotify.as_mut())) {
                        current.position = next.position;
                        if snapshot == state.home.services { return; }
                    }
                    let arrived = state.home.services.media.is_none() && snapshot.media.is_some();
                    if !snapshot.media.as_ref().zip(state.home.services.media.as_ref())
                        .is_some_and(|(track, old)| track.same_cover(old)) {
                        state.home.album_cover = cover.map(cairo::ImageSurfaceDataOwned::into_inner);
                    }
                    let playback_changed = state.home.services.media.as_ref().is_some_and(|m| m.playing)
                        != snapshot.media.as_ref().is_some_and(|m| m.playing);
                    state.home.services = snapshot;
                    if playback_changed { state.home.sync_music(); }
                    state.home.refresh_music_focus(arrived);
                    state.home.changed();
                }
                Update::Error(error) => state.home.control_error(error),
                Update::Volume(volume) => {
                    state.home.status.show_volume(volume);
                    state.home.changed();
                }
            }
        }
    }) {
        tracing::warn!(%error, "Cannot update audio and media panels");
        return;
    }
    let (send, requests) = mpsc::channel();
    state.home.service_requests = Some(send.clone());
    thread::spawn(move || spotify::listen(send));
    // Notify the mixer directly even while the main loop is initializing DRM.
    let audio = state.home.audio.clone();
    thread::spawn(move || watch(requests, updates, reset_volume, audio));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_steps_stop_at_normal_and_at_the_amplified_limit() {
        use VolumeChange::*;
        let out = Audio::Output;
        assert_eq!(out.next_level(0, Down), 0);
        assert_eq!(out.next_level(97, Up), 100);
        assert_eq!(out.next_level(100, Up), 105);
        assert_eq!(out.next_level(150, Up), 153);
        assert_eq!(out.next_level(153, Up), 153);
        assert_eq!(out.next_level(153, Down), 148);
        assert_eq!(out.next_level(103, Down), 100);
        assert_eq!(out.next_level(100, Down), 95);
        assert_eq!(out.next_level(0, Set(153)), 153);
        assert_eq!(out.next_level(153, Set(0)), 0);
        assert_eq!(out.next_level(0, Set(u16::MAX)), 153);
        assert_eq!(out.next_level(170, Up), 170);
        assert_eq!(Audio::Input.next_level(100, Up), 100);
        assert_eq!(Audio::Input.next_level(0, Set(153)), 100);
        assert_eq!(average_level("L: 99957 / 153% / 11.00 dB, R: 99957 / 153% / 11.00 dB"), Some(153));
    }

    #[test]
    fn playing_media_prefers_a_local_cover_and_never_fetches_remote_art() {
        let track = media_track("a\tPaused\t\t\tPaused\nb\tPlaying\tfile:///tmp/Album%20art.jpg\tArtist\tTrack\nc\tStopped\t\t\tOld").unwrap();
        assert_eq!(track.title, "Track");
        assert_eq!(track.artist, "Artist");
        assert_eq!(track.artwork.unwrap(), std::path::Path::new("/tmp/Album art.jpg"));
        let remote = media_track("b\tPlaying\thttps://example.org/a.jpg\t\tSong").unwrap();
        assert!(remote.artwork.is_none());
        assert!(media_track("a\tStopped\t\t\tOld").is_none());
        assert!(album_cover(std::path::Path::new("/dev/zero")).is_none());
        let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/search.png");
        let cover = album_cover(&icon).unwrap().into_inner();
        assert!((1..=720).contains(&cover.width()));
        assert!((1..=720).contains(&cover.height()));
    }

    #[test]
    fn pulse_devices_exclude_monitors_and_keep_focus_order() {
        let input = "Source #1\n Name: z\n Description: USB mic\n Monitor of Sink: n/a\n Mute: yes\n Volume: front-left: 65536 / 100% / 0 dB, front-right: 32768 / 50% / -6 dB\n\nSource #2\n Name: a.monitor\n Description: Monitor\n Monitor of Sink: 1\n\nSource #3\n Name: b\n Description: Headset\n Monitor of Sink: n/a\n Mute: no";
        let devices = parse_devices(input, Some("z"), Audio::Input);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].id, "b");
        assert_eq!(devices[1].volume, 75);
        assert!(devices[1].muted && devices[1].default);
    }
}
