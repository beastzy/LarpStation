use std::{
    collections::HashMap,
    ffi::{c_char, c_void, CStr, CString},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    sync::{mpsc::{self, RecvTimeoutError, Sender}, Arc, OnceLock},
    thread,
    time::{Duration, Instant},
};

mod cues;
pub(super) use cues::{Cue, PROFILES};

#[derive(Clone, Debug)]
pub(super) struct Audio {
    sender: Sender<Message>,
    pub(super) opened: Arc<OnceLock<Instant>>,
}

enum Message {
    Profile(usize),
    OutputReady,
    CancelEntrance,
    Cue(Cue, Instant),
    Mix(f32, f32),
    Theme(super::themes::Command),
}

impl Audio {
    pub(super) fn start(root: &Path, native: bool) -> Self {
        let (sender, receive) = mpsc::channel();
        let audio = Self::new(sender);
        let opened = audio.opened.clone();
        let root = root.to_path_buf();
        thread::spawn(move || {
            let wait = native && pulse_session() && super::services::has_pactl();
            run_mixer(root, receive, native, wait, &opened);
        });
        audio
    }

    fn new(sender: Sender<Message>) -> Self {
        Self { sender, opened: Arc::default() }
    }

    pub(super) fn profile(&self, index: usize) {
        let _ = self.sender.send(Message::Profile(index));
    }

    pub(super) fn theme(&self, command: super::themes::Command) {
        let _ = self.sender.send(Message::Theme(command));
    }

    pub(super) fn output_ready(&self) {
        let _ = self.sender.send(Message::OutputReady);
    }

    pub(super) fn cue(&self, cue: Cue) {
        self.cue_at(cue, Instant::now());
    }

    pub(super) fn cue_at(&self, cue: Cue, at: Instant) {
        let _ = self.sender.send(Message::Cue(cue, at));
    }

    pub(super) fn cancel_entrance(&self) {
        let _ = self.sender.send(Message::CancelEntrance);
    }

    pub(super) fn mix(&self, music: f32, effects: f32) {
        let _ = self.sender.send(Message::Mix(music, effects));
    }
}

#[repr(C)]
#[derive(Default)]
struct SfInfo {
    frames: i64,
    sample_rate: i32,
    channels: i32,
    format: i32,
    sections: i32,
    seekable: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioSpec {
    format: u32,
    channels: i32,
    frequency: i32,
}

const AUDIO: u32 = 0x10;
const FULL_VOLUME_GAIN: f32 = 0.90;
const DEFAULT_PLAYBACK: u32 = u32::MAX;
const FLOAT: u32 = if cfg!(target_endian = "little") {
    0x8120
} else {
    0x9120
};

#[link(name = "sndfile")]
extern "C" {
    fn sf_open(path: *const c_char, mode: i32, info: *mut SfInfo) -> *mut c_void;
    fn sf_close(file: *mut c_void) -> i32;
    fn sf_readf_float(file: *mut c_void, buffer: *mut f32, frames: i64) -> i64;
    fn sf_seek(file: *mut c_void, frames: i64, whence: i32) -> i64;
}

#[link(name = "SDL3")]
extern "C" {
    fn SDL_InitSubSystem(flags: u32) -> bool;
    fn SDL_QuitSubSystem(flags: u32);
    fn SDL_SetHint(key: *const c_char, value: *const c_char) -> bool;
    fn SDL_ResetHint(key: *const c_char) -> bool;
    fn SDL_GetCurrentAudioDriver() -> *const c_char;
    fn SDL_GetAudioDeviceName(device: u32) -> *const c_char;
    fn SDL_GetError() -> *const c_char;
    fn SDL_OpenAudioDevice(device: u32, spec: *const AudioSpec) -> u32;
    fn SDL_CloseAudioDevice(device: u32);
    fn SDL_PauseAudioDevice(device: u32) -> bool;
    fn SDL_ResumeAudioDevice(device: u32) -> bool;
    fn SDL_CreateAudioStream(src: *const AudioSpec, dst: *const AudioSpec) -> *mut c_void;
    fn SDL_DestroyAudioStream(stream: *mut c_void);
    fn SDL_SetAudioStreamGain(stream: *mut c_void, gain: f32) -> bool;
    fn SDL_BindAudioStream(device: u32, stream: *mut c_void) -> bool;
    fn SDL_UnbindAudioStream(stream: *mut c_void);
    fn SDL_PutAudioStreamData(stream: *mut c_void, data: *const c_void, bytes: i32) -> bool;
    fn SDL_GetAudioStreamQueued(stream: *mut c_void) -> i32;
    fn SDL_ClearAudioStream(stream: *mut c_void) -> bool;
    fn SDL_FlushAudioStream(stream: *mut c_void) -> bool;
}

struct Track {
    file: NonNull<c_void>,
    info: SfInfo,
}

impl Track {
    fn open(path: &Path) -> Option<Self> {
        let path_arg = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut info = SfInfo::default();
        let file = NonNull::new(unsafe { sf_open(path_arg.as_ptr(), 0x10, &mut info) });
        if file.is_none() {
            tracing::warn!(?path, "Could not decode Console DE audio");
        }
        Some(Self { file: file?, info })
    }

    fn spec(&self) -> AudioSpec {
        AudioSpec {
            format: FLOAT,
            channels: self.info.channels,
            frequency: self.info.sample_rate,
        }
    }

    fn read(&mut self, samples: &mut [f32]) -> usize {
        let channels = self.info.channels as usize;
        let frames = (samples.len() / channels) as i64;
        unsafe { sf_readf_float(self.file.as_ptr(), samples.as_mut_ptr(), frames).max(0) as usize * channels }
    }

