//! Per-game music is optional. The compositor only sends changes in focus,
//! the loader handles all discovery, transcoding and preview decoding.
mod cache;
mod history;
mod menu;
mod mixer;
mod search;
mod sources;

use history::{History, Lookup};
use super::{audio::Audio, Home, Overlay, Page};
pub(super) use mixer::{Command, Mixer, Schedule};
use serde_json::{json, Value};
use smithay::reexports::calloop::channel::{channel, Event};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Weak,
    },
    time::{Duration, Instant},
};

type Game = (String, String);
const LIMITS: [u64; 4] = [64, 128, 256, 512];

#[derive(Debug, Clone)]
struct Options {
    enabled: bool,
    discover: bool,
    online: bool,
    search: bool,
    prefetch: bool,
    volume: u8,
    fade_ms: u64,
    limit: usize,
    // An empty path explicitly selects Home. Absent keys mean automatic.
    choices: HashMap<String, PathBuf>,
}

impl Options {
    fn read(path: &Path) -> Self {
        let v: Value = fs::read(path)
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default();
        Self {
            enabled: v["enabled"].as_bool().unwrap_or(true),
            discover: v["discover"].as_bool().unwrap_or(true),
            online: v["online"].as_bool().unwrap_or(false),
            search: v["search"].as_bool().unwrap_or(false),
            prefetch: v["prefetch"].as_bool().unwrap_or(false),
            volume: v["volume"].as_u64().unwrap_or(100).min(100) as u8,
            fade_ms: v["fade_ms"].as_u64().unwrap_or(1500).clamp(500, 3000),
            limit: v["limit"].as_u64().unwrap_or(2).min(3) as usize,
            choices: serde_json::from_value(v["choices"].clone()).unwrap_or_default(),
        }
    }
    fn write(&self, path: &Path) -> std::io::Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let bytes = serde_json::to_vec_pretty(&json!({
            "enabled":self.enabled,"discover":self.discover,"online":self.online,"search":self.search,
            "prefetch":self.prefetch,"volume":self.volume,"fade_ms":self.fade_ms,"limit":self.limit,"choices":self.choices
        }))?;
        fs::write(&tmp, bytes)?;
        fs::rename(tmp, path)
    }
    fn search_new_games(&self) -> bool {
        self.enabled && self.discover && self.online && self.search && self.prefetch
    }
    fn bytes(&self) -> u64 {
        LIMITS[self.limit] * 1024 * 1024
    }
}

#[derive(Debug)]
enum Job {
    Scan { games: Vec<Game>, retry: bool },
    Prepared(String, Result<PathBuf, &'static str>),
    Configure(Options),
    Focus { serial: u64, game: Option<Game>, active: bool, local_only: bool },
    Browse(Game),
    Clear,
}

enum Reply {
    Usage(u64),
    Status(String, &'static str),
    Tracks(String, Vec<PathBuf>),
    Error(&'static str),
}

#[derive(Debug)]
pub(super) struct Themes {
    options: Options,
    jobs: Option<Arc<mpsc::Sender<Job>>>,
    selected: Option<String>,
    local_only: bool,
    active: bool,
    serial: Arc<AtomicU64>,
    usage: u64,
    status: HashMap<String, &'static str>,
    menu: Option<menu::Menu>,
    cursor: usize,
    tracks: Vec<PathBuf>,
    loading: bool,
    error: Option<&'static str>,
}

impl Themes {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            options: Options::read(&root.join("state/game-themes.json")),
            jobs: None,
            selected: None,
            local_only: false,
            active: false,
            serial: Arc::default(),
            usage: 0,
            status: HashMap::new(),
            menu: None,
            cursor: 0,
            tracks: vec![],
            loading: false,
            error: None,
        }
    }
    pub(super) fn setting_value(&self) -> &'static str {
        if self.options.enabled {
            "On"
        } else {
            "Off"
        }
    }
    pub(super) fn reset_menu(&mut self) {
        self.menu = None;
        self.tracks.clear();
    }
    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }
}

impl Home {
    pub(super) fn scan_themes(&self) {
        self.queue_themes(false);
    }

    fn queue_themes(&self, retry: bool) {
        if self.themes.jobs.is_some() {
            self.themes.send(Job::Scan {
                games: self.games.iter().map(|g| (g.id.clone(), g.label.clone())).collect(),
                retry,
            });
        }
    }

