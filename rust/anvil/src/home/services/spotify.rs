//! Observe the Spotify desktop player without starting it. MPRIS reports
//! playback capabilities, not whether the user is signed into an account.
mod local;
use super::{Media, Request};
use gio::{
    glib::{self, variant::ObjectPath, Variant},
    prelude::ToVariant,
    BusType, Cancellable, DBusCallFlags, DBusConnection, DBusSignalFlags,
};
use std::{collections::HashMap, sync::mpsc::Sender};

const NAME: &str = "org.mpris.MediaPlayer2.spotify";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PLAYLISTS: &str = "org.mpris.MediaPlayer2.Playlists";
const PROPS: &str = "org.freedesktop.DBus.Properties";
type Fields = HashMap<String, Variant>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::home) struct Player {
    pub playing: bool,
    pub can_toggle: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::home) struct Track {
    pub id: String,
    pub image: Option<String>,
    pub duration: u64,
    pub position: u64,
    pub seek: bool,
    pub previous: bool,
    pub toggle: bool,
    pub next: bool,
    pub shuffle: Option<bool>,
    pub repeat: Option<String>,
}

#[derive(Debug)]
pub(in crate::home) enum Action {
    Playlist(String),
    OpenPlaylist(String),
    Previous,
    Toggle,
    Next,
    Shuffle(bool),
    Repeat(String),
    Seek(String, u64),
}

fn call(bus: &DBusConnection, interface: &str, method: &str, args: Option<Variant>) -> Option<Variant> {
    bus.call_sync(
        Some(NAME),
        PATH,
        interface,
        method,
        args.as_ref(),
        None,
        DBusCallFlags::NO_AUTO_START,
        650,
        Cancellable::NONE,
    )
    .ok()
}