    fn rewind(&mut self) -> bool {
        (unsafe { sf_seek(self.file.as_ptr(), 0, 0) }) == 0
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        unsafe { sf_close(self.file.as_ptr()) };
    }
}

struct Device(u32);

pub(super) fn pulse_session() -> bool {
    std::env::var_os("SDL_AUDIO_DRIVER").is_none()
        && std::env::var_os("SDL_AUDIODRIVER").is_none()
        && (std::env::var_os("PULSE_SERVER").is_some()
            || std::env::var_os("XDG_RUNTIME_DIR")
                .is_some_and(|dir| Path::new(&dir).join("pulse/native").exists()))
}

impl Device {
    fn open(prefer_pulse: bool) -> Option<Self> {
        unsafe {
            // Audio can initialize SDL before the gamepad worker. In either
            // order, leave SIGTERM with the session instead of queuing SDL_EVENT_QUIT.
            SDL_SetHint(c"SDL_NO_SIGNAL_HANDLERS".as_ptr(), c"1".as_ptr());
            // Follow the same server as the volume controls. Keep the hint local
            // to SDL initialization and fall back to autodetection on failure.
            let key = c"SDL_AUDIO_DRIVER".as_ptr();
            let hinted = prefer_pulse && SDL_SetHint(key, c"pulseaudio".as_ptr());
            let initialized = SDL_InitSubSystem(AUDIO);
            if hinted {
                SDL_ResetHint(key);
            }
            if initialized {
                let id = SDL_OpenAudioDevice(DEFAULT_PLAYBACK, ptr::null());
                if id != 0 {
                    let driver = SDL_GetCurrentAudioDriver();
                    let name = SDL_GetAudioDeviceName(id);
                    if !driver.is_null() && !name.is_null() {
                        tracing::info!(driver = ?CStr::from_ptr(driver), output = ?CStr::from_ptr(name), "LarpStation audio connected");
                    }
                    return Some(Self(id));
                }
                SDL_QuitSubSystem(AUDIO);
            }
            tracing::debug!(error = %CStr::from_ptr(SDL_GetError()).to_string_lossy(), "Console DE audio device unavailable");
        }
        None
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            SDL_CloseAudioDevice(self.0);
            SDL_QuitSubSystem(AUDIO);
        }
    }
}

struct Stream(NonNull<c_void>);

impl Stream {
    fn new(spec: &AudioSpec, gain: f32) -> Option<Self> {
        let stream = NonNull::new(unsafe { SDL_CreateAudioStream(spec, ptr::null()) })?;
        unsafe { SDL_SetAudioStreamGain(stream.as_ptr(), gain * FULL_VOLUME_GAIN) };
        Some(Self(stream))
    }

    fn bind(&self, device: &Device) -> bool {
        unsafe { SDL_BindAudioStream(device.0, self.0.as_ptr()) }
    }

    fn gain(&self, value: f32) {
        unsafe { SDL_SetAudioStreamGain(self.0.as_ptr(), value * FULL_VOLUME_GAIN) };
    }

    fn append(&self, samples: &[f32]) -> bool {
        if samples.is_empty() {
            return true;
        }
        unsafe {
            SDL_PutAudioStreamData(
                self.0.as_ptr(),
                samples.as_ptr().cast(),
                std::mem::size_of_val(samples) as i32,
            )
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe { SDL_DestroyAudioStream(self.0.as_ptr()) };
    }
}

struct Effect {
    spec: AudioSpec,
    data: Vec<f32>,
    gain: f32,
}

impl Effect {
    fn load(cue: Cue, path: &Path, gain: f32) -> Option<Self> {
        if !path.is_file() { return None; }
        let mut track = Track::open(path)?;
        if !(1..=2).contains(&track.info.channels)
            || !(8000..=192000).contains(&track.info.sample_rate)
            || !(1..=i64::from(track.info.sample_rate) * 10).contains(&track.info.frames)
        {
            return None;
        }
        let mut data = vec![0.0; (track.info.frames * i64::from(track.info.channels)) as usize];
        let got = track.read(&mut data);
        if got == 0 { return None; }
        data.truncate(got);
        if cue.tick() {
            let channels = track.info.channels as usize;
            let rate = track.info.sample_rate as usize;
            // Keep the audible part of the tick and let the tapered tail
            // finish before another tick, even during held navigation.
            // Text Input has 99% of its energy in the first 31 ms.
            // Leave room for the tail while accepting rapid key repeats.
            let length_ms = match cue {
                Cue::Typing => 56,
                Cue::KeyMove | Cue::Backspace => 64,
                _ => 140,
            };
            data.truncate(rate * length_ms / 1000 * channels);
            let frame_count = data.len() / channels;
            let attack = (rate * 2 / 1000).max(1);
            let release = (rate * 12 / 1000).max(1);
            for (index, frame) in data.chunks_exact_mut(channels).enumerate() {
                let fade_in = index as f32 / attack as f32;
                let fade_out = (frame_count - 1 - index) as f32 / release as f32;
                let gain = fade_in.min(fade_out).min(1.0);
                frame.iter_mut().for_each(|sample| *sample *= gain);
            }
        }
        Some(Self { spec: track.spec(), data, gain })
    }

    // Jump into an entrance already in motion when the audio server is late.
    // Preserve normal attacks within a frame or two. Ramp only the join, on
    // whole sample frames, so a nonzero first sample cannot introduce a click.
    fn playback(&self, cue: Cue, late: Duration) -> std::borrow::Cow<'_, [f32]> {
        if !matches!(cue, Cue::Home | Cue::Peripherals) || late <= Duration::from_millis(32) {
            return std::borrow::Cow::Borrowed(&self.data);
        }
        let rate = self.spec.frequency as usize;
        let channels = self.spec.channels as usize;
        let skip = (late.as_secs_f64() * rate as f64) as usize * channels;
        let mut samples = self.data.get(skip..).unwrap_or_default().to_vec();
        let fade = (rate / 100).max(1);
        for (i, frame) in samples.chunks_exact_mut(channels).take(fade).enumerate() {
            let t = i as f32 / fade as f32;
            for value in frame { *value *= t * t * (3. - 2. * t); }
        }
        std::borrow::Cow::Owned(samples)
    }

    fn bind(&self, device: &Device) -> Option<Stream> {
        Stream::new(&self.spec, self.gain).filter(|stream| stream.bind(device))
    }
}

// Apply the same smooth attack to every channel, regardless of source rate.
// Both the Home effect and the mid-song seek can be at full gain on frame 0.
fn soften_login(samples: &mut [f32], channels: usize, rate: usize) {
    let frames = (rate * 90 / 1000).max(1);
    for (index, frame) in samples.chunks_exact_mut(channels).take(frames).enumerate() {
        let t = index as f32 / frames as f32;
        let gain = t * t * (3. - 2. * t);
        for sample in frame { *sample *= gain; }
    }
}

// Give the two entrance sounds room over the continuing greeter music.
// Only the dashboard music stream changes. Never touch the user's mixer here.
fn entrance_gain(elapsed: Duration) -> f32 {
    let t = elapsed.as_secs_f32();
    let depth = (t / 0.08).min((2.40 - t) / 0.64).clamp(0., 1.);
    1. - 0.25 * depth * depth * (3. - 2. * depth)
}

fn ramp(current: f32, target: f32, elapsed: Duration) -> f32 {
    let step = elapsed.as_secs_f32() / 0.24;
    current + (target - current).clamp(-step, step)
}