    // Follow the game behind the guide, even when the guide covers a library
    // page. Extra browsing surfaces may only use local files or existing cache.
    fn theme_focus(&self) -> (Option<&super::Entry>, bool) {
        let overlay = if self.control_open() { self.overlay_before_control } else { self.overlay };
        match overlay {
            Overlay::Hubs => (self.hubs.theme_game(), true),
            Overlay::None | Overlay::More if self.page == Page::Games => {
                if self.library.open {
                    let selected = self.library.selected;
                    let game = (overlay == Overlay::More || self.library_focused(selected))
                        .then(|| self.library_entry(selected)).flatten();
                    (game, true)
                } else {
                    (self.carousel_entry(self.game).filter(|g| !g.id.is_empty()), false)
                }
            }
            _ => (None, true),
        }
    }

    pub(super) fn sync_theme(&mut self, force: bool) {
        let Some(audio) = &self.audio else { return };
        if self.themes.jobs.is_none() {
            return;
        }
        let options = &self.themes.options;
        let active = self.audio_active
            && !self.external_music()
            && self.visible
            && self.launch.is_none()
            && self.mix[0] > 0
            && options.enabled
            && options.volume > 0;
        let (entry, local_only) = if active { self.theme_focus() } else { (None, true) };
        if !force && self.themes.active == active && entry.map(|e| &e.id) == self.themes.selected.as_ref()
            && (entry.is_none() || self.themes.local_only == local_only) {
            return;
        }
        let game = entry.map(|e| (e.id.clone(), e.label.clone()));
        self.themes.active = active;
        self.themes.local_only = local_only;
        self.themes.selected = game.as_ref().map(|g| g.0.clone());
        let serial = self.themes.serial.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let delay = if !active {
            0
        } else if game.is_some() {
            800
        } else {
            250
        };
        audio.theme(Command::Focus {
            serial,
            due: Instant::now() + Duration::from_millis(delay),
            volume: f32::from(options.volume) / 100.,
            fade: Duration::from_millis(options.fade_ms),
        });
        self.themes.send(Job::Focus { serial, game, active, local_only });
    }
}

pub(super) fn install<B: crate::state::Backend + 'static>(state: &mut crate::AnvilState<B>) {
    let (tx, rx) = channel();
    let (jobs, requests) = mpsc::channel();
    let jobs = Arc::new(jobs);
    let completion = Arc::downgrade(&jobs);
    let Some(audio) = state.home.audio.clone() else {
        return;
    };
    if state
        .handle
        .insert_source(rx, |event, _, state| {
            let Event::Msg(reply) = event else { return };
            let t = &mut state.home.themes;
            match reply {
                Reply::Usage(bytes) => t.usage = bytes,
                Reply::Status(id, value) => {
                    t.status.insert(id, value);
                }
                Reply::Tracks(id, tracks) => {
                    if !matches!(&t.menu,Some(menu::Menu::Game((game,_))) if game == &id) {
                        return;
                    }
                    t.loading = false;
                    t.tracks = tracks;
                }
                Reply::Error(message) => t.error = Some(message),
            }
            if t.menu.is_some() {
                state.home.changed();
            }
        })
        .is_err()
    {
        return;
    }
    let opts = state.home.themes.options.clone();
    let serial = state.home.themes.serial.clone();
    let settings = state.home.root.join("state/game-themes.json");
    if std::thread::Builder::new()
        .name("game-themes".into())
        .spawn(move || {
            worker(requests, completion, audio, opts, serial, settings, |reply| {
                let _ = tx.send(reply);
            })
        })
        .is_ok()
    {
        state.home.themes.jobs = Some(jobs);
        state.home.scan_themes();
        state.home.sync_theme(false);
    }
}

