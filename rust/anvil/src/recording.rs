//! Bounded framebuffer delivery to an encoder owned by a worker thread.
use crate::{
    capture::{Frame, Media},
    state::Backend,
    AnvilState,
};
use smithay::reexports::calloop::channel::{channel, Event};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Sender},
        Arc, OnceLock,
    },
    time::{Duration, Instant},
};

pub(super) const VIDEO_WIDTH: i32 = 1920;
pub(super) const VIDEO_HEIGHT: i32 = 1080;
const FPS: u32 = 60;
const INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / FPS as u64);
// Four 1080p frames absorb short audio/encoder stalls and bound the queue to 32 MiB.
const MAX_QUEUED_FRAMES: usize = 4;
const SEGMENT_FRAMES: u64 = FPS as u64 * 2;
const REPLAY_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingAction {
    Manual,
    Replay,
    SaveRecent,
}

#[derive(Debug)]
pub(crate) enum Update {
    State(bool, bool),
    Saving,
    Saved(PathBuf),
    Error(String),
    Media(Vec<Media>),
}

enum Request {
    Frame(Frame, Instant),
    Toggle(RecordingAction, String, mpsc::SyncSender<Vec<u8>>),
    SaveRecent,
    Stop,
    Finish(String),
}

#[derive(Debug, Default)]
pub(crate) struct Recording {
    requests: Option<Sender<Request>>,
    returned_pixels: Option<mpsc::Receiver<Vec<u8>>>,
    queued_frames: Arc<AtomicUsize>,
    active: Arc<AtomicBool>,
    next: Option<Instant>,
    damaged: bool,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Recording {
    pub(crate) fn toggle(&mut self, action: RecordingAction, group: String) {
        if let Some(requests) = &self.requests {
            if action == RecordingAction::SaveRecent {
                let _ = requests.send(Request::SaveRecent);
                return;
            }
            self.active.store(false, Ordering::Relaxed);
            self.next = None;
            // Replacing the channel releases buffers from the previous recording.
            let (recycle, returned) = mpsc::sync_channel(1);
            self.returned_pixels = Some(returned);
            let _ = requests.send(Request::Toggle(action, group, recycle));
        }
    }
    pub(super) fn take_pixels(&self) -> Vec<u8> {
        self.returned_pixels
            .as_ref()
            .and_then(|rx| rx.try_recv().ok())
            .unwrap_or_default()
    }

    pub(crate) fn cancel(&mut self, error: String) {
        self.active.store(false, Ordering::Relaxed);
        self.returned_pixels = None;
        if let Some(requests) = &self.requests {
            let _ = requests.send(Request::Finish(error));
        }
    }

    pub(crate) fn active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }
    pub(super) fn observe_damage(&mut self, changed: bool) {
        self.damaged |= changed;
    }