pub(super) fn perform(bus: &DBusConnection, action: Action) -> Option<()> {
    let set = |key: &str, value: Variant| call(bus, PROPS, "Set", Some((PLAYER, key, value).to_variant()));
    match action {
        Action::OpenPlaylist(uri) => {
            if !valid_playlist_uri(&uri) {
                return None;
            }
            call(bus, PLAYER, "OpenUri", Some((uri,).to_variant()))
        }
        Action::Playlist(id) => {
            let id = ObjectPath::try_from(id).ok()?;
            call(bus, PLAYLISTS, "ActivatePlaylist", Some((id,).to_variant()))
        }
        Action::Previous => call(bus, PLAYER, "Previous", None),
        Action::Toggle => call(bus, PLAYER, "PlayPause", None),
        Action::Next => call(bus, PLAYER, "Next", None),
        Action::Shuffle(value) => set("Shuffle", value.to_variant()),
        Action::Repeat(value) => set("LoopStatus", value.to_variant()),
        Action::Seek(id, seconds) => {
            let id = ObjectPath::try_from(id).ok()?;
            let micros = i64::try_from(seconds.checked_mul(1_000_000)?).ok()?;
            call(bus, PLAYER, "SetPosition", Some((id, micros).to_variant()))
        }
    }?;
    Some(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::home) struct Playlist {
    pub path: String,
    pub title: String,
}

// The Playlists interface is optional. Ask only an already running player.
pub(super) fn playlists(bus: &DBusConnection) -> Option<Vec<Playlist>> {
    let args = (0u32, 5u32, "Alphabetical", false).to_variant();
    let response = call(bus, PLAYLISTS, "GetPlaylists", Some(args))?;
    let (rows,) = response.get::<(Vec<(ObjectPath, String, String)>,)>()?;
    Some(
        rows.into_iter()
            .filter(|(_, title, _)| !title.trim().is_empty())
            .take(5)
            .map(|(path, title, _)| Playlist {
                path: path.to_string(),
                title: title.chars().filter(|c| !c.is_control()).take(160).collect(),
            })
            .collect(),
    )
}

fn image_key(url: &str) -> Option<String> {
    let key = url
        .strip_prefix("https://i.scdn.co/image/")
        .or_else(|| url.strip_prefix("https://open.spotify.com/image/"))?;
    (matches!(key.len(), 40 | 64) && key.bytes().all(|b| b.is_ascii_hexdigit())).then(|| key.into())
}

fn parse(fields: &Fields) -> Option<Media> {
    let meta = fields.get("Metadata")?.get::<Fields>()?;
    let playing = match fields.get("PlaybackStatus")?.str()? {
        "Playing" => true,
        "Paused" => false,
        _ => return None,
    };
    let text = |key: &str| meta.get(key).and_then(Variant::str).unwrap_or("");
    let clean = |s: &str| {
        s.chars()
            .filter(|c| !c.is_control())
            .take(300)
            .collect::<String>()
    };
    let title = clean(text("xesam:title"));
    if title.trim().is_empty() {
        return None;
    }
    let artist = meta
        .get("xesam:artist")
        .and_then(Variant::get::<Vec<String>>)
        .map(|names| clean(&names.join(", ")))
        .unwrap_or_default();
    let flag = |name: &str| fields.get(name).and_then(Variant::get::<bool>);
    let seconds =
        |v: Option<&Variant>| v.and_then(Variant::get::<i64>).unwrap_or(0).max(0) as u64 / 1_000_000;
    let duration = seconds(meta.get("mpris:length"));
    let id = text("mpris:trackid");
    let url = text("mpris:artUrl");
    let control = flag("CanControl").unwrap_or(true);
    let spotify = Track {
        id: id.into(),
        image: image_key(url),
        duration,
        position: seconds(fields.get("Position")).min(duration),
        seek: control
            && duration > 0
            && fields.contains_key("Position")
            && flag("CanSeek") == Some(true)
            && ObjectPath::try_from(id).is_ok(),
        previous: control && flag("CanGoPrevious").unwrap_or(true),
        toggle: control && flag(if playing { "CanPause" } else { "CanPlay" }).unwrap_or(true),
        next: control && flag("CanGoNext").unwrap_or(true),
        shuffle: flag("Shuffle").filter(|_| control),
        repeat: fields
            .get("LoopStatus")
            .and_then(Variant::str)
            .filter(|v| control && matches!(*v, "None" | "Track" | "Playlist"))
            .map(String::from),
    };
    Some(Media {
        player: "spotify".into(),
        title,
        artist,
        playing,
        artwork: super::local_art(url),
        spotify: Some(spotify),
        ..Default::default()
    })
}

// A stopped player often sends no Metadata at all. Keep it available and
// let the music mixer follow PlaybackStatus even between track updates.
fn snapshot(fields: Fields) -> (Player, Option<Media>) {
    let playing = fields.get("PlaybackStatus").and_then(Variant::str) == Some("Playing");
    let flag = |key: &str| fields.get(key).and_then(Variant::get::<bool>);
    let can_toggle =
        flag("CanControl") != Some(false) && flag(if playing { "CanPause" } else { "CanPlay" }) == Some(true);
    (Player { playing, can_toggle }, parse(&fields))
}

pub(super) fn read(bus: &DBusConnection) -> Option<(Player, Option<Media>)> {
    let response = call(bus, PROPS, "GetAll", Some((PLAYER,).to_variant()))?;
    Some(snapshot(response.get::<(Fields,)>()?.0))
}

// While the dock is closed, follow playback changes without polling or
// waking the PulseAudio worker on a timer. The worker owns all sync calls.
pub(super) fn listen(tx: Sender<Request>) {
    let context = glib::MainContext::new();
    let _ = context.with_thread_default(|| {
        let Ok(bus) = gio::bus_get_sync(BusType::Session, Cancellable::NONE) else {
            return;
        };
        let main = glib::MainLoop::new(Some(&context), false);
        let notify = || {
            let tx = tx.clone();
            let main = main.clone();
            move |_: gio::DBusSignalRef<'_>| {
                if tx.send(Request::RefreshSpotify).is_err() {
                    main.quit();
                }
            }
        };
        let _owner = bus.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            None,
            Some(NAME),
            DBusSignalFlags::NONE,
            notify(),
        );
        let _player = bus.subscribe_to_signal(
            Some(NAME),
            Some(PROPS),
            Some("PropertiesChanged"),
            Some(PATH),
            Some(PLAYER),
            DBusSignalFlags::NONE,
            notify(),
        );
        if tx.send(Request::RefreshSpotify).is_ok() {
            main.run();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_is_optional_and_controls_respect_the_player() {
        let mut fields = Fields::from([
            ("PlaybackStatus".into(), "Playing".to_variant()),
            ("CanPause".into(), true.to_variant()),
        ]);
        let (player, media) = snapshot(fields.clone());
        assert!(player.playing && player.can_toggle && media.is_none());
        fields.insert("CanControl".into(), false.to_variant());
        assert!(!snapshot(fields.clone()).0.can_toggle);
        fields.insert("PlaybackStatus".into(), "Stopped".to_variant());
        fields.insert("CanControl".into(), true.to_variant());
        assert_eq!(snapshot(fields), (Player::default(), None));
    }

    #[test]
    fn artwork_only_accepts_spotify_image_ids() {
        let key = "c".repeat(40);
        for host in ["i.scdn.co", "open.spotify.com"] {
            assert_eq!(
                image_key(&format!("https://{host}/image/{key}")),
                Some(key.clone())
            );
        }
        for url in [
            "http://i.scdn.co/image/",
            "https://i.scdn.co.invalid/image/",
            "https://i.scdn.co/image/../",
            "https://other.test/image/",
        ] {
            assert_eq!(image_key(&format!("{url}{key}")), None);
        }
    }

    #[test]
    #[ignore = "requires the private bus supplied by tests/spotify.py"]
    fn simulated_spotify() {
        use std::{sync::mpsc, thread, time::Duration};
        assert_eq!(
            std::env::var("LARPSTATION_TEST_SPOTIFY").as_deref(),
            Ok("private")
        );
        let bus = gio::bus_get_sync(BusType::Session, Cancellable::NONE).unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || listen(tx));
        let refreshed = || {
            matches!(
                rx.recv_timeout(Duration::from_secs(2)),
                Ok(Request::RefreshSpotify)
            )
        };
        assert!(refreshed());
        let (idle, media) = read(&bus).unwrap();
        assert!(idle.can_toggle && !idle.playing && media.is_none());
        perform(&bus, Action::Toggle).unwrap();
        assert!(refreshed(), "the first song must wake the panel");
        let (player, media) = read(&bus).unwrap();
        assert!(player.playing);
        let media = media.unwrap();
        assert_eq!(media.artist, "Artist, Guest");
        assert_eq!(media.title, "Private session");
        let track = media.spotify.unwrap();
        assert!(track.seek && track.toggle && media.playing);
        assert_eq!((track.duration, track.position), (205, 34));
        perform(&bus, Action::Toggle).unwrap();
        assert!(refreshed(), "must follow changes outside the dock");
        for action in [
            Action::Previous,
            Action::Next,
            Action::Shuffle(true),
            Action::Repeat("Playlist".into()),
            Action::Seek(track.id, 44),
        ] {
            perform(&bus, action).unwrap();
        }
        let lists = playlists(&bus).unwrap();
        assert_eq!(lists[0].title, "Road trip");
        perform(&bus, Action::Playlist(lists[0].path.clone())).unwrap();
        assert!(perform(&bus, Action::OpenPlaylist("file:///tmp/other".into())).is_none());
        // Queue a selection and immediately close the panel. The worker must
        // still send exactly one OpenUri, even if Watch(false) is batched in.
        let (commands, inbox) = mpsc::channel();
        let (updates, _receiver) = smithay::reexports::calloop::channel::channel();
        commands.send(Request::Spotify(Action::OpenPlaylist(
            "spotify:playlist:37i9dQZF1DWZeKCadgRdKQ".into(),
        ))).unwrap();
        commands.send(Request::Watch(false)).unwrap();
        drop(commands);
        super::super::watch(inbox, updates, false, None);
    }
}

fn valid_playlist_uri(uri: &str) -> bool {
    uri.strip_prefix("spotify:playlist:")
        .is_some_and(|id| id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub(super) fn library(bus: Option<&DBusConnection>) -> Vec<Playlist> {
    bus.and_then(playlists).filter(|rows| !rows.is_empty()).unwrap_or_else(local::read)
}