fn worker(
    requests: mpsc::Receiver<Job>,
    completion: Weak<mpsc::Sender<Job>>,
    audio: Audio,
    mut opts: Options,
    serial: Arc<AtomicU64>,
    settings: PathBuf,
    reply: impl Fn(Reply),
) {
    let dir = cache::directory();
    let mut index = None;
    let history = History::new(&settings, &dir);
    let mut scanned = HashSet::new();
    let mut queue: VecDeque<(usize, Game)> = VecDeque::new();
    let mut misses = HashSet::new();
    let mut last_clip: Option<(PathBuf, std::sync::Weak<mixer::Clip>)> = None;
    let mut focus = None;
    let mut local_focus = None;
    // Only one download runs at once. A slow network must never hold up a cache hit.
    let mut pending: Option<Arc<AtomicBool>> = None;
    let mut waiting = None;
    let mut active = false;
    let mut next = Instant::now();
    let mut search_after = next;
    let mut usage = cache::trim(&dir, opts.bytes());
    let mut initial = Some(opts.search_new_games() && settings.is_file() && usage > 0);
    reply(Reply::Usage(usage));
    loop {
        let job = if focus.is_none() && (!active || pending.is_some() || queue.is_empty()) {
            match requests.recv() {
                Ok(j) => Some(j),
                Err(_) => break,
            }
        } else {
            match requests.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(j) => Some(j),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(_) => break,
            }
        };
        match job {
            Some(Job::Configure(options)) => {
                if opts.choices != options.choices
                    || opts.discover != options.discover
                    || opts.online != options.online
                    || opts.search != options.search
                    || opts.prefetch != options.prefetch
                    || opts.enabled != options.enabled
                {
                    if let Some(cancel) = &pending {
                        cancel.store(true, Ordering::Relaxed);
                    }
                    waiting = None;
                    misses.clear();
                    scanned.clear();
                    queue.clear();
                    index = None;
                }
                opts = options;
                if opts.write(&settings).is_err() {
                    reply(Reply::Error("Could not save music settings"));
                }
                usage = cache::trim(&dir, opts.bytes());
                reply(Reply::Usage(usage));
            }
            Some(Job::Scan { games, retry }) => {
                if retry && pending.is_some() {
                    reply(Reply::Error("Wait for the current theme to finish, then rescan."));
                    continue;
                }
                if let Some(upgrading) = initial.take() {
                    history.initialize(if upgrading { &games } else { &[] });
                }
                if retry {
                    if opts.search { history.retry_missing(&games); }
                    scanned.clear();
                    misses.clear();
                    queue.clear();
                    index = None;
                }
                if !opts.enabled { continue; }
                // Catalog refreshes also happen when covers, order or playtime change.
                let ids: HashSet<_> = games.iter().map(|g| g.0.as_str()).collect();
                scanned.retain(|id: &String| ids.contains(id.as_str()));
                queue.retain(|(_, (id, _))| ids.contains(id.as_str()));
                let old_len = queue.len();
                for (position, (id, title)) in games.into_iter().enumerate() {
                    if !scanned.insert(id.clone()) { continue; }
                    if opts.online && opts.search && !opts.choices.contains_key(&id) {
                        let label = match history.lookup(&id) {
                            Lookup::New => None,
                            Lookup::Ready(_) => Some("Cached"),
                            Lookup::Missing => Some("No preview"),
                        };
                        if let Some(label) = label {
                            reply(Reply::Status(id, label));
                            continue;
                        }
                    }
                    queue.push_back((position, (id, title)));
                }
                if queue.len() > old_len {
                    index = None;
                    if old_len == 0 && focus.is_none() {
                        next = Instant::now() + Duration::from_secs(5);
                    }
                }
            }
            Some(Job::Focus { serial: n, game, active: playing, local_only }) => {
                local_focus = local_only.then_some(n);
                active = playing;
                waiting = None;
                search_after = Instant::now() + Duration::from_millis(800);
                focus = game.map(|game| (n, game));
                next = if focus.is_some() {
                    Instant::now() + Duration::from_millis(250)
                } else {
                    next.max(Instant::now() + Duration::from_secs(2))
                };
            }
            Some(Job::Browse((id, title))) => {
                let tracks = index.get_or_insert_with(sources::Index::scan).browse(&id, &title);
                reply(Reply::Tracks(id, tracks));
            }
            Some(Job::Prepared(id, result)) => {
                let cancelled = pending.take().is_some_and(|flag| flag.load(Ordering::Relaxed));
                let mut retry_focus = waiting.take();
                if !cancelled {
                    match result {
                        Ok(_) => {
                            reply(Reply::Status(id, "Cached"));
                            usage = cache::trim(&dir, opts.bytes());
                            reply(Reply::Usage(usage));
                        }
                        Err(reason) => {
                            if matches!(&retry_focus, Some((_, (game, _))) if game == &id) {
                                retry_focus = None;
                            }
                            reply(Reply::Status(id.clone(), reason));
                            misses.insert(id);
                        }
                    }
                }
                if retry_focus.is_some() {
                    focus = retry_focus;
                    next = Instant::now();
                }
            }
            Some(Job::Clear) => {
                if let Some(cancel) = &pending {
                    cancel.store(true, Ordering::Relaxed);
                }
                waiting = None;
                queue.clear();
                focus = None;
                usage = cache::trim(&dir, 0);
                reply(Reply::Usage(usage));
            }
            None => {
                let (generation, position, (id, title)) = if let Some((n, game)) = focus.take() {
                    (Some(n), 0, game)
                } else if let Some((position, game)) = queue.pop_front() {
                    (None, position, game)
                } else {
                    continue;
                };
                next = Instant::now() + Duration::from_millis(25);
                if misses.contains(&id)
                    || !opts.enabled
                    || generation.is_some_and(|n| n != serial.load(Ordering::Relaxed))
                {
                    continue;
                }
                let Some(source) = index
                    .get_or_insert_with(sources::Index::scan)
                    .resolve(&id, &title, &opts)
                else {
                    let reason = if opts.choices.contains_key(&id) {
                        "File unavailable"
                    } else if !opts.discover {
                        "Discovery off"
                    } else if opts.online && !opts.search {
                        "No link supplied"
                    } else {
                        "No match"
                    };
                    reply(Reply::Status(id.clone(), reason));
                    misses.insert(id);
                    continue;
                };
                let remote = !matches!(source, sources::Source::File(_));
                let search = matches!(source, sources::Source::Search(_));
                let mut cached_path = cache::destination(&dir, &id, &source).filter(|p| p.is_file());
                if search {
                    match history.lookup(&id) {
                        Lookup::Ready(path) => cached_path = Some(path),
                        Lookup::Missing if cached_path.is_none() => {
                            if pending.is_some() {
                                waiting = generation.map(|n| (n, (id, title)));
                            } else {
                                reply(Reply::Status(id, "No preview"));
                            }
                            continue;
                        }
                        Lookup::New if cached_path.is_some() => { let _ = history.claim(&id, &source); }
                        _ => {}
                    }
                }
                let cached = cached_path.is_some();
                // A library visit must never start an online lookup or claim
                // a history entry for an uncached game.
                if generation.is_some() && generation == local_focus && remote && !cached {
                    continue;
                }
                // Existing focus-only users must explicitly opt into library-wide searches.
                if generation.is_none()
                    && !opts.search_new_games()
                    && (remote || position >= super::GAME_LIMIT)
                {
                    let label = if cached {
                        "Cached"
                    } else if !remote {
                        "Local"
                    } else if matches!(source, sources::Source::Search(_)) {
                        "Search on focus"
                    } else {
                        "Direct link"
                    };
                    reply(Reply::Status(id, label));
                    continue;
                }
                if generation.is_none() && cached {
                    reply(Reply::Status(id, if remote { "Cached" } else { "Local" }));
                    continue;
                }
                if remote && !cached && !opts.search_new_games() {
                    if let Some(n) = generation.filter(|_| Instant::now() < search_after) {
                        focus = Some((n, (id, title)));
                        next = search_after;
                        continue;
                    }
                }
                if !cached && (opts.search_new_games() || search) {
                    // Leave room for one variable-rate preview. Background work must not
                    // evict the first half of a large library to make room for the rest.
                    if generation.is_none() && usage + 2 * 1024 * 1024 > opts.bytes() {
                        reply(Reply::Status(id, "Cache full"));
                        continue;
                    }
                    if pending.is_some() {
                        waiting = generation.map(|n| (n, (id, title)));
                        continue;
                    }
                    if search && history.claim(&id, &source).is_err() {
                        reply(Reply::Status(id, "Lookup skipped"));
                        continue;
                    }
                    let cancel = Arc::new(AtomicBool::new(false));
                    let stop = cancel.clone();
                    let done = completion.clone();
                    let destination = dir.clone();
                    let game = id.clone();
                    let task = std::thread::Builder::new()
                        .name("theme-preview".into())
                        .spawn(move || {
                            let valid = || !stop.load(Ordering::Relaxed) && done.strong_count() > 0;
                            let result = cache::prepare(&destination, &game, &source, &valid);
                            if let Some(sender) = done.upgrade() {
                                let _ = sender.send(Job::Prepared(game, result));
                            }
                        });
                    if task.is_err() {
                        reply(Reply::Status(id, "Worker unavailable"));
                        continue;
                    }
                    next = Instant::now() + Duration::from_millis(600);
                    pending = Some(cancel);
                    reply(Reply::Status(id.clone(), "Preparing…"));
                    waiting = generation.map(|n| (n, (id, title)));
                    continue;
                }
                if remote && !cached {
                    reply(Reply::Status(id.clone(), "Looking up…"));
                }
                if generation.is_none() {
                    next = Instant::now() + Duration::from_millis(600);
                }
                let valid = || generation.is_none_or(|n| n == serial.load(Ordering::Relaxed));
                let prepared = cached_path.map_or_else(|| cache::prepare(&dir, &id, &source, &valid), Ok);
                let path = match prepared {
                    Ok(path) => path,
                    Err(search::CANCELLED) => {
                        reply(Reply::Status(id, "On focus"));
                        continue;
                    }
                    Err(reason) => {
                        reply(Reply::Status(id.clone(), reason));
                        if matches!(reason, "No matching theme" | "Install yt-dlp") || !remote {
                            misses.insert(id);
                        }
                        continue;
                    }
                };
                reply(Reply::Status(id.clone(), if remote { "Cached" } else { "Local" }));
                if let Some(n) = generation.filter(|n| *n == serial.load(Ordering::Relaxed)) {
                    let held = last_clip
                        .as_ref()
                        .filter(|(p, _)| p == &path)
                        .and_then(|(_, c)| c.upgrade());
                    if let Some(clip) = held.or_else(|| cache::decode(&path).map(Arc::new)) {
                        last_clip = Some((path, Arc::downgrade(&clip)));
                        audio.theme(Command::Ready(n, clip));
                    } else {
                        let _ = fs::remove_file(path);
                        reply(Reply::Status(id.clone(), "Unavailable"));
                        misses.insert(id);
                        reply(Reply::Error("Could not decode theme. Home music will continue."));
                    }
                }
                usage = cache::trim(&dir, opts.bytes());
                reply(Reply::Usage(usage));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::input::keyboard::Keysym;

    #[test]
    fn library_and_game_details_only_use_local_music_even_under_the_guide() {
        let mut home = Home::new_before_catalog();
        home.install_catalog(vec![crate::home::Entry {
            id: "42".into(), label: "Demo".into(), hero: None, image: None, logo: None, description: None,
        }], vec![]);
        home.set_selected(1);
        let focus = |home: &Home| {
            let (entry, local) = home.theme_focus();
            (entry.map(|e| e.id.clone()), local)
        };
        assert_eq!(focus(&home), (Some("42".into()), false));
        home.game_catalog_requests = Some(mpsc::channel().0);
        home.open_library();
        assert_eq!(focus(&home), (Some("42".into()), true));
        home.toggle_control();
        assert_eq!(focus(&home), (Some("42".into()), true));
        home.toggle_control();
        home.open_game_hub();
        assert_eq!(home.overlay, Overlay::Hubs);
        assert_eq!(focus(&home), (Some("42".into()), true));
        home.open_page(Page::Apps);
        assert!(focus(&home).0.is_none());
    }

    #[test]
    fn menu_works_from_carousel_and_sound_and_clear_requires_confirmation() {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.swap_confirm = false;
        home.install_catalog(
            vec![crate::home::Entry {
                id: "42".into(),
                label: "Demo".into(),
                hero: None,
                image: None,
                logo: None,
                description: None,
            }],
            vec![],
        );
        home.set_selected(1);
        home.press_gamepad(Keysym::Menu);
        for _ in 0..4 {
            home.press_gamepad(Keysym::Down);
        }
        home.press_gamepad(Keysym::Return);
        assert!(home.theme_menu_open());
        home.press_gamepad(Keysym::Down);
        home.press_gamepad(Keysym::Return);
        assert_eq!(home.themes.options.choices["42"], PathBuf::new());
        assert_eq!(home.overlay, Overlay::None);
        home.open_page(Page::Settings);
        home.select_category(6);
        home.setting = 2;
        home.settings_options = true;
        home.press_gamepad(Keysym::Return);
        assert!(home.theme_menu_open());
        home.themes.options.online = false;
        home.themes.options.search = false;
        home.press_gamepad(Keysym::Down);
        home.press_gamepad(Keysym::Down);
        for (online, search, prefetch) in [
            (true, false, false),
            (true, true, false),
            (true, true, true),
            (false, false, false),
        ] {
            home.press_gamepad(Keysym::Right);
            assert_eq!(home.themes.options.online, online);
            assert_eq!(home.themes.options.search, search);
            assert_eq!(home.themes.options.prefetch, prefetch);
        }
        let (tx, rx) = mpsc::channel();
        home.themes.jobs = Some(Arc::new(tx));
        for _ in 2..8 {
            home.press_gamepad(Keysym::Down);
        }
        home.press_gamepad(Keysym::Return);
        home.press_gamepad(Keysym::Return);
        assert!(rx.try_recv().is_err());
        home.press_gamepad(Keysym::Return);
        home.press_gamepad(Keysym::Down);
        home.press_gamepad(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Job::Clear)));
        home.press_gamepad(Keysym::Escape);
        assert_eq!(home.page, Page::Settings);
        assert_eq!(home.setting, 2);
        assert!(!home.theme_menu_open());
    }

    #[test]
    fn normalize_decode_reuse_and_clear_only_derived_music() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../target/theme-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sfx/PS5_Home_Menu.mp3");
        let source = sources::Source::File(original);
        let file = cache::preview(&dir, "42", &source).expect("ffmpeg generated an Ogg preview");
        let stamp = file.metadata().unwrap().modified().unwrap();
        let clip = cache::decode(&file).unwrap();
        assert!((59 * mixer::RATE * 2..=60 * mixer::RATE * 2).contains(&clip.samples.len()));
        assert!(clip.samples.iter().any(|&s| s.abs() > 0.05));
        assert_eq!(
            cache::preview(&dir, "42", &source)
                .unwrap()
                .metadata()
                .unwrap()
                .modified()
                .unwrap(),
            stamp
        );
        assert!(cache::preview(&dir, "../bad", &source).is_none());
        let imported = dir.join("42.ogg");
        fs::write(&imported, b"invalid").unwrap();
        assert!(cache::preview(&dir, "43", &sources::Source::File(imported.clone())).is_none());
        assert_eq!(cache::trim(&dir, 0), 0);
        assert!(!file.exists());
        assert_eq!(fs::read(&imported).unwrap(), b"invalid");
        fs::remove_dir_all(dir).unwrap();
    }

    // Run only in a private test process with SDL's file sink and isolated XDG roots.
    #[test]
    #[ignore = "requires the disk driver and a private music fixture"]
    fn carousel_music_disk_output() {
        assert_eq!(std::env::var("SDL_AUDIO_DRIVER").as_deref(), Ok("disk"));
        let output = PathBuf::from(std::env::var_os("SDL_AUDIO_DISK_OUTPUT_FILE").unwrap());
        assert_eq!(
            cache::directory(),
            output.parent().unwrap().join("cache/ps5-wc/game-themes")
        );
        let mut home = Home::new_before_catalog();
        assert!(
            sources::data().join("steam/42.wav").is_file()
                || (home.themes.options.search && home.themes.options.online)
        );
        home.install_catalog(
            vec![crate::home::Entry {
                id: "42".into(),
                label: "Demo".into(),
                hero: None,
                image: None,
                logo: None,
                description: None,
            }],
            vec![],
        );
        home.intro.done = true;
        home.mix = [100, 0];
        let audio = Audio::start(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), false);
        home.audio = Some(audio.clone());
        let (tx, rx) = mpsc::channel();
        home.themes.jobs = Some(Arc::new(tx));
        let completion = Arc::downgrade(home.themes.jobs.as_ref().unwrap());
        let opts = home.themes.options.clone();
        let serial = home.themes.serial.clone();
        let worker = std::thread::spawn(move || {
            let settings = PathBuf::from(std::env::var_os("CONSOLE_DE_WAYLAND_ROOT").unwrap())
                .join("state/game-themes.json");
            worker(rx, completion, audio, opts, serial, settings, |reply| {
                if let Reply::Error(err) = reply {
                    panic!("{err}");
                }
            })
        });
        // The second game is never highlighted. Only login mode may fetch it.
        let mut games = vec![("42".into(), "Demo".into()), ("43".into(), "Another Game".into())];
        if home.themes.options.prefetch { games.push(("44".into(), "No Match".into())); }
        let scan = |games| home.themes.send(Job::Scan { games, retry: false });
        scan(games.clone());
        if std::env::var_os("PS5_WC_ADD_TEST_GAME").is_some() {
            games.reverse();
            scan(games.clone());
            games.push(("45".into(), "Fresh Game".into()));
            scan(games);
        }
        home.set_audio_active(true);
        std::thread::sleep(Duration::from_secs(1));
        home.press_gamepad(Keysym::Right);
        assert_eq!(home.themes.selected.as_deref(), Some("42"));
        std::thread::sleep(Duration::from_secs(4));
        home.press_gamepad(Keysym::Right);
        assert!(home.library_tile_selected());
        std::thread::sleep(Duration::from_secs(3));
        drop(home);
        worker.join().unwrap();
        std::thread::sleep(Duration::from_millis(150));
        assert!(output.metadata().unwrap().len() > 500_000);
    }
}
