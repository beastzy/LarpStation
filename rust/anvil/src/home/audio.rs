use std::{
    collections::HashMap,
    ffi::{c_char, c_void, CStr, CString},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Cue {
    Home,
    Peripherals,
    Move,
    Select,
    Cancel,
    ControlOpen,
    ControlClose,
    Screenshot,
    RecordStart,
    RecordSaved,
    Notification,
    Achievement,
    Error,
    OptionsOpen,
    OptionsClose,
    Dialog,
    Typing,
}

impl Cue {
    const ALL: [Self; 17] = [
        Self::Home,
        Self::Peripherals,
        Self::Move,
        Self::Select,
        Self::Cancel,
        Self::ControlOpen,
        Self::ControlClose,
        Self::Screenshot,
        Self::RecordStart,
        Self::RecordSaved,
        Self::Notification,
        Self::Achievement,
        Self::Error,
        Self::OptionsOpen,
        Self::OptionsClose,
        Self::Dialog,
        Self::Typing,
    ];

    fn asset(self) -> (&'static str, f32) {
        match self {
            Self::Home => ("PS5_Home.mp3", 4.0),
            Self::Peripherals => ("PS5_Peripherals.mp3", 2.1),
            Self::Move => ("PS5_Change.mp3", 4.0),
            Self::Select => ("PS5_Select.mp3", 2.1),
            Self::Cancel => ("Cancel.mp3", 2.1),
            Self::ControlOpen => ("Open Control Center.mp3", 2.9),
            Self::ControlClose => ("Close Control Center.mp3", 2.9),
            Self::Screenshot => ("Take Screenshot.mp3", 2.8),
            Self::RecordStart => ("record-start.wav", 1.8),
            Self::RecordSaved => ("record-saved.wav", 1.8),
            Self::Notification => ("notification.wav", 1.65),
            Self::Achievement => ("achievement.wav", 1.85),
            Self::Error => ("error.wav", 1.7),
            Self::OptionsOpen => ("Open Option Menu.mp3", 2.1),
            Self::OptionsClose => ("Close Option Menu.mp3", 2.1),
            Self::Dialog => ("Open Dialog.mp3", 2.1),
            Self::Typing => ("Text Input.mp3", 2.1),
        }
    }
}

#[derive(Debug)]
pub(super) struct Audio {
    sender: Sender<Message>,
    ready: Arc<AtomicBool>,
}

enum Message {
    OutputReady,
    Cue(Cue, Instant),
    Mix(f32, f32),
}

impl Audio {
    pub(super) fn start(root: &Path, native: bool) -> Self {
        let (send, receive) = mpsc::channel();
        let sfx = root.join("assets/sfx");
        let ready = Arc::new(AtomicBool::new(false));
        let worker_ready = ready.clone();
        thread::spawn(move || run(sfx, receive, worker_ready, native));
        Self { sender: send, ready }
    }

    pub(super) fn output_ready(&self) {
        let _ = self.sender.send(Message::OutputReady);
    }

    pub(super) fn cue(&self, cue: Cue) {
        let _ = self.sender.send(Message::Cue(cue, Instant::now()));
    }

    pub(super) fn mix(&self, music: f32, effects: f32) {
        let _ = self.sender.send(Message::Mix(music, effects));
    }

    pub(super) fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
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

fn pulse_session() -> bool {
    std::env::var_os("SDL_AUDIO_DRIVER").is_none()
        && std::env::var_os("SDL_AUDIODRIVER").is_none()
        && (std::env::var_os("PULSE_SERVER").is_some()
            || std::env::var_os("XDG_RUNTIME_DIR")
                .is_some_and(|dir| Path::new(&dir).join("pulse/native").exists()))
}

impl Device {
    fn open(prefer_pulse: bool) -> Option<Self> {
        unsafe {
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
                        tracing::info!(driver = ?CStr::from_ptr(driver), output = ?CStr::from_ptr(name), "PS5-WC audio connected");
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
    fn bind(&self, device: &Device) -> Option<Stream> {
        Stream::new(&self.spec, self.gain).filter(|stream| stream.bind(device))
    }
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

fn run(root: PathBuf, receiver: mpsc::Receiver<Message>, ready: Arc<AtomicBool>, native: bool) {
    let mut theme = Track::open(&root.join("PS5_Home_Menu.mp3"));
    let effects: HashMap<_, _> = Cue::ALL
        .into_iter()
        .filter_map(|cue| {
            let (name, gain) = cue.asset();
            let mut track = Track::open(&root.join(name))?;
            let mut data = vec![0.0; (track.info.frames * i64::from(track.info.channels)) as usize];
            let got = track.read(&mut data);
            data.truncate(got);
            if cue == Cue::Move {
                let channels = track.info.channels as usize;
                let rate = track.info.sample_rate as usize;
                // Keep the audible part of the tick and let the tapered tail
                // finish before another tick, even during held navigation.
                data.truncate(rate * 140 / 1000 * channels);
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
            Some((
                cue,
                Effect {
                    spec: track.spec(),
                    data,
                    gain,
                },
            ))
        })
        .collect();

    // Streams drop before the device. Decode/prebuffer on this worker, away from the renderer.
    let mut device = None;
    let mut music = None;
    let mut streams = HashMap::<Cue, Stream>::new();
    let mut playing = false;
    let mut requested = 0.0;
    let mut level = 0.0;
    let mut effects_level = 1.0;
    let mut last_step = Instant::now();
    let mut pending = Vec::new();
    // Music has its own stream, so a longer decode buffer absorbs scheduling
    // delays without delaying navigation effects or pausing music on launch.
    let chunk = theme.as_ref().map_or(0, |track| {
        (track.info.sample_rate as usize / 8).max(1) * track.info.channels as usize
    });
    let mut samples = vec![0.0; chunk];
    let mut next_device_attempt = Instant::now();
    // Reuse the existing native session sink probe. Never wait indefinitely
    // for pactl on minimal distributions or delay nested and explicit drivers.
    let mut waiting = native && pulse_session();
    if waiting {
        next_device_attempt += Duration::from_secs(2);
    }
    let mut full_since = None;
    let mut reconnect = false;
    let mut attempts = 0;
    loop {
        if reconnect {
            tracing::warn!("PS5-WC audio output stopped responding, reconnecting");
            ready.store(false, Ordering::Release);
            streams.clear();
            music = None;
            device = None;
            playing = false;
            full_since = None;
            reconnect = false;
            attempts = 0;
            next_device_attempt = Instant::now() + Duration::from_millis(250);
        }
        let timeout = if device.is_none() {
            Some(next_device_attempt.saturating_duration_since(Instant::now()))
        } else if music.is_some() && level != requested {
            Some(Duration::from_millis(8))
        } else if requested > 0.0 && music.is_some() {
            Some(Duration::from_millis(60))
        } else {
            None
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
            Some(Message::OutputReady) => {
                if waiting {
                    waiting = false;
                    next_device_attempt = Instant::now();
                    // If the timeout opened a fallback before the server
                    // had a real sink, reconnect to the now usable output.
                    reconnect = device.is_some();
                    continue;
                }
            }
            Some(Message::Mix(target, volume)) => {
                if target != requested {
                    last_step = Instant::now();
                    requested = target;
                }
                if effects_level != volume {
                    effects_level = volume;
                    for (cue, stream) in &streams {
                        stream.gain(effects[cue].gain * volume);
                    }
                }
            }
            Some(Message::Cue(cue, requested_at)) => pending.push((cue, requested_at)),
            None => (),
        }
        if device.is_none() && Instant::now() >= next_device_attempt {
            device = Device::open(attempts < 4 && pulse_session());
            attempts += 1;
            next_device_attempt =
                Instant::now() + Duration::from_millis(if attempts < 4 { 100 } else { 750 });
            if let Some(device) = &device {
                music = theme
                    .as_ref()
                    .and_then(|track| Stream::new(&track.spec(), 0.25 * level));
                if theme.is_some() && music.is_none() {
                    reconnect = true;
                    continue;
                }
                for cue in [Cue::Home, Cue::Peripherals] {
                    if let Some(stream) = effects.get(&cue).and_then(|effect| effect.bind(device)) {
                        streams.insert(cue, stream);
                    }
                }
                ready.store(true, Ordering::Release);
                tracing::debug!("Console DE audio mixer ready");
            }
        }
        let Some(device) = &device else {
            // Keep only the latest cue while the login audio service starts.
            if pending.len() > 1 {
                pending.drain(..pending.len() - 1);
            }
            continue;
        };
        for (cue, requested_at) in pending.drain(..) {
            // Never replay stale input after a device or session becomes available.
            if effects_level == 0.0 || requested_at.elapsed() > Duration::from_millis(250) {
                continue;
            }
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
                if cue == Cue::Move {
                    if unsafe { SDL_GetAudioStreamQueued(stream.0.as_ptr()) } > 0 {
                        continue;
                    }
                } else {
                    unsafe { SDL_ClearAudioStream(stream.0.as_ptr()) };
                }
                stream.gain(effect.gain * effects_level);
                if !stream.append(&effect.data) || !unsafe { SDL_FlushAudioStream(stream.0.as_ptr()) } {
                    reconnect = true;
                    break;
                }
                tracing::debug!(?cue, "Queued Console DE sound");
            }
        }
        if let (Some(music), Some(track)) = (&music, &mut theme) {
            if level != requested {
                let now = Instant::now();
                level = ramp(level, requested, now.duration_since(last_step));
                last_step = now;
                music.gain(0.25 * level);
            }
            if (level > 0.0) != playing {
                if level > 0.0 {
                    playing = music.bind(device);
                    if !playing {
                        reconnect = true;
                        continue;
                    }
                } else {
                    unsafe { SDL_UnbindAudioStream(music.0.as_ptr()) };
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
                reconnect |= !music.append(&samples[..read]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sfx");
        for cue in Cue::ALL {
            let (file, gain) = cue.asset();
            let mut track = Track::open(&root.join(file)).unwrap_or_else(|| panic!("{file}"));
            let mut samples = vec![0.0; (track.info.frames * i64::from(track.info.channels)) as usize];
            assert!(track.read(&mut samples) > 0, "{file}");
            let peak = samples.into_iter().map(f32::abs).fold(0.0, f32::max) * gain * FULL_VOLUME_GAIN;
            assert!(peak > 0.0 && peak <= 1.0, "{file}: {peak}");
        }
    }
}