    pub(crate) fn due(&self, presentation: Instant) -> bool {
        self.active()
            && self.queued_frames.load(Ordering::Relaxed) < MAX_QUEUED_FRAMES
            && self
                .next
                .is_none_or(|next| self.damaged && presentation + INTERVAL / 2 >= next)
    }
    pub(crate) fn frame(&mut self, frame: Frame, presentation: Instant) {
        // Select the refresh nearest each video slot. A slightly early refresh
        // on a 60 Hz display must not cost an entire frame.
        self.next = Some(next_tick(
            self.next.unwrap_or(presentation),
            presentation + INTERVAL / 2,
        ));
        self.damaged = false;
        // The compositor is the sole producer. Reserve one slot before sending so
        // a slow FFmpeg pipe never creates a backlog of expensive GPU readbacks.
        if let Some(requests) = &self.requests {
            self.queued_frames.fetch_add(1, Ordering::Relaxed);
            if requests.send(Request::Frame(frame, presentation)).is_err() {
                self.active.store(false, Ordering::Relaxed);
                self.queued_frames.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        if let Some(requests) = &self.requests {
            let _ = requests.send(Request::Stop);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

// Stay on the original video timeline when a display refresh misses a slot.
fn next_tick(deadline: Instant, now: Instant) -> Instant {
    let late = now.saturating_duration_since(deadline);
    let phase = Duration::from_nanos((late.as_nanos() % INTERVAL.as_nanos()) as u64);
    now + (INTERVAL - phase)
}

pub(crate) fn install<B: Backend + 'static>(state: &mut AnvilState<B>) {
    let (updates, receive) = channel();
    if state
        .handle
        .insert_source(receive, |event, _, state| {
            if let Event::Msg(update) = event {
                match update {
                    Update::State(manual, replay) => state.home.recording_status(manual, replay),
                    Update::Saving => state.home.recording_saving(),
                    Update::Saved(path) => state.home.media_saved(path),
                    Update::Error(error) => {
                        if !state.capture.recording.active() {
                            state.capture.recording.returned_pixels = None;
                        }
                        state.home.recording_error(error);
                    }
                    Update::Media(media) => state.home.update_media(media),
                }
            }
        })
        .is_err()
    {
        return;
    }
    let root = state.home.root.clone();
    let (requests, commands) = mpsc::channel();
    let queued_frames = state.capture.recording.queued_frames.clone();
    let active = state.capture.recording.active.clone();
    state.capture.recording.requests = Some(requests);
    let worker = std::thread::spawn(move || {
        let emit = |update| {
            let _ = updates.send(update);
        };
        let mut encoder: Option<Encoder> = None;
        let mut recycle: Option<mpsc::SyncSender<Vec<u8>>> = None;
        let mut last = None;
        let mut incoming = None;
        let mut tick = Instant::now();
        let mut maintenance = Instant::now();
        loop {
            // Sleep indefinitely while idle. Once we have an encoder and an
            // image, its next video frame is the only timer we need.
            let request = if incoming.is_some() {
                // Fill the preceding video slots before taking the next queued image.
                None
            } else if encoder.is_some() && last.is_some() {
                // Allow fresh pixels to arrive before repeating a static frame.
                // GPU delivery jitter does not move the video presentation clock.
                let wait = (tick + INTERVAL * 2).saturating_duration_since(Instant::now());
                match commands.recv_timeout(wait) {
                    Ok(request) => Some(request),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            } else {
                let Ok(request) = commands.recv() else { break };
                Some(request)
            };
            if let Some(request) = request {
                match request {
                    Request::Frame(frame, presentation) => {
                        if encoder.is_some() {
                            if last.is_none() {
                                tick = presentation;
                            }
                            incoming = Some((presentation, frame));
                        }
                        queued_frames.fetch_sub(1, Ordering::Relaxed);
                    }
                    Request::Stop => {
                        if let Some(mut encoder) = encoder.take() {
                            let _ = encoder.finish();
                        }
                        active.store(false, Ordering::Relaxed);
                        return;
                    }
                    Request::Finish(reason) => {
                        let mut message = format!("Recording interrupted: {reason}");
                        if let Some(mut previous) = encoder.take() {
                            match previous.finish() {
                                Ok(Some(path)) => emit(Update::Saved(path)),
                                Ok(None) => (),
                                Err(error) => message.push_str(&format!(" ({error})")),
                            }
                        }
                        last = None;
                        incoming = None;
                        active.store(false, Ordering::Relaxed);
                        emit(Update::State(false, false));
                        emit(Update::Error(message));
                        emit(Update::Media(crate::capture::media_library(&root)));
                    }
                    Request::SaveRecent => {
                        let result = encoder
                            .as_mut()
                            .ok_or_else(|| "Enable Replay Buffer before saving recent gameplay.".to_owned())
                            .and_then(Encoder::mark_replay);
                        match result {
                            Ok(()) => emit(Update::Saving),
                            Err(error) => emit(Update::Error(error)),
                        }
                    }
                    Request::Toggle(action, group, return_pixels) => {
                        recycle = Some(return_pixels);
                        let same = encoder
                            .as_ref()
                            .is_some_and(|encoder| encoder.replay == (action == RecordingAction::Replay));
                        if let Some(mut previous) = encoder.take() {
                            if !previous.replay && previous.started {
                                emit(Update::Saving);
                            }
                            match previous.finish() {
                                Ok(Some(path)) => emit(Update::Saved(path)),
                                Ok(None) => (),
                                Err(error) => emit(Update::Error(error)),
                            }
                            emit(Update::Media(crate::capture::media_library(&root)));
                        }
                        last = None;
                        incoming = None;
                        if !same {
                            match Encoder::new(&root, group, action == RecordingAction::Replay) {
                                Ok(next) => encoder = Some(next),
                                Err(error) => emit(Update::Error(error)),
                            }
                        }
                        active.store(encoder.is_some(), Ordering::Relaxed);
                        emit(Update::State(false, false));
                        tick = Instant::now();
                    }
                }
            }
            let mut failed = false;
            let next_frame = incoming.take_if(|(time, _)| *time <= tick + INTERVAL / 2);
            let new_frame = next_frame.is_some();
            if let Some((_, frame)) = next_frame {
                if let Some(previous) = last.replace(frame) {
                    if let Some(recycle) = &recycle {
                        let _ = recycle.try_send(previous.bytes);
                    }
                }
            }
            if let (Some(encoder), Some(frame)) = (encoder.as_mut(), last.as_ref()) {
                if new_frame || incoming.is_some() || Instant::now() >= tick + INTERVAL * 2 {
                    let first_frame = !encoder.started;
                    match encoder.write(frame) {
                        Ok(()) if first_frame => emit(Update::State(!encoder.replay, encoder.replay)),
                        Ok(()) => (),
                        Err(error) => {
                            emit(Update::Error(error));
                            failed = true;
                        }
                    }
                    tick += INTERVAL;
                }
            }
            if let Some(e) = encoder.as_mut().filter(|e| e.replay) {
                if let Some(result) = e.poll_save(false) {
                    match result {
                        Ok(path) => {
                            emit(Update::Saved(path));
                            emit(Update::Media(crate::capture::media_library(&root)));
                        }
                        Err(error) => emit(Update::Error(error)),
                    }
                }
            }
            if failed {
                encoder = None;
                last = None;
                incoming = None;
                active.store(false, Ordering::Relaxed);
                emit(Update::State(false, false));
            }
            if maintenance.elapsed() >= Duration::from_secs(1) {
                if let Some(encoder) = encoder.as_mut().filter(|e| e.replay) {
                    encoder.prune();
                }
                maintenance = Instant::now();
            }
        }
        if let Some(mut encoder) = encoder {
            let _ = encoder.finish();
        }
        active.store(false, Ordering::Relaxed);
    });
    state.capture.recording.worker = Some(worker);
}

struct Encoder {
    root: PathBuf,
    group: String,
    replay: bool,
    dir: PathBuf,
    output: PathBuf,
    child: Option<Child>,
    input: Option<ChildStdin>,
    started: bool,
    size: Option<(u32, u32)>,
    x264: bool,
    frames: u64,
    pending: Option<u64>,
    saving: Option<std::thread::JoinHandle<Result<PathBuf, String>>>,
}
impl Encoder {
    fn new(root: &Path, group: String, replay: bool) -> Result<Self, String> {
        let encoders = Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()
            .map_err(|_| "Install FFmpeg to record gameplay.".to_owned())?;
        if !encoders.status.success() {
            return Err("Could not initialize FFmpeg.".into());
        }
        let x264 = String::from_utf8_lossy(&encoders.stdout).contains(" libx264 ");
        let dir = root.join("state/recordings").join(&group);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S-%f").to_string();
        let dir = if replay {
            let ring = dir.join(format!(".replay-{stamp}"));
            fs::create_dir(&ring).map_err(|e| e.to_string())?;
            ring
        } else {
            dir
        };
        let output = dir.join(format!("{stamp}.mp4"));
        Ok(Self {
            root: root.to_owned(),
            group,
            replay,
            dir,
            output,
            child: None,
            input: None,
            started: false,
            size: None,
            x264,
            frames: 0,
            pending: None,
            saving: None,
        })
    }
    fn start(&mut self, frame: &Frame) -> Result<(), String> {
        let (width, height) = frame.size;
        let mut command = Command::new("ffmpeg");
        command.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
            "-video_size",
            &format!("{width}x{height}"),
            "-framerate",
            &FPS.to_string(),
            "-i",
            "pipe:0",
        ]);
        // Record the monitor of the output selected when recording starts.
        let monitor = (!cfg!(test))
            .then(|| {
                Command::new("pactl")
                    .arg("get-default-sink")
                    .output()
                    .ok()
                    .filter(|out| out.status.success())
                    .and_then(|out| String::from_utf8(out.stdout).ok())
                    .map(|sink| format!("{}.monitor", sink.trim()))
            })
            .flatten();
        if cfg!(test) {
            // Verify sound through the real encoder without sampling the user's audio.
            command.args([
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000",
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
            ]);
        } else if let Some(monitor) = monitor.as_deref() {
            // Request 10 ms of stereo 48 kHz PCM per packet so audio arrives within a video frame.
            command.args([
                "-f",
                "pulse",
                "-fragment_size",
                "1920",
                "-i",
                monitor,
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
            ]);
            // Keep live audio from making FFmpeg queue seconds of video before reading the pipe.
            // Older releases predate the configurable shortest-stream buffer.
            static HAS_SHORTEST_BUFFER: OnceLock<bool> = OnceLock::new();
            if *HAS_SHORTEST_BUFFER.get_or_init(|| {
                Command::new("ffmpeg")
                    .args(["-shortest_buf_duration", "0.05", "-version"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success())
            }) {
                command.args(["-shortest_buf_duration", "0.05"]);
            }
        } else {
            command.args(["-an"]);
        }
        let filters = frame.filters();
        let filter = format!(
            "{filters}scale={VIDEO_WIDTH}:{VIDEO_HEIGHT}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos,\
             pad={VIDEO_WIDTH}:{VIDEO_HEIGHT}:(ow-iw)/2:(oh-ih)/2,setsar=1"
        );
        let threads = std::thread::available_parallelism()
            .map_or(2, usize::from)
            .div_ceil(2)
            .clamp(1, 4)
            .to_string();
        let gop = SEGMENT_FRAMES.to_string();
        command.args(["-filter_threads", &threads, "-vf", &filter]);
        if self.x264 {
            command.args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "18",
                "-tune",
                "zerolatency",
                "-keyint_min",
                &gop,
                "-sc_threshold",
                "0",
            ]);
        } else {
            command.args(["-c:v", "mpeg4", "-q:v", "2"]);
        }
        command.args([
            "-threads",
            &threads,
            "-pix_fmt",
            "yuv420p",
            "-shortest",
            "-g",
            &gop,
        ]);
        if self.replay {
            command
                .args([
                    "-force_key_frames",
                    "expr:gte(t,n_forced*2)",
                    "-f",
                    "segment",
                    "-segment_format_options",
                    "video_track_timescale=60000",
                    "-segment_time",
                    "2",
                    "-reset_timestamps",
                    "1",
                    "-segment_list_size",
                    "16",
                    "-segment_list_type",
                    "csv",
                    "-segment_list",
                ])
                .arg(self.dir.join("segments.csv"))
                .arg(self.dir.join("part-%08d.mp4"));
        } else {
            command
                .args(["-movflags", "+faststart"])
                .arg(self.output.with_extension("part.mp4"));
        }
        let log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.join("state/recording.log"))
            .map_err(|e| e.to_string())?;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(|e| e.to_string())?;
        self.input = child.stdin.take();
        self.child = Some(child);
        self.started = true;
        self.size = Some(frame.size);
        Ok(())
    }
    fn write(&mut self, frame: &Frame) -> Result<(), String> {
        if !self.started {
            self.start(frame)?;
        }
        if self.size != Some(frame.size) {
            return Err("Recording stopped because the display size changed. Start a new recording.".into());
        }
        self.input
            .as_mut()
            .ok_or_else(|| "Recording encoder has stopped.".to_owned())?
            .write_all(&frame.bytes)
            .map_err(|e| format!("Recording encoder stopped: {e}. See state/recording.log."))?;
        self.frames += 1;
        Ok(())
    }
    fn segments(&self) -> Vec<PathBuf> {
        fs::read_to_string(self.dir.join("segments.csv"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let file = line.split(',').next()?.trim_matches('"');
                let path = self.dir.join(Path::new(file).file_name()?);
                path.is_file().then_some(path)
            })
            .collect()
    }
    fn prune(&mut self) {
        let segments = self.segments();
        // FFmpeg can be rewriting its index. Never prune from an empty snapshot.
        if segments.is_empty() {
            return;
        }
        let latest = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "mp4"))
            .max();
        // The current segment is still being written and is absent from the CSV.
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "mp4")
                && Some(&path) != latest.as_ref()
                && !segments.contains(&path)
            {
                let _ = fs::remove_file(path);
            }
        }
        let mut total: u64 = segments
            .iter()
            .filter_map(|p| p.metadata().ok())
            .map(|m| m.len())
            .sum();
        for (index, path) in segments.iter().enumerate() {
            if segments.len() - index <= 15 && total <= REPLAY_BYTES {
                break;
            }
            if let Ok(meta) = path.metadata() {
                if fs::remove_file(path).is_ok() {
                    total = total.saturating_sub(meta.len());
                }
            }
        }
    }
    // The command follows all submitted frames in the same FIFO. Keep a
    // frame number, since FFmpeg may not close that segment for two seconds.
    fn mark_replay(&mut self) -> Result<(), String> {
        if !self.replay {
            return Err("Stop manual recording and enable Replay Buffer first.".into());
        }
        if self.frames == 0 {
            return Err("The replay buffer is still filling.".into());
        }
        if self.pending.is_some() || self.saving.is_some() {
            return Err("A replay is already being saved.".into());
        }
        self.pending = Some(self.frames);
        Ok(())
    }

    fn poll_save(&mut self, finishing: bool) -> Option<Result<PathBuf, String>> {
        if let Some(end) = self.pending {
            let part = (end - 1) / SEGMENT_FRAMES;
            if !finishing && (self.frames <= (part + 1) * SEGMENT_FRAMES || self.frames % 6 != 0) {
                return None;
            }
            let name = format!("part-{part:08}.mp4");
            let mut files = self.segments();
            let Some(index) = files.iter().position(|p| p.ends_with(&name)) else {
                if !finishing && self.frames < end + u64::from(FPS) * 6 {
                    return None;
                }
                self.pending = None;
                return Some(Err("Replay segment was not finalized.".into()));
            };
            self.pending = None;
            files.truncate(index + 1);
            let start = files.len().saturating_sub(15);
            let frames = (files.len() - start - 1) as u64 * SEGMENT_FRAMES + (end - 1) % SEGMENT_FRAMES + 1;
            let output = self.root.join("state/recordings").join(&self.group).join(format!(
                "{}-replay.mp4",
                chrono::Local::now().format("%Y-%m-%d_%H-%M-%S-%f")
            ));
            // Pin the closed files while the ring continues writing and pruning.
            let snapshot = self.dir.join("saving");
            let prepare = || -> std::io::Result<()> {
                fs::create_dir(&snapshot)?;
                let mut list = String::from("ffconcat version 1.0\n");
                for file in &files[start..] {
                    let name = file.file_name().unwrap();
                    fs::hard_link(file, snapshot.join(name))?;
                    list.push_str(&format!("file '{}'\nduration 2.0\n", name.to_string_lossy()));
                }
                fs::write(snapshot.join("list.ffconcat"), list)
            };
            if let Err(error) = prepare() {
                let _ = fs::remove_dir_all(&snapshot);
                return Some(Err(format!("Could not prepare replay: {error}")));
            }
            self.saving = Some(std::thread::spawn(move || {
                let result = export_replay(&snapshot, &output, frames);
                let _ = fs::remove_dir_all(snapshot);
                result
            }));
        }
        if !finishing && !self.saving.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.saving
                .take()?
                .join()
                .unwrap_or_else(|_| Err("Replay export stopped.".into())),
        )
    }
    fn finish(&mut self) -> Result<Option<PathBuf>, String> {
        self.input.take();
        let Some(mut child) = self.child.take() else {
            return if self.replay {
                Ok(None)
            } else {
                Err("Recording ended before the first frame arrived.".into())
            };
        };
        // Closing the video input lets FFmpeg flush and finalize the container.
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(
                    "Recording finalization timed out. The partial file is in state/recordings.".into(),
                );
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        if self.replay {
            let saved = self.poll_save(true).transpose();
            let _ = fs::remove_dir_all(&self.dir);
            return saved;
        }
        if !result.success() {
            return Err("Could not finalize recording. See state/recording.log.".into());
        }
        fs::rename(self.output.with_extension("part.mp4"), &self.output).map_err(|e| e.to_string())?;
        thumbnail(&self.output);
        Ok(Some(self.output.clone()))
    }
}
fn export_replay(snapshot: &Path, path: &Path, frames: u64) -> Result<PathBuf, String> {
    let part = path.with_extension("part.mp4");
    let result = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "concat",
            "-safe",
            "1",
            "-i",
        ])
        .arg(snapshot.join("list.ffconcat"))
        // MP4 parts use a 60 kHz clock. Rebuild continuous CFR timestamps
        // without re-encoding, independent of AAC padding at segment edges.
        // Allow one AAC packet of priming at the cutoff. -frames:v fixes the exact video end.
        .args([
            "-c",
            "copy",
            "-frames:v",
            &frames.to_string(),
            "-bsf:v",
            "setts=ts=N*1000:duration=1000",
            "-video_track_timescale",
            "60000",
            "-t",
            &format!("{:.6}", frames as f64 / FPS as f64 + 0.025),
            "-movflags",
            "+faststart",
        ])
        .arg(&part)
        .output()
        .map_err(|e| e.to_string())?;
    if !result.status.success() {
        let _ = fs::remove_file(part);
        return Err(format!(
            "Could not save replay: {}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    fs::rename(part, path).map_err(|e| e.to_string())?;
    thumbnail(path);
    Ok(path.to_owned())
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.input.take();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(worker) = self.saving.take() {
            let _ = worker.join();
        }
        if self.replay {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}
fn thumbnail(path: &Path) {
    let _ = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf", "scale=640:-2"])
        .arg(path.with_extension("jpg"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::utils::Transform;
    #[test]
    fn recorder_keeps_its_phase_and_skips_expired_ticks() {
        let start = Instant::now();
        for delay in [
            Duration::ZERO,
            Duration::from_millis(4),
            INTERVAL - Duration::from_nanos(1),
        ] {
            assert_eq!(next_tick(start, start + delay), start + INTERVAL);
        }
        assert_eq!(
            next_tick(start, start + INTERVAL * 8 + Duration::from_millis(3)),
            start + INTERVAL * 9
        );
    }

    #[test]
    fn busy_encoder_skips_readback_before_copying_a_frame() {
        let (send, receive) = mpsc::channel();
        let mut recording = Recording::default();
        recording.requests = Some(send);
        recording.active.store(true, Ordering::Relaxed);
        let now = Instant::now();
        assert!(recording.due(now));
        let frame = || Frame {
            bytes: vec![],
            size: (0, 0),
            flipped: false,
            transform: Transform::Normal,
            group: String::new(),
        };
        for i in 0..MAX_QUEUED_FRAMES {
            let time = now + INTERVAL * i as u32;
            recording.observe_damage(true);
            assert!(recording.due(time));
            recording.frame(frame(), time);
        }
        let first = now;
        let now = now + INTERVAL * (MAX_QUEUED_FRAMES - 1) as u32;
        recording.observe_damage(true);
        assert!(!recording.due(now + INTERVAL));
        assert!(matches!(receive.recv().unwrap(), Request::Frame(_, t) if t == first));
        recording.queued_frames.fetch_sub(1, Ordering::Relaxed);
        recording.observe_damage(false);
        assert!(!recording.due(now + INTERVAL / 4));
        assert!(recording.due(now + INTERVAL - Duration::from_micros(250)));
        recording.damaged = false;
        assert!(!recording.due(now + INTERVAL * 60));
        recording.cancel("Test capture interrupted".into());
        assert!(!recording.due(now + INTERVAL));
    }

    #[test]
    fn encodes_manual_video_and_finalizes_recent_gameplay() {
        let root = std::env::temp_dir().join(format!("ps5-wc-record-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let mut frame = Frame {
            bytes: vec![0; 160 * 90 * 4],
            size: (160, 90),
            flipped: false,
            transform: Transform::Normal,
            group: "Steam-42".into(),
        };
        for pixel in frame.bytes.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[40, 110, 200, 255]);
        }
        let mut manual = Encoder::new(&root, "Steam-42".into(), false).unwrap();
        for _ in 0..45 {
            manual.write(&frame).unwrap();
        }
        let path = manual.finish().unwrap().unwrap();
        probe(&path);
        assert!(path.with_extension("jpg").is_file());
        let mut replay = Encoder::new(&root, "Steam-42".into(), true).unwrap();
        assert!(replay.mark_replay().is_err());
        for (encoder, end) in [
            (&mut replay, 121),
            (&mut Encoder::new(&root, "Steam-42".into(), true).unwrap(), 119),
        ] {
            encoder.x264 &= end == 121;
            for _ in 1..end {
                encoder.write(&frame).unwrap();
            }
            let mut marker = Frame {
                bytes: [255, 0, 0, 255].repeat(160 * 90),
                size: frame.size,
                flipped: false,
                transform: Transform::Normal,
                group: frame.group.clone(),
            };
            encoder.write(&marker).unwrap();
            encoder.mark_replay().unwrap();
            assert!(encoder.mark_replay().is_err());
            marker.bytes.fill(0);
            let mut saved = None;
            if end == 121 {
                for _ in 0..180 {
                    encoder.write(&marker).unwrap();
                    if let Some(result) = encoder.poll_save(false) {
                        saved = Some(result.unwrap());
                        break;
                    }
                }
            }
            let clip = saved.or(encoder.finish().unwrap()).unwrap();
            assert!(!encoder.dir.exists());
            probe(&clip);
            let audio = Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(&clip)
                .args(["-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "s16le", "-"])
                .output()
                .unwrap();
            assert!(
                audio.status.success(),
                "{}",
                String::from_utf8_lossy(&audio.stderr)
            );
            let samples = audio.stdout.len() / 2;
            assert!(
                samples.abs_diff(end * 800) < 4096,
                "audio length {samples} for {end} frames"
            );
            assert!(audio
                .stdout
                .chunks_exact(2)
                .any(|v| i16::from_le_bytes([v[0], v[1]]) > 1000));
            let decoded = Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(&clip)
                .args(["-vf", "scale=1:1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
                .output()
                .unwrap();
            assert_eq!(
                decoded.stdout.len(),
                end * 3,
                "{}",
                String::from_utf8_lossy(&decoded.stderr)
            );
            assert!(
                decoded.stdout[(end - 1) * 3] > 200,
                "the frame at Share must survive"
            );
        }
        let library = crate::capture::media_library(&root);
        assert_eq!(library.len(), 3);
        assert!(library.iter().all(|item| item.group == "Steam-42"));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn replay_pruning_preserves_active_segment_and_bounds_disk_use() {
        let root = std::env::temp_dir().join(format!("ps5-wc-replay-limit-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let mut replay = Encoder::new(&root, "Desktop".into(), true).unwrap();
        let mut index = String::new();
        for number in 0..21 {
            let name = format!("part-{number:08}.mp4");
            fs::File::create(replay.dir.join(&name))
                .unwrap()
                .set_len(8 * 1024 * 1024)
                .unwrap();
            if number < 20 {
                index.push_str(&format!("{name},0,2\n"));
            }
        }
        fs::write(replay.dir.join("segments.csv"), index).unwrap();
        replay.prune();
        let complete = replay.segments();
        assert!(complete.len() <= 15);
        assert!(
            complete
                .iter()
                .map(|path| path.metadata().unwrap().len())
                .sum::<u64>()
                <= REPLAY_BYTES
        );
        assert!(replay.dir.join("part-00000020.mp4").exists());
        drop(replay);
        fs::remove_dir_all(root).unwrap();
    }

    fn probe(path: &Path) {
        let output = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name,width,height,avg_frame_rate",
                "-of",
                "csv=p=0",
            ])
            .arg(path)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line == "h264,1920,1080,60/1" || line == "mpeg4,1920,1080,60/1"),
            "{:?}",
            output
        );
    }
}