// A bound stream can survive a server disconnect without consuming any
// more samples. Only time a full queue while music is supposed to play.
fn stalled(full_since: &mut Option<Instant>, now: Instant, full: bool) -> bool {
    if !full {
        *full_since = None;
        return false;
    }
    now.duration_since(*full_since.get_or_insert(now)) >= Duration::from_secs(2)
}

// SDDM and the compositor run in different login sessions. Their monotonic
// clocks share a boot epoch, including time spent opening the new output.
fn resume_frame(marker: &str, now: i64, info: &SfInfo) -> Option<i64> {
    let (submitted, origin) = marker.split_once(' ')?;
    let submitted = submitted.parse::<i64>().ok()?;
    let origin = origin.parse::<i64>().ok()?;
    if origin < 0 || origin > submitted || submitted > now || now - submitted > 60_000
        || info.frames <= 0 || info.sample_rate <= 0 || info.seekable == 0
    {
        return None;
    }
    let elapsed = i128::from(now - origin) * i128::from(info.sample_rate) / 1000;
    Some((elapsed % i128::from(info.frames)) as i64)
}

fn greeter_position() -> Option<(String, i64)> {
    use smithay::reexports::rustix::{
        fs::{open, Mode, OFlags},
        time::{clock_gettime, ClockId},
    };
    use std::{fs::File, io::Read, os::unix::fs::MetadataExt};

    let seat = std::env::var("XDG_SEAT").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "seat0".into());
    if seat.len() > 64 || seat.contains('/') {
        return None;
    }
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = File::from(open(format!("/dev/shm/ps5-wc-music-{seat}"), flags, Mode::empty()).ok()?);
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > 64 || meta.mode() & 0o022 != 0 {
        return None;
    }
    let accounts = std::fs::read_to_string("/etc/passwd").ok()?;
    let uid = accounts.lines().find(|line| line.starts_with("sddm:"))?.split(':').nth(2)?;
    if uid.parse::<u32>().ok()? != meta.uid() {
        return None;
    }
    let mut marker = String::new();
    file.take(65).read_to_string(&mut marker).ok()?;
    let now = clock_gettime(ClockId::Monotonic);
    Some((marker, now.tv_sec * 1000 + i64::from(now.tv_nsec) / 1_000_000))
}

// A separate greeter recording is optional. Blend it on the mixer thread
// using the same sample clock as Home, even if the greeter song loops.
struct LoginFade {
    track: Track,
    scratch: Vec<f32>,
    frames: usize,
}

impl LoginFade {
    const RATE: usize = 44_100;

    fn open(path: &Path, marker: &str, now: i64) -> Option<Self> {
        if !path.is_file() { return None; }
        let track = Track::open(path)?;
        if track.info.channels != 2 || track.info.sample_rate != Self::RATE as i32
            || track.info.frames < Self::RATE as i64 {
            return None;
        }
        let frame = resume_frame(marker, now, &track.info)?;
        if unsafe { sf_seek(track.file.as_ptr(), frame, 0) } != frame { return None; }
        Some(Self { track, scratch: Vec::new(), frames: 0 })
    }

    fn mix(&mut self, home: &mut [f32]) -> bool {
        let count = (home.len() / 2).min(Self::RATE - self.frames);
        self.scratch.resize(count * 2, 0.);
        let read = self.track.read(&mut self.scratch);
        if read < count * 2 && (!self.track.rewind()
            || self.track.read(&mut self.scratch[read..]) != count * 2 - read) {
            return false;
        }
        for (dst, src) in home.chunks_exact_mut(2).zip(self.scratch.chunks_exact(2)) {
            let t = self.frames as f32 / (Self::RATE - 1) as f32;
            let weight = t * t * (3. - 2. * t);
            for ch in 0..2 {
                dst[ch] = src[ch] * (1. - weight) + dst[ch] * weight;
            }
            self.frames += 1;
        }
        self.frames < Self::RATE
    }
}

fn run_mixer(
    root: PathBuf, receiver: mpsc::Receiver<Message>, native: bool, mut waiting: bool,
    opened: &OnceLock<Instant>,
) {
    let started = Instant::now();
    let sfx = root.join("assets/sfx");
    let mut theme = Track::open(&sfx.join("PS5_Home_Menu.mp3"));
    let effects: HashMap<_, _> = Cue::FILES
        .into_iter()
        .filter_map(|cue| {
            let (path, gain) = cue.source(&root);
            let effect = Effect::load(cue, &path, gain).or_else(|| {
                let default = cue.path(&root);
                if path == default { return None; }
                Effect::load(cue, &default, cue.asset().1)
            })?;
            Some((cue, effect))
        })
        .collect();

    // Streams drop before the device. Decode/prebuffer on this worker, away from the renderer.
    let mut device = None;
    let mut music = None;
    let mut schedule = super::themes::Schedule::default();
    let mut previews = super::themes::Mixer::default();
    let stereo = theme.as_ref().is_some_and(|t| t.info.channels == 2 && t.info.sample_rate == 44_100);
    let mut streams = HashMap::<Cue, Stream>::new();
    let mut profile = 0;
    let mut playing = false;
    let mut handoff = native && std::env::var_os("PS5_WC_SKIP_WELCOME").is_some();
    let mut login_fade = None;
    let mut requested = 0.0;
    let mut level = 0.0;
    let mut effects_level = 1.0;
    let mut last_step = Instant::now();
    let mut entrance = None;
    let mut balance = 1.0;
    let mut pending = Vec::new();
    // Music has its own stream, so a longer decode buffer absorbs scheduling
    // delays without delaying navigation effects or pausing music on launch.
    let chunk = theme.as_ref().map_or(0, |track| {
        (track.info.sample_rate as usize / 8).max(1) * track.info.channels as usize
    });
    let mut samples = vec![0.0; chunk];
    let mut next_device_attempt = Instant::now();
    let mut route_ready = None;
    let mut notice_after = None;
    let mut deferred_notice: Option<Instant> = None;
    let mut soften_start = false;
    if waiting {
        // OutputReady normally arrives immediately. Give a cold session time
        // to replace auto_null before letting SDL try its own fallback.
        next_device_attempt += Duration::from_millis(3200);
    }
    let mut full_since = None;
    let mut reconnect = false;
    let mut switching_sink = false;
    let mut attempts = 0;
    loop {
        if reconnect || switching_sink {
            if reconnect {
                tracing::warn!("LarpStation audio output stopped responding, reconnecting");
            }
            streams.clear();
            music = None;
            device = None;
            playing = false;
            full_since = None;
            reconnect = false;
            attempts = 0;
            next_device_attempt = Instant::now();
            if switching_sink {
                // A real output replaced a temporary sink. Resume the ongoing
                // entrance at its original time, without the error retry delay.
                switching_sink = false;
                handoff = native && std::env::var_os("PS5_WC_SKIP_WELCOME").is_some();
                if let Some(start) = entrance {
                    pending.push((Cue::Home, start));
                }
            } else {
                next_device_attempt += Duration::from_millis(250);
            }
        }
        let timeout = if device.is_none() {
            Some(next_device_attempt.saturating_duration_since(Instant::now()))
        } else if music.is_some() && (level != requested || entrance.is_some() || balance != 1.) {
            Some(Duration::from_millis(8))
        } else if requested > 0.0 && music.is_some() {
            Some(Duration::from_millis(60))
        } else {
            None
        };
        let timeout = match deferred_notice {
            Some(at) => {
                let delay = at.saturating_duration_since(Instant::now());
                Some(timeout.map_or(delay, |t| t.min(delay)))
            }
            None => timeout,
        };
        let message = match timeout {
            Some(timeout) => match receiver.recv_timeout(timeout) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => {
                let Ok(message) = receiver.recv() else { break };
                Some(message)
            }
        };
        match message {
            Some(Message::Profile(index)) if index < PROFILES.len() => profile = index,
            Some(Message::Profile(_)) => (),
            Some(Message::CancelEntrance) => {
                pending.retain(|(cue, _)| !matches!(cue, Cue::Home | Cue::Peripherals));
                entrance = None;
                deferred_notice = None;
                notice_after = None;
            }
            Some(Message::OutputReady) => {
                if waiting {
                    waiting = false;
                    route_ready = Some(started.elapsed());
                    next_device_attempt = Instant::now();
                    // If the timeout opened a fallback before the server
                    // had a real sink, reconnect to the now usable output.
                    switching_sink = device.is_some();
                    continue;
                }
            }
            Some(Message::Theme(command)) => {
                if stereo {
                    schedule.receive(command);
                }
            }
            Some(Message::Mix(target, volume)) => {
                if target != requested {
                    last_step = Instant::now();
                    requested = target;
                }
                if effects_level != volume {
                    effects_level = volume;
                    if volume == 0.0 {
                        pending.clear();
                        entrance = None;
                        deferred_notice = None;
                        notice_after = None;
                    }
                    for (cue, stream) in &streams {
                        stream.gain(effects[cue].gain * volume);
                        if volume == 0.0 {
                            unsafe { SDL_ClearAudioStream(stream.0.as_ptr()) };
                        }
                    }
                }
            }
            Some(Message::Cue(cue, requested_at)) => {
                if effects_level > 0.0 {
                    // Only the two login cues can outlive device discovery.
                    // Never accumulate a backlog of navigation ticks.
                    if device.is_none() {
                        pending.retain(|(old, _)| matches!(old, Cue::Home | Cue::Peripherals) && *old != cue);
                    }
                    pending.push((cue, requested_at));
                }
            }
            None => (),
        }
        if let Some(at) = deferred_notice.filter(|at| Instant::now() >= *at) {
            deferred_notice = None;
            pending.push((Cue::Peripherals, at));
        }
        let mut priming = false;
        if device.is_none() && Instant::now() >= next_device_attempt {
            device = Device::open(attempts < 4 && pulse_session());
            attempts += 1;
            next_device_attempt =
                Instant::now() + Duration::from_millis(if attempts < 4 { 100 } else { 750 });
            if let Some(device) = &device {
                // Prime the device with both streams before the first callback.
                // In particular, don't start the chime while seeking the song.
                priming = unsafe { SDL_PauseAudioDevice(device.0) };
                level = requested;
                soften_start = true;
                last_step = Instant::now();
                music = theme.as_ref().and_then(|track| Stream::new(&track.spec(), 0.25 * level * balance));
                if theme.is_some() && music.is_none() {
                    reconnect = true;
                    continue;
                }
                for cue in [Cue::Home, Cue::Peripherals] {
                    if let Some(stream) = effects.get(&cue).and_then(|effect| effect.bind(device)) {
                        streams.insert(cue, stream);
                    }
                }
                if opened.set(Instant::now()).is_ok() && native {
                    eprintln!("LarpStation sign-in: audio ready in {} ms (route_ms={}, fallback={waiting})",
                        started.elapsed().as_millis(), route_ready.unwrap_or_default().as_millis());
                    // Preserve the attack of login sounds held for a device.
                    // Leave ordinary navigation input timestamps alone.
                    let now = Instant::now();
                    for (cue, at) in &mut pending {
                        if *cue == Cue::Home {
                            notice_after = Some(now + Duration::from_millis(1000));
                        }
                        if matches!(cue, Cue::Home | Cue::Peripherals) { *at = now; }
                    }
                }
            }
        }
        let Some(device) = &device else { continue };
        for (cue, requested_at) in pending.drain(..) {
            if cue == Cue::Peripherals {
                if let Some(at) = notice_after.take().filter(|at| *at > Instant::now()) {
                    deferred_notice = Some(at);
                    continue;
                }
            }
            let late = requested_at.elapsed();
            if effects_level == 0.0 || late > cue.max_delay() {
                continue;
            }
            let mut cue = cue;
            while !effects.contains_key(&cue) {
                let Some(other) = cue.fallback() else { break };
                cue = other;
            }
            let variant = cue.profile(profile);
            let cue = if effects.contains_key(&variant) { variant } else { cue };
            let Some(effect) = effects.get(&cue) else {
                continue;
            };
            if let std::collections::hash_map::Entry::Vacant(entry) = streams.entry(cue) {
                if let Some(stream) = effect.bind(device) {
                    entry.insert(stream);
                } else {
                    reconnect = true;
                    break;
                }
            }
            if let Some(stream) = streams.get(&cue) {
                if cue.tick() {
                    if unsafe { SDL_GetAudioStreamQueued(stream.0.as_ptr()) } > 0 {
                        continue;
                    }
                } else {
                    unsafe { SDL_ClearAudioStream(stream.0.as_ptr()) };
                }
                stream.gain(effect.gain * effects_level);
                let mut samples = effect.playback(cue, late);
                if priming && matches!(cue, Cue::Home | Cue::Peripherals) {
                    soften_login(samples.to_mut(), effect.spec.channels as usize, effect.spec.frequency as usize);
                }
                if samples.is_empty() { continue; }
                if !stream.append(&samples) || !unsafe { SDL_FlushAudioStream(stream.0.as_ptr()) } {
                    reconnect = true;
                    break;
                }
                if cue == Cue::Home {
                    entrance = Some(requested_at);
                }
                tracing::debug!(?cue, delay_ms = late.as_millis(), "Queued Console DE sound");
            }
        }
        if let (Some(music), Some(track)) = (&music, &mut theme) {
            let now = Instant::now();
            if requested == 0. || effects_level == 0. || entrance.is_some_and(|start|
                now.saturating_duration_since(start) >= Duration::from_millis(2400)) {
                entrance = None;
            }
            let target = entrance.map_or(1., |start| entrance_gain(now.saturating_duration_since(start)));
            if level != requested || balance != target {
                let elapsed = now.saturating_duration_since(last_step);
                level = ramp(level, requested, elapsed);
                balance = ramp(balance, target, elapsed);
                music.gain(0.25 * level * balance);
            }
            last_step = now;
            if (level > 0.0) != playing {
                if level > 0.0 {
                    playing = music.bind(device);
                    if playing && std::mem::take(&mut handoff) {
                        if let Some((marker, now)) = greeter_position() {
                            if let Some(marker) = marker.strip_prefix("login ").filter(|_| stereo) {
                                login_fade = LoginFade::open(&root.join("state/sfx/login.flac"), marker, now);
                            } else if let Some(frame) = resume_frame(&marker, now, &track.info) {
                                if unsafe { sf_seek(track.file.as_ptr(), frame, 0) } != frame {
                                    track.rewind();
                                }
                            }
                        }
                    }
                    if !playing {
                        reconnect = true;
                        continue;
                    }
                } else {
                    unsafe {
                        SDL_UnbindAudioStream(music.0.as_ptr());
                        SDL_ClearAudioStream(music.0.as_ptr());
                    }
                    login_fade = None;
                    previews = super::themes::Mixer::default();
                    playing = false;
                }
            }
            let queued = if playing {
                unsafe { SDL_GetAudioStreamQueued(music.0.as_ptr()) }
            } else {
                0
            };
            let full = queued >= std::mem::size_of_val(samples.as_slice()) as i32;
            if queued < 0 || stalled(&mut full_since, Instant::now(), full) {
                reconnect = true;
                continue;
            }
            if playing && !full {
                let mut read = track.read(&mut samples);
                if read == 0 && track.rewind() {
                    read = track.read(&mut samples);
                }
                // Account for audio already queued before the next block reaches the speakers.
                let ahead = Duration::from_secs_f64(queued as f64 / (44_100. * 8.));
                schedule.apply(&mut previews, Instant::now() + ahead);
                if login_fade.as_mut().is_some_and(|fade| !fade.mix(&mut samples[..read])) {
                    login_fade = None;
                }
                previews.mix(&mut samples[..read]);
                if read > 0 && std::mem::take(&mut soften_start) {
                    soften_login(&mut samples[..read], track.info.channels as usize, track.info.sample_rate as usize);
                }
                reconnect |= !music.append(&samples[..read]);
            }
        }
        if priming && !unsafe { SDL_ResumeAudioDevice(device.0) } {
            reconnect = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_actions_play_one_contextual_cue_across_input_methods() {
        use smithay::input::keyboard::Keysym;
        let (sender, receiver) = mpsc::channel();
        let mut home = crate::home::Home::new_before_catalog();
        home.intro.done = true;
        home.swap_confirm = false;
        home.audio = Some(Audio::new(sender));
        home.audio_active = true;
        let cues = || receiver.try_iter().filter_map(|m| match m {
            Message::Cue(cue, _) => Some(cue),
            _ => None,
        }).collect::<Vec<_>>();
        home.press_gamepad(Keysym::Tab);
        assert_eq!(cues(), [Cue::Space]);
        home.press(Keysym::F3);
        assert_eq!(cues(), [Cue::Select]);
        home.press(Keysym::a);
        home.press(Keysym::BackSpace);
        assert_eq!(cues(), [Cue::Typing, Cue::Backspace]);
        home.toggle_control();
        assert_eq!(cues(), [Cue::ControlOpen]);
        let before = crate::home::Feedback::read(&home);
        home.control_error("Unavailable");
        before.play(&home, &crate::home::HomeAction::None, Some(Cue::Select));
        assert_eq!(cues(), [Cue::Error]);
        home.toggle_control();
        assert_eq!(cues(), [Cue::ControlClose]);
        // Play uses the ordinary confirmation. Never replay the boot sound.
        let before = crate::home::Feedback::read(&home);
        before.play(&home, &crate::home::HomeAction::LaunchGame {
            id: "42".into(), title: "Demo".into(), art: None,
        }, Some(Cue::Select));
        home.begin_launch("42".into(), "Demo".into(), None);
        assert_eq!(cues(), [Cue::Select]);
        home.hide();
        home.show();
        home.show();
        assert!(cues().is_empty());
        home.set_audio_active(false);
        home.hide();
        home.show();
        home.press(Keysym::F3);
        assert!(cues().is_empty());
    }

    #[test]
    fn dedicated_keyboard_sounds_stay_on_the_keyboard() {
        use crate::home::{Home, Page};
        use smithay::input::keyboard::Keysym;
        let (sender, receiver) = mpsc::channel();
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.swap_confirm = false;
        home.audio = Some(Audio::new(sender));
        home.audio_active = true;
        let cues = || receiver.try_iter().filter_map(|m| match m {
            Message::Cue(cue, _) => Some(cue),
            _ => None,
        }).collect::<Vec<_>>();

        home.open_page(Page::Settings);
        home.press_gamepad(Keysym::Return);
        home.press_gamepad(Keysym::Left);
        assert_eq!(cues(), [Cue::Select, Cue::Move]);
        home.category = 6;
        home.setting = 0;
        home.settings_options = true;
        home.mix[0] = 100;
        home.press(Keysym::Right);
        assert!(cues().is_empty());

        home.open_page(Page::Apps);
        home.open_library();
        home.press_gamepad(Keysym::Tab);
        home.press(Keysym::Escape);
        assert_eq!(cues(), [Cue::Move, Cue::Cancel]);
        for cue in [Cue::Slider, Cue::Space] {
            assert_eq!(cue.fallback(), Some(Cue::Move));
        }
        for cue in [Cue::CheckOn, Cue::CheckOff, Cue::SwitchOn, Cue::SwitchOff, Cue::Panel] {
            assert_eq!(cue.fallback(), Some(Cue::Select));
        }
        assert_eq!(Cue::PanelBack.fallback(), Some(Cue::Cancel));
        assert!(Cue::Panel.local_only() && Cue::PanelBack.local_only());

        let dir = std::env::temp_dir().join(format!("larp-cues-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("state/sfx")).unwrap();
        for (cue, name) in [
            (Cue::KeyMove, "keyboard-move.wav"), (Cue::Backspace, "backspace.wav"),
        ] {
            let file = dir.join("state/sfx").join(name);
            assert!(!cue.local_only());
            assert_eq!(cue.source(&dir).0, cue.path(&dir));
            std::fs::write(&file, []).unwrap();
            assert_eq!(cue.source(&dir), (file, 1.));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn profiles_only_replace_navigation_and_keep_a_default() {
        for (i, &movement) in [Cue::Move, Cue::Move1, Cue::Move2, Cue::Move3, Cue::Move4].iter().enumerate() {
            assert_eq!(Cue::Move.profile(i), movement);
            assert!(movement.tick());
            assert_eq!(Cue::Platinum.profile(i), Cue::Platinum);
            assert_eq!(Cue::Yes.profile(i), Cue::Yes);
            for cue in [Cue::Move, Cue::Select, Cue::Cancel] {
                let variant = cue.profile(i);
                if i > 0 { assert_eq!(variant.fallback(), Some(cue)); }
            }
        }
    }

    #[test]
    fn text_entry_plays_once_and_keeps_physical_password_keys_quiet() {
        use crate::home::{control::Panel, spotify_library::View, Home, Overlay, Page};
        use smithay::input::keyboard::Keysym;
        let (sender, receiver) = mpsc::channel();
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.swap_confirm = false;
        home.audio = Some(Audio::new(sender));
        home.audio_active = true;
        let cues = || receiver.try_iter().filter_map(|m| match m {
            Message::Cue(cue, _) => Some(cue),
            _ => None,
        }).collect::<Vec<_>>();

        home.open_search();
        home.open_search_keyboard();
        home.press_gamepad(Keysym::Return);
        assert_eq!(cues(), [Cue::Typing]);
        home.press_gamepad(Keysym::Right);
        assert_eq!(cues(), [Cue::KeyMove]);
        home.search = "x".repeat(48);
        home.press_gamepad(Keysym::Return);
        assert_eq!(cues(), [Cue::InvalidText]);
        assert_eq!(home.search.len(), 48);
        home.press(Keysym::Escape);
        home.toggle_control();
        home.control_panel = Some(Panel::Music);
        home.spotify_library.view = View::Setup;
        cues();
        home.press(Keysym::a);
        home.press_gamepad(Keysym::Return);
        assert_eq!(cues(), [Cue::Typing, Cue::Typing]);

        home.toggle_control();
        home.overlay = Overlay::None;
        home.open_page(Page::Settings);
        home.preview_devices("wifi");
        home.press_gamepad(Keysym::Down);
        home.press_gamepad(Keysym::Return);
        assert!(home.wifi_password_open());
        cues();
        home.press(Keysym::space);
        home.press(Keysym::a);
        home.press(Keysym::BackSpace);
        assert!(cues().is_empty());
        home.press_gamepad(Keysym::Right);
        home.press_gamepad(Keysym::Return);
        assert_eq!(cues(), [Cue::KeyMove, Cue::Typing]);
    }

    #[test]
    fn quiet_login_queues_both_cues_once_in_sync_with_home() {
        let (sender, receiver) = mpsc::channel();
        let mut home = crate::home::Home::new_before_catalog();
        home.do_not_disturb = true;
        home.status.mic = Some(true);
        home.audio = Some(Audio::new(sender));
        home.audio_active = true;
        home.intro = Default::default();
        home.intro.greeter_entrance = true;
        let start = Instant::now();
        home.begin_greeter_entrance(start);
        let frame = |ms| start + Duration::from_millis(ms);
        home.advance_intro(frame(50));
        assert!(receiver.try_recv().is_err());
        home.advance_intro(frame(80));
        assert!(matches!(receiver.try_recv(), Ok(Message::Cue(Cue::Home, _))));
        home.advance_intro(frame(1360));
        assert!(receiver.try_recv().is_err());
        home.advance_intro(frame(1380));
        assert!(matches!(receiver.try_recv(), Ok(Message::Cue(Cue::Peripherals, _))));
        assert!(home.status.opacity(frame(2800), true).is_some());
        home.advance_intro(frame(3600));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn greeter_aligns_the_row_and_both_sounds_to_slow_speakers() {
        let (sender, receiver) = mpsc::channel();
        let mut home = crate::home::Home::new_before_catalog();
        home.audio = Some(Audio::new(sender));
        home.audio_active = true;
        home.status.mic = Some(true);
        home.intro = Default::default();
        home.intro.greeter_entrance = true;
        let start = Instant::now();
        let frame = |ms| start + Duration::from_millis(ms);
        home.intro.audio_deadline = Some(frame(2650));
        home.begin_greeter_entrance(frame(256));
        home.advance_intro(frame(2400));
        assert_eq!(home.intro.phase(frame(2400)).unwrap().entrance, Some(0.));
        assert!(receiver.try_recv().is_err());
        home.audio.as_ref().unwrap().opened.set(frame(2468)).unwrap();
        home.advance_intro(frame(2470));
        assert!(matches!(receiver.try_recv(), Ok(Message::Cue(Cue::Home, at)) if at == frame(2468)));
        home.advance_intro(frame(3767));
        assert!(receiver.try_recv().is_err());
        home.advance_intro(frame(3770));
        assert!(matches!(receiver.try_recv(), Ok(Message::Cue(Cue::Peripherals, _))));
        home.advance_intro(frame(6300));
        assert!(home.intro.done && receiver.try_recv().is_err());
    }

    #[test]
    fn greeter_preserves_warm_timing_and_limits_wait_for_a_missing_device() {
        let start = Instant::now();
        let frame = |ms| start + Duration::from_millis(ms);
        for (opened, expected) in [(Some(frame(100)), 326), (None, 2650)] {
            let (sender, receiver) = mpsc::channel();
            let mut home = crate::home::Home::new_before_catalog();
            home.audio = Some(Audio::new(sender));
            home.audio_active = true;
            home.intro = Default::default();
            home.intro.greeter_entrance = true;
            home.intro.audio_deadline = Some(frame(2650));
            home.begin_greeter_entrance(frame(256));
            if let Some(at) = opened {
                home.audio.as_ref().unwrap().opened.set(at).unwrap();
            }
            home.advance_intro(frame(expected - 1));
            assert!(receiver.try_recv().is_err());
            home.advance_intro(frame(expected));
            assert!(matches!(receiver.try_recv(), Ok(Message::Cue(Cue::Home, at)) if at == frame(expected)));
            assert!(home.intro.audio_deadline.is_none());
        }
    }

    #[test]
    fn greeter_input_can_bypass_audio_discovery() {
        let (sender, receiver) = mpsc::channel();
        let mut home = crate::home::Home::new_before_catalog();
        home.audio = Some(Audio::new(sender));
        home.audio_active = true;
        home.intro = Default::default();
        home.intro.greeter_entrance = true;
        let start = Instant::now();
        home.intro.audio_deadline = Some(start + Duration::from_millis(2650));
        home.begin_greeter_entrance(start);
        home.advance_intro(start);
        assert!(home.input_ready(false, start));
        home.finish_intro();
        home.advance_intro(start + Duration::from_secs(3));
        assert!(matches!(receiver.try_recv(), Ok(Message::CancelEntrance)));
        assert!(home.intro.audio_deadline.is_none() && receiver.try_recv().is_err());
    }

    #[test]
    fn slow_device_discovery_has_one_bounded_login_notification() {
        let (sender, receiver) = mpsc::channel();
        let mut home = crate::home::Home::new_before_catalog();
        home.do_not_disturb = false;
        home.audio = Some(Audio::new(sender));
        home.audio_active = true;
        home.intro = Default::default();
        home.intro.greeter_entrance = true;
        let start = Instant::now();
        home.begin_greeter_entrance(start);
        home.advance_intro(start + Duration::from_millis(1800));
        assert!(matches!(receiver.try_recv(), Ok(Message::Cue(Cue::Home, at)) if at == start + Duration::from_millis(70)));
        assert!(!home.intro.notices);
        home.advance_intro(start + Duration::from_millis(2740));
        assert!(matches!(receiver.try_recv(), Ok(Message::Cue(Cue::Peripherals, _))));
        home.update_controller(1, Some(95));
        home.update_microphone(true);
        home.advance_intro(start + Duration::from_secs(4));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn interrupt_cancels_pending_login_audio_before_any_new_input() {
        let (sender, receiver) = mpsc::channel();
        let mut home = crate::home::Home::new_before_catalog();
        home.audio = Some(Audio::new(sender));
        home.audio_active = true;
        home.intro = Default::default();
        home.intro.greeter_entrance = true;
        let start = Instant::now();
        home.begin_greeter_entrance(start);
        home.advance_intro(start + Duration::from_millis(90));
        home.finish_intro();
        home.advance_intro(start + Duration::from_secs(5));
        assert!(matches!(receiver.try_recv(), Ok(Message::Cue(Cue::Home, _))));
        assert!(matches!(receiver.try_recv(), Ok(Message::CancelEntrance)));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn late_entrance_joins_the_correct_frame_without_a_click() {
        let effect = Effect {
            spec: AudioSpec { format: FLOAT, channels: 2, frequency: 48_000 },
            data: [0.5, -0.5].repeat(48_000),
            gain: 1.,
        };
        let late = Duration::from_millis(370);
        let joined = effect.playback(Cue::Home, late);
        assert_eq!(joined.len(), 630 * 48 * 2);
        assert_eq!(&joined[..2], &[0., 0.]);
        assert_eq!(&joined[960..962], &[0.5, -0.5]);
        assert_eq!(effect.playback(Cue::Move, late).len(), effect.data.len());
        assert_eq!(effect.playback(Cue::Home, Duration::ZERO).as_ref(), effect.data);
        assert_eq!(entrance_gain(Duration::ZERO), 1.);
        assert_eq!(entrance_gain(Duration::from_millis(160)), 0.75);
        assert_eq!(entrance_gain(Duration::from_millis(1510)), 0.75);
        assert_eq!(entrance_gain(Duration::from_millis(2400)), 1.);
    }

    #[test]
    #[ignore = "requires an isolated SDL disk output"]
    fn interface_disk_mix() {
        assert_eq!(std::env::var("SDL_AUDIO_DRIVER").as_deref(), Ok("disk"));
        let output = PathBuf::from(std::env::var_os("SDL_AUDIO_DISK_OUTPUT_FILE").unwrap());
        assert!(!output.exists());
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (sender, receiver) = mpsc::channel();
        let worker = thread::spawn(move || run_mixer(path, receiver, false, false, &OnceLock::new()));
        let audio = Audio::new(sender);
        let wait = |ms| thread::sleep(Duration::from_millis(ms));
        let offset = || std::fs::metadata(&output).unwrap().len() as usize;
        audio.mix(0., 0.);
        wait(350);
        audio.cue(Cue::Select);
        wait(450);
        let muted = offset();
        assert!(muted > 0);
        audio.mix(0., 1.);
        let mut ranges = Vec::new();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for cue in Cue::FILES.into_iter().filter(|cue| !cue.local_only()) {
            let start = offset();
            audio.cue(cue);
            let track = Track::open(&cue.path(&root)).unwrap();
            wait(180 + (1000 * track.info.frames / i64::from(track.info.sample_rate)) as u64);
            ranges.push((cue, start, offset()));
        }
        drop(audio);
        worker.join().unwrap();
        let raw = std::fs::read(output).unwrap();
        let peak = |data: &[u8]| data.chunks_exact(2).map(|v| {
            i16::from_ne_bytes([v[0], v[1]]).unsigned_abs()
        }).max().unwrap();
        assert!(peak(&raw[..muted]) < 4);
        for (cue, start, end) in ranges {
            let level = peak(&raw[start..end]);
            assert!((256..32767).contains(&level), "{cue:?} peak {level}");
        }
    }

    #[test]
    #[ignore = "requires an isolated SDL disk output"]
    fn late_device_disk_mix() {
        assert_eq!(std::env::var("SDL_AUDIO_DRIVER").as_deref(), Ok("disk"));
        let output = PathBuf::from(std::env::var_os("SDL_AUDIO_DISK_OUTPUT_FILE").unwrap());
        assert!(!output.exists());
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (sender, receiver) = mpsc::channel();
        let worker = thread::spawn(move || run_mixer(path, receiver, true, true, &OnceLock::new()));
        let audio = Audio::new(sender);
        audio.mix(0., 1.);
        audio.cue(Cue::Home);
        thread::sleep(Duration::from_millis(1300));
        audio.cue(Cue::Peripherals);
        // Match the observed 2331 ms cold-device startup.
        thread::sleep(Duration::from_millis(1031));
        assert!(!output.exists(), "played to a temporary sink");
        audio.output_ready();
        thread::sleep(Duration::from_millis(2300));
        drop(audio);
        worker.join().unwrap();
        let raw = std::fs::read(output).unwrap();
        let peak = |ms: usize, end: usize| raw[ms * 44100 * 4 / 1000..end * 44100 * 4 / 1000]
            .chunks_exact(2).map(|v| i16::from_ne_bytes([v[0], v[1]]).unsigned_abs()).max().unwrap();
        let home = peak(0, 800);
        let popup = peak(1000, 1900);
        let first = peak(0, 20);
        eprintln!("Delayed output peaks: first 20 ms {first}, Home {home}, devices {popup}");
        assert!(first < home / 6, "startup chime had a hard attack");
        // Home has a long, quiet tail. Its peak alone in the second
        // window is below 4000, so it must not pass as the popup.
        assert!(home > 5000 && popup > 4200);
    }

    #[test]
    #[ignore = "requires an isolated SDL disk output"]
    fn login_disk_mix() {
        assert_eq!(std::env::var("SDL_AUDIO_DRIVER").as_deref(), Ok("disk"));
        let output = PathBuf::from(std::env::var_os("SDL_AUDIO_DISK_OUTPUT_FILE").unwrap());
        assert!(!output.exists());
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (sender, receiver) = mpsc::channel();
        let worker = thread::spawn(move || run_mixer(path, receiver, false, false, &OnceLock::new()));
        let mut home = crate::home::Home::new_before_catalog();
        home.intro = Default::default();
        home.intro.greeter_entrance = true;
        home.status.mic = Some(true);
        home.audio = Some(Audio::new(sender));
        home.mix = [100, 100];
        home.set_audio_active(true);
        let start = Instant::now();
        home.begin_greeter_entrance(start);
        while start.elapsed() < Duration::from_millis(4400) {
            home.advance_intro(Instant::now());
            thread::sleep(Duration::from_millis(8));
        }
        drop(home);
        worker.join().unwrap();
        let raw = std::fs::read(&output).unwrap();
        let samples: Vec<_> = raw.chunks_exact(2).map(|v| i16::from_ne_bytes([v[0], v[1]]).unsigned_abs()).collect();
        // SDL's disk driver defaults to stereo signed 16-bit PCM at 44.1 kHz.
        // Check music alone after both effects have finished, too.
        assert!(samples.len() > 4 * 44100 * 2);
        assert!(samples.iter().all(|v| *v < 32767));
        for chunk in samples.chunks_exact(2 * 4410) {
            assert!(chunk.iter().any(|v| *v > 32), "silent 100 ms in login mix");
        }
    }

    #[test]
    fn login_attack_is_smooth_for_mono_chimes_and_stereo_music() {
        for (rate, channels) in [(48_000, 1), (44_100, 2)] {
            let mut samples = vec![1.; rate / 8 * channels];
            soften_login(&mut samples, channels, rate);
            assert_eq!(samples[0], 0.);
            let mut prev = 0.;
            for frame in samples.chunks_exact(channels) {
                assert!(frame.iter().all(|s| *s == frame[0]));
                assert!((0.0..0.0005).contains(&(frame[0] - prev)));
                prev = frame[0];
            }
            assert_eq!(prev, 1.);
        }
    }

    #[test]
    fn login_cues_expire_before_the_next_event() {
        assert!(Cue::Home.max_delay() < Duration::from_millis(1300));
        assert!(Cue::Peripherals.max_delay() >= Duration::from_millis(450));
        assert_eq!(Cue::Move.max_delay(), Duration::from_millis(250));
    }

    #[test]
    fn local_login_crossfade_wraps_and_ends_on_clean_stereo_frame() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sfx/PS5_Home_Menu.mp3");
        let mut login = LoginFade::open(&path, "1000 0", 1000).unwrap();
        let last = login.track.info.frames - 20;
        assert_eq!(unsafe { sf_seek(login.track.file.as_ptr(), last, 0) }, last);
        let mut block = vec![0.5; 2 * 5512];
        assert!(login.mix(&mut block));
        assert!(block[0].abs() < 0.2);
        for _ in 0..7 {
            block.fill(0.5);
            assert!(login.mix(&mut block));
        }
        block.fill(0.5);
        assert!(!login.mix(&mut block));
        assert_eq!(login.frames, 44100);
        assert!(block[6..].iter().all(|v| *v == 0.5));
        assert!(LoginFade::open(&path, "1000 0", 65000).is_none());
    }

    #[test]
    fn greeter_music_advances_through_login_and_wraps_at_song_end() {
        let info = SfInfo { frames: 441_000, sample_rate: 44_100, seekable: 1, ..Default::default() };
        assert_eq!(resume_frame("4000 1000", 4500, &info), Some(154_350));
        assert_eq!(resume_frame("20500 1000", 21250, &info), Some(11_025));
        for marker in ["", "1 0", "70000 80000", "90000 0", "70000 -1", "3 4 5"] {
            assert_eq!(resume_frame(marker, 80000, &info), None);
        }
    }

    #[test]
    fn stalled_output_requires_two_seconds_without_a_refill() {
        let mut since = None;
        let start = Instant::now();
        let later = |ms| start + Duration::from_millis(ms);
        assert!(!stalled(&mut since, start, true));
        assert!(!stalled(&mut since, later(1999), true));
        assert!(!stalled(&mut since, later(2000), false));
        assert!(!stalled(&mut since, later(8000), true));
        assert!(stalled(&mut since, later(10000), true));
    }

    #[test]
    fn fades_reverse_without_jumping_and_stop_at_target() {
        let half = ramp(0., 1., Duration::from_millis(120));
        assert_eq!(half, 0.5);
        assert_eq!(ramp(half, 0.45, Duration::from_millis(80)), 0.45);
        assert_eq!(ramp(half, 0., Duration::from_secs(1)), 0.);
    }

    #[test]
    fn effects_decode_and_have_headroom() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for cue in Cue::FILES {
            let (file, gain) = cue.asset();
            let path = cue.path(&root);
            if cue.local_only() {
                assert!(path.starts_with(root.join("state/sfx")));
                continue;
            }
            assert!(path.starts_with(root.join("assets/sfx")));
            assert_ne!(file, "PS5_Startup.mp3");
            let mut track = Track::open(&path).unwrap_or_else(|| panic!("{file}"));
            let mut samples = vec![0.0; (track.info.frames * i64::from(track.info.channels)) as usize];
            assert!(track.read(&mut samples) > 0, "{file}");
            let peak = samples.into_iter().map(f32::abs).fold(0.0, f32::max) * gain * FULL_VOLUME_GAIN;
            assert!(peak > 0.0 && peak <= 1.0, "{file}: {peak}");
        }
    }
}

pub(super) fn preview_samples(path: &Path, rate: usize, seconds: usize) -> Option<Vec<f32>> {
    let mut track = Track::open(path)?;
    if track.info.channels != 2 || track.info.sample_rate != rate as i32 { return None; }
    let frames = usize::try_from(track.info.frames).ok()?.min(rate * seconds);
    let mut samples = vec![0.; frames * 2];
    let got = track.read(&mut samples);
    samples.truncate(got);
    Some(samples)
}
