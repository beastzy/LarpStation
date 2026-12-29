//! Controller-operated game, media, display, and welcome pages.
mod activities;
mod goals;
mod gallery;
mod welcome;
use super::{
    bounded, image, Cue,
    native::{label, Align},
    steam_achievements::{AchievementCache, Details, FileStamp, GameProgress},
    visual::{paint_hub_panel, Layout, Rect},
    Entry, Home, HomeAction, Overlay, Page,
};
use crate::{capture::Media, display_settings::Display, state::Backend, AnvilState};
use cairo::Context;
use smithay::{
    input::keyboard::Keysym,
    output::Mode,
    reexports::calloop::channel::{channel, Event},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::mpsc::{self, Sender},
};

#[derive(Clone, Debug)]
enum View {
    Game(Entry),
    Achievements(Entry),
    Collections(Option<Entry>),
    Collection(String),
    PickCollection,
    Name(Entry),
    Gallery(Option<String>),
    Image(Media),
    Wallpaper(Media),
    Customize,
    Displays,
    Modes(Display),
    Confirm(String),
}

#[derive(Debug)]
enum Request {
    Game(String),
    Playing(Vec<u32>),
    Welcome,
}

// Share the worker's immutable history across polls, even for large libraries.
type SteamHistory = std::sync::Arc<[(String, u64)]>;

// Indices are persisted in hubs.conf. Keep the original three choices in order.
const BACKGROUNDS: [&str; 5] = ["Midnight", "Blue", "Ember", "Black Wave", "Gallery"];
const BLACK_WAVE: u8 = 3;
const GALLERY_THEME: u8 = 4;

#[derive(Debug, Default)]
pub(super) struct Hubs {
    stack: Vec<(View, usize)>,
    from_search: bool,
    gallery_filter: usize,
    album: gallery::Album,
    row: usize,
    entered: Option<std::time::Instant>,
    pub(super) collections: BTreeMap<String, BTreeSet<String>>,
    presets: BTreeMap<String, u8>,
    keep_running: BTreeSet<String>,
    pub(super) welcome_focus: Option<usize>,
    welcome: welcome::Welcome,
    welcome_scroll: Option<(std::time::Instant, f64)>,
    library_origin: usize,
    widgets: u8,
    theme: u8,
    wallpaper: PathBuf,
    activities: activities::Activities,
    game_data: BTreeMap<String, activities::GameData>,
    account: Option<u32>,
    achievements: BTreeMap<u32, GameProgress>,
    details: Details,
    welcome_achievement: Option<String>,
    pins: BTreeMap<(u32, u32), String>,
    downloads: Option<SteamDownloads>,
    pub(super) recent: SteamHistory,
    requests: Option<Sender<Request>>,
    welcome_pending: bool,
    displays: Vec<Display>,
    pub(super) media: Vec<Media>,
}

impl Hubs {
    pub(super) fn load(root: &std::path::Path) -> Self {
        let custom_wallpaper = root.join("state/welcome-theme/wallpaper.png");
        let wallpaper = if custom_wallpaper.is_file() {
            custom_wallpaper
        } else {
            root.join("assets/ui/welcome-hub-wallpaper.png")
        };
        let mut hubs = Self {
            widgets: 31,
            wallpaper,
            ..Default::default()
        };
        for line in fs::read_to_string(root.join("state/hubs.conf"))
            .unwrap_or_default()
            .lines()
        {
            let parts: Vec<_> = line.split('\t').collect();
            match parts.as_slice() {
                [key @ ("welcome" | "welcome-v2"), _, widgets, theme] => {
                    hubs.widgets = widgets.parse::<u8>().unwrap_or(31) & 31;
                    if *key == "welcome" {
                        hubs.widgets |= 16;
                    }
                    let last = if *key == "welcome" { 2 } else { BACKGROUNDS.len() as u8 - 1 };
                    hubs.theme = theme.parse::<u8>().unwrap_or(0).min(last);
                }
                ["before-quiet", mask] if hubs.widgets == welcome::QUIET_WIDGETS => {
                    hubs.welcome.before_quiet = mask.parse::<u8>().ok().filter(|&n| n <= 31);
                }
                ["album", json] => hubs.album = gallery::Album::load(root, json),
                ["welcome-grid", order, split] => {
                    hubs.welcome.grid = welcome::Grid::parse(order, split).unwrap_or_default();
                }
                ["showcase-idle", value] => {
                    hubs.welcome.idle = value.parse().ok().filter(|&i| i < welcome::IDLE.len()).unwrap_or(0);
                }
                ["collection", name, ids @ ..] if !name.is_empty() => {
                    hubs.collections.insert(
                        (*name).into(),
                        ids.iter()
                            .filter(|id| numeric(id))
                            .map(|id| (*id).into())
                            .collect(),
                    );
                }
                ["goal", account, app, key] if !key.is_empty() && key.len() <= 256 => {
                    if let (Ok(account), Ok(app)) = (account.parse(), app.parse()) {
                        hubs.pins.insert((account, app), (*key).into());
                    }
                }
                ["keep-running", id] if numeric(id) => {
                    hubs.keep_running.insert((*id).into());
                }
                ["preset", id, value] if numeric(id) => {
                    hubs.presets
                        .insert((*id).into(), value.parse::<u8>().unwrap_or(0).min(2));
                }
                _ => (),
            }
        }
        if hubs.theme == GALLERY_THEME && hubs.album.background.is_none() {
            hubs.theme = BLACK_WAVE;
        }
        hubs
    }
    pub(super) fn is_gallery_wallpaper(&self, path: &std::path::Path) -> bool {
        self.theme == GALLERY_THEME && self.album.background.as_deref() == Some(path)
    }

    pub(super) fn theme_game(&self) -> Option<&Entry> {
        match self.view()? {
            View::Game(game) | View::Achievements(game) => Some(game),
            _ => None,
        }
    }

    fn view(&self) -> Option<&View> {
        self.stack.last().map(|(view, _)| view)
    }
    fn media<'a>(&'a self, group: Option<&'a str>) -> impl Iterator<Item = &'a Media> + 'a {
        self.media
            .iter()
            .filter(move |item| group.is_none_or(|group| item.group == group))
    }
    fn filtered_media<'a>(&'a self, group: Option<&'a str>) -> impl Iterator<Item = &'a Media> + 'a {
        self.media(group).filter(|item| match self.gallery_filter {
            1 => !item.video,
            2 => item.video,
            3 => self.album.favorites.contains(&item.path),
            _ => true,
        })
    }
    fn save(&self, root: &std::path::Path) -> std::io::Result<()> {
        use std::fmt::Write;
        let mut text = format!("welcome-v2\t1\t{}\t{}\n", self.widgets, self.theme);
        text.push_str(&self.welcome.grid.encode());
        if let Some(mask) = self.welcome.before_quiet {
            let _ = writeln!(text, "before-quiet\t{mask}");
        }
        let _ = writeln!(text, "album\t{}", self.album.encode(root));
        let _ = writeln!(text, "showcase-idle\t{}", self.welcome.idle);
        for (name, ids) in &self.collections {
            let _ = write!(text, "collection\t{name}");
            for id in ids {
                let _ = write!(text, "\t{id}");
            }
            text.push('\n');
        }
        for ((account, app), key) in &self.pins {
            let _ = writeln!(text, "goal\t{account}\t{app}\t{key}");
        }
        for id in &self.keep_running {
            let _ = writeln!(text, "keep-running\t{id}");
        }
        for (id, preset) in &self.presets {
            let _ = writeln!(text, "preset\t{id}\t{preset}");
        }
        crate::display_settings::store(root, "hubs.conf", &text)
    }
    pub(crate) fn preset(&self, id: &str) -> u8 {
        self.presets.get(id).copied().unwrap_or(0)
    }
}

const WIDGETS: [&str; 5] = [
    "Controller Battery",
    "Steam Achievements",
    "Steam Downloads",
    "Recent Captures",
    "Recently Played",
];
const WHITE: (f64, f64, f64) = (0.95, 0.96, 1.0);
const GREY: (f64, f64, f64) = (0.65, 0.71, 0.80);
fn numeric(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}
fn mode_name(mode: Mode) -> String {
    format!(
        "{} × {} · {:.2} Hz",
        mode.size.w,
        mode.size.h,
        f64::from(mode.refresh) / 1000.0
    )
}

pub(super) fn install<B: Backend + 'static>(state: &mut AnvilState<B>) {
    activities::install(state);
    enum Update {
        Game(String, activities::GameData),
        Welcome(WelcomeSnapshot),
    }
    let (send, receive) = channel();
    if state
        .handle
        .insert_source(receive, |event, _, state| {
            match event {
                Event::Msg(Update::Game(id, info)) => {
                    if state.home.hubs.game_data.get(&id) == Some(&info) { return; }
                    state.home.hubs.game_data.insert(id, info);
                    state.home.invalidate_activities();
                }
                Event::Msg(Update::Welcome(snapshot)) => {
                    state.home.hubs.welcome_pending = false;
                    let was_loading = matches!(state.home.hubs.view(), Some(View::Achievements(entry))
                        if state.home.hubs.goals(&entry.id).is_empty());
                    if !state.home.apply_welcome_snapshot(snapshot) && !was_loading {
                        return;
                    }
                }
                Event::Closed => return,
            }
            state.home.changed();
        })
        .is_err()
    {
        return;
    }
    let (requests, jobs) = mpsc::channel();
    state.home.hubs.requests = Some(requests);
    state.home.refresh_welcome();
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let interval = std::time::Duration::from_secs(5);
    let _ = state
        .handle
        .insert_source(Timer::from_duration(interval), move |_, _, state| {
            state.home.welcome_idle(std::time::Instant::now());
            if state.home.control_open() || state.home.visible
                && ((state.home.page == Page::Games && state.home.overlay == Overlay::None)
                    || matches!(state.home.hubs.view(), Some(View::Game(_) | View::Achievements(_))))
            {
                state.home.refresh_welcome();
            } else if !state.home.running_games.is_empty() && !state.home.hubs.welcome_pending {
                if let Some(requests) = &state.home.hubs.requests {
                    let games = state.home.running_games.iter().filter_map(|id| id.parse().ok()).collect();
                    let _ = requests.send(Request::Playing(games));
                }
            }
            TimeoutAction::ToDuration(interval)
        });
    std::thread::spawn(move || {
        let steam = super::steam_directory();
        let mut cache = WelcomeCache::default();
        for request in jobs {
            let update = match request {
                Request::Game(id) => {
                    let info = steam.as_deref().and_then(|path| activities::game_data(path, &id)).unwrap_or_default();
                    Update::Game(id, info)
                }
                Request::Playing(games) => {
                    let Some(dir) = steam.as_deref() else { continue };
                    if !games.iter().any(|&app| cache.achievements.player_changed(dir, app)) {
                        continue;
                    }
                    Update::Welcome(welcome_snapshot(Some(dir), &mut cache))
                }
                Request::Welcome => Update::Welcome(welcome_snapshot(steam.as_deref(), &mut cache)),
            };
            if send.send(update).is_err() {
                break;
            }
        }
    });
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SteamDownloads {
    count: usize,
    bytes: u64,
    received: u64,
}

impl SteamDownloads {
    fn transfer_progress(&self) -> (String, Option<f64>) {
        if self.bytes == 0 {
            return ("Waiting to download".into(), None);
        }
        let (suffix, divisor) = match self.bytes {
            0..=1023 => ("B", 1.),
            1024..=1_048_575 => ("KiB", 1024.),
            1_048_576..=1_073_741_823 => ("MiB", 1_048_576.),
            _ => ("GiB", 1_073_741_824.),
        };
        let amount = |bytes: u64| {
            let value = bytes as f64 / divisor;
            if value.fract() == 0. {
                format!("{value:.0}")
            } else if value < 0.1 {
                "<0.1".into()
            } else {
                format!("{value:.1}")
            }
        };
        let note = format!("{} of {} {suffix}", amount(self.received), amount(self.bytes));
        (note, Some(self.received as f64 / self.bytes as f64))
    }
}

struct WelcomeSnapshot {
    account: Option<u32>,
    achievements: BTreeMap<u32, GameProgress>,
    details: Details,
    downloads: Option<SteamDownloads>,
    recent: SteamHistory,
}

impl WelcomeSnapshot {
    // A fresh account, a new game or missing cache data only establishes a baseline.
    fn unlock(&self, previous: &Hubs) -> Option<(u32, Cue)> {
        if self.account.is_none() || self.account != previous.account { return None; }
        let mut result = None;
        for (&id, game) in &self.achievements {
            let Some(old) = previous.achievements.get(&id) else { continue };
            let (Some(before), Some(now)) = (old.unlocked, game.unlocked) else { continue };
            if now <= before { continue; }
            // A changed total can reflect DLC or a partial cache refresh.
            if game.total == Some(now) && old.total == game.total {
                return Some((id, Cue::Platinum));
            }
            result.get_or_insert((id, Cue::Achievement));
        }
        result
    }
}

// Worker-local only. Retain parsed values, never whole account or manifest files.
#[derive(Default)]
struct WelcomeCache {
    achievements: AchievementCache,
    manifests: BTreeMap<PathBuf, (FileStamp, (u64, u64))>,
    recent: Option<(u32, FileStamp, SteamHistory)>,
}

impl WelcomeCache {
    fn recent(&mut self, steam: &std::path::Path, account: u32) -> Option<SteamHistory> {
        let path = steam.join(format!("userdata/{account}/config/localconfig.vdf"));
        let stamp = FileStamp::from(fs::metadata(&path).ok()?);
        if let Some((user, old, recent)) = &self.recent {
            if *user == account && *old == stamp {
                return Some(recent.clone());
            }
        }
        let recent: SteamHistory = recent_games(&fs::read_to_string(path).ok()?).into();
        self.recent = Some((account, stamp, recent.clone()));
        Some(recent)
    }
}

fn welcome_snapshot(steam: Option<&std::path::Path>, cache: &mut WelcomeCache) -> WelcomeSnapshot {
    let account = steam.and_then(steam_account);
    WelcomeSnapshot {
        account,
        achievements: steam
            .zip(account)
            .map(|(steam, account)| cache.achievements.read(steam, account))
            .unwrap_or_default(),
        details: account.map(|_| cache.achievements.details.clone()).unwrap_or_default(),
        downloads: steam.map(|path| downloads(path, cache)),
        recent: steam.zip(account).and_then(|(path, account)| cache.recent(path, account)).unwrap_or_default(),
    }
}

fn downloads(steam: &std::path::Path, cache: &mut WelcomeCache) -> SteamDownloads {
    let mut previous = std::mem::take(&mut cache.manifests);
    let mut libraries = BTreeSet::from([steam.to_owned()]);
    if let Ok(vdf) = fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")) {
        libraries.extend(
            vdf.lines()
                .filter_map(|line| super::field(line, "path"))
                .map(PathBuf::from),
        );
    }
    let mut pending = BTreeMap::new();
    for library in libraries {
        let apps = library.join("steamapps");
        for entry in fs::read_dir(apps.join("downloading"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let name = entry.file_name();
                if let Some(id) = name.to_str().filter(|id| numeric(id)) {
                    pending.entry(id.to_owned()).or_insert((0, 0));
                }
            }
        }
        for entry in fs::read_dir(&apps).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|name| name.strip_prefix("appmanifest_"))
                .and_then(|name| name.strip_suffix(".acf"))
                .filter(|id| numeric(id))
            else {
                continue;
            };
            let path = entry.path();
            let Ok(meta) = fs::metadata(&path) else { continue };
            let stamp = FileStamp::from(meta);
            let (total, received) = if let Some((_, counts)) =
                previous.remove(&path).filter(|(old, _)| *old == stamp)
            {
                counts
            } else {
                let Ok(manifest) = fs::read_to_string(&path) else {
                    continue;
                };
                let bytes = |key| {
                    manifest
                        .lines()
                        .find_map(|line| super::field(line, key))
                        .and_then(|value| value.parse::<u64>().ok())
                        .unwrap_or(0)
                };
                (bytes("BytesToDownload"), bytes("BytesDownloaded"))
            };
            cache.manifests.insert(path, (stamp, (total, received)));
            if total > received {
                pending.insert(id.to_owned(), (total, received));
            }
        }
    }
    SteamDownloads {
        count: pending.len(),
        bytes: pending
            .values()
            .fold(0u64, |total, item| total.saturating_add(item.0)),
        received: pending
            .values()
            .fold(0u64, |total, item| total.saturating_add(item.1)),
    }
}

fn children(mut text: &str) -> impl Iterator<Item = (&str, &str)> {
    std::iter::from_fn(move || loop {
        let end = text.find('\n')?;
        let line = text[..end].trim();
        text = &text[end + 1..];
        let Some(key) = line
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .filter(|key| !key.contains('"'))
        else {
            continue;
        };
        let Some(body) = text.trim_start().strip_prefix('{') else {
            continue;
        };
        let mut depth = 1;
        let mut quoted = false;
        let mut escaped = false;
        for (position, ch) in body.char_indices() {
            if quoted && escaped {
                escaped = false;
            } else if quoted && ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = !quoted;
            } else if !quoted && ch == '{' {
                depth += 1;
            } else if !quoted && ch == '}' {
                depth -= 1;
                if depth == 0 {
                    text = &body[position + 1..];
                    return Some((key, &body[..position]));
                }
            }
        }
        return None;
    })
}
fn section<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    children(text).find_map(|(key, body)| {
        if key.eq_ignore_ascii_case(name) {
            Some(body)
        } else {
            section(body, name)
        }
    })
}
pub(super) fn steam_account(steam: &std::path::Path) -> Option<u32> {
    let users = fs::read_to_string(steam.join("config/loginusers.vdf")).ok()?;
    children(section(&users, "users")?)
        .filter_map(|(id, body)| {
            let account =
                u32::try_from(id.parse::<u64>().ok()?.checked_sub(76561197960265728)?).ok()?;
            let path = steam.join(format!("userdata/{account}/config/localconfig.vdf"));
            if !path.is_file() {
                return None;
            }
            let get = |key| body.lines().find_map(|line| super::field(line, key));
            let most_recent = get("MostRecent").as_deref() == Some("1");
            let timestamp = get("timestamp")
                .or_else(|| get("Timestamp"))
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);
            Some(((most_recent, timestamp), account))
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, account)| account)
}

fn account_config(steam: &std::path::Path, account: u32) -> Option<String> {
    fs::read_to_string(steam.join(format!("userdata/{account}/config/localconfig.vdf"))).ok()
}

fn recent_games(config: &str) -> Vec<(String, u64)> {
    let Some(apps) = section(config, "apps") else { return Vec::new() };
    let mut games: Vec<_> = children(apps)
        .filter_map(|(id, body)| {
            if !numeric(id) {
                return None;
            }
            let number = |key| {
                body.lines()
                    .find_map(|line| super::field(line, key))
                    .and_then(|value| value.parse::<u64>().ok())
            };
            Some((id, number("LastPlayed")?, number("Playtime").unwrap_or(0)))
        })
        .filter(|(_, last, _)| *last > 0)
        .collect();
    games.sort_unstable_by_key(|(_, last, _)| std::cmp::Reverse(*last));
    // The Library also sorts by playtime, including older titles.
    games.into_iter().map(|(id, _, minutes)| (id.to_owned(), minutes)).collect()
}

impl Home {
    pub(super) fn hub_progress(&self, now: std::time::Instant) -> f64 {
        if self.reduced_motion {
            return 1.0;
        }
        let t = self.hubs.entered.map_or(1.0, |start| {
            (now.saturating_duration_since(start).as_secs_f64() / 0.22).clamp(0.0, 1.0)
        });
        1.0 - (1.0 - t).powi(3)
    }
    pub(crate) fn game_home_mode(&self, id: &str) -> crate::game_session::Mode {
        if self.hubs.keep_running.contains(id) {
            crate::game_session::Mode::Muted
        } else {
            crate::game_session::Mode::Parked
        }
    }

    pub(crate) fn game_preset(&self, id: &str) -> u8 {
        self.hubs.preset(id)
    }
    pub(super) fn open_game_hub(&mut self) {
        let Some(entry) = self.favorite_entry().cloned() else {
            return;
        };
        self.game_hub(entry);
    }
    fn game_hub(&mut self, entry: Entry) {
        if let Some(requests) = &self.hubs.requests {
            let _ = requests.send(Request::Game(entry.id.clone()));
        }
        self.refresh_welcome();
        self.open_hub(View::Game(entry));
    }
    pub(super) fn pick_collection(&mut self, current: usize) {
        if !self.hubs.collections.is_empty() {
            self.open_hub(View::PickCollection);
            self.hubs.row = current.min(self.hubs.collections.len() - 1);
        }
    }

    pub(super) fn open_collections(&mut self) {
        self.open_hub(View::Collections(None));
    }
    pub(super) fn open_welcome_hub(&mut self) {
        self.open_page(super::Page::Games);
        self.game = 0;
        self.reset_welcome_focus();
        self.refresh_welcome();
        self.changed();
    }

    pub(super) fn customize_welcome(&mut self) {
        self.open_hub(View::Customize);
    }

    pub(super) fn refresh_welcome(&mut self) {
        if !self.hubs.welcome_pending {
            self.hubs.welcome_pending = self.hubs.requests.as_ref()
                .is_some_and(|requests| requests.send(Request::Welcome).is_ok());
        }
    }

    fn apply_welcome_snapshot(&mut self, snapshot: WelcomeSnapshot) -> bool {
        if (
            self.hubs.account,
            &self.hubs.achievements,
            self.hubs.downloads.as_ref(),
            &self.hubs.recent,
        ) == (
            snapshot.account,
            &snapshot.achievements,
            snapshot.downloads.as_ref(),
            &snapshot.recent,
        ) && snapshot.details.len() == self.hubs.details.len()
            && snapshot.details.iter().all(|(app, items)| {
                self.hubs.details.get(app).is_some_and(|old| std::sync::Arc::ptr_eq(items, old) || items == old)
            })
        {
            return false;
        }
        if self.intro.done {
            if let Some((app, cue)) = snapshot.unlock(&self.hubs) {
                if cue == Cue::Platinum {
                    let id = app.to_string();
                    let game = self.games.iter().find(|e| e.id == id);
                    let title = game.map_or("Steam", |e| e.label.as_str());
                    self.notify(&format!("{title} · 100% of achievements earned"), cue);
                } else {
                    self.notify(&snapshot.unlock_message(&self.hubs, app), cue);
                }
            }
        }
        self.invalidate_activities();
        self.hubs.restore_goal_focus(&snapshot);
        self.hubs.details = snapshot.details;
        if self.hubs.account != snapshot.account {
            self.hubs.game_data.clear();
            if self.activity_row(std::time::Instant::now()) {
                if let (Some(requests), Some(game)) = (&self.hubs.requests, self.carousel_entry(self.game)) {
                    let _ = requests.send(Request::Game(game.id.clone()));
                }
            }
        }
        self.hubs.account = snapshot.account;
        self.hubs.achievements = snapshot.achievements;
        self.hubs.downloads = snapshot.downloads;
        let history_changed = self.hubs.recent != snapshot.recent;
        self.hubs.recent = snapshot.recent;
        if history_changed {
            self.refresh_library_history();
        }
        self.scene.invalidate_welcome_cards();
        true
    }

    pub(super) fn load_welcome_preview(&mut self) {
        let steam = super::steam_directory();
        self.apply_welcome_snapshot(welcome_snapshot(steam.as_deref(), &mut WelcomeCache::default()));
        self.update_media(crate::capture::media_library(&self.root));
    }

    pub(super) fn open_search_capture(&mut self, index: usize) -> HomeAction {
        if let Some(item) = self.hubs.media.get(index).cloned() {
            if item.video { return HomeAction::PlayCapture(item.path); }
            self.open_hub(View::Image(item));
        }
        HomeAction::None
    }
    pub(super) fn gallery_filter(&self) -> usize {
        self.hubs.gallery_filter
    }

    pub(super) fn open_gallery(&mut self) {
        self.open_hub(View::Gallery(None));
    }
    pub(crate) fn update_media(&mut self, media: Vec<Media>) {
        let search_active = self.search_page == super::SearchTab::Captures &&
            (self.overlay == Overlay::Search || (self.overlay == Overlay::Hubs && self.hubs.from_search));
        let search_path = search_active.then(|| self.capture_search_path()).flatten();
        let selected = if let Some(View::Gallery(group)) = self.hubs.view() {
            self.hubs
                .filtered_media(group.as_deref())
                .nth(self.hubs.row)
                .map(|item| item.path.clone())
        } else {
            None
        };
        let control_selected = self
            .hubs
            .media
            .get(self.control_row)
            .map(|item| item.path.clone());
        self.last_capture = media
            .iter()
            .find(|item| !item.video)
            .map(|item| item.path.clone());
        if let Some(path) = &self.hubs.album.background {
            if !media.iter().any(|item| &item.path == path) {
                self.art.remove(path);
                self.hubs.album.background = None;
                if self.hubs.theme == GALLERY_THEME {
                    self.hubs.theme = BLACK_WAVE;
                }
            }
        }
        self.hubs.media = media;
        self.invalidate_activities();
        if search_active {
            self.search_selection = search_path.and_then(|path|
                self.capture_results().iter().position(|&i| self.hubs.media[i].path == path)).unwrap_or(0);
        }
        self.scene.invalidate_welcome_cards();
        if let (Some(path), Some(View::Gallery(group))) = (selected, self.hubs.view()) {
            let row = self
                .hubs
                .filtered_media(group.as_deref())
                .position(|item| item.path == path)
                .unwrap_or(0);
            self.hubs.row = row;
        }
        if self.control_panel == Some(super::control::Panel::Gallery) {
            self.control_row = control_selected
                .and_then(|path| self.hubs.media.iter().position(|item| item.path == path))
                .unwrap_or(0);
        }
        self.changed();
    }
    pub(crate) fn display_page(&mut self, displays: Vec<Display>) {
        self.hubs.displays = displays;
        self.open_hub(View::Displays);
    }
    pub(crate) fn display_confirm(&mut self, name: String) {
        self.open_hub(View::Confirm(name));
    }
    pub(crate) fn display_reverted(&mut self) {
        if matches!(self.hubs.view(), Some(View::Confirm(_))) {
            self.hub_back();
        }
    }
    fn save_hubs(&mut self) -> bool {
        if let Err(error) = self.hubs.save(&self.root) {
            self.record_notification(&format!("Could not save settings: {error}"));
            return false;
        }
        self.changed();
        true
    }
    fn open_hub(&mut self, view: View) {
        self.notice = None;
        if matches!(view, View::Gallery(_)) { self.hubs.gallery_filter = 0; }
        if self.overlay != Overlay::Hubs {
            self.hubs.from_search = self.overlay == Overlay::Search;
            self.hubs.stack.clear();
        }
        self.hubs.stack.push((view, self.hubs.row));
        self.hubs.row = 0;
        self.hubs.entered = Some(std::time::Instant::now());
        self.overlay = Overlay::Hubs;
        self.changed();
    }
    fn hub_back(&mut self) {
        self.hubs.entered = Some(std::time::Instant::now());
        self.notice = None;
        if let Some((view, row)) = self.hubs.stack.pop() {
            self.hubs.row = row;
            // A new capture may have arrived, or the image may have left Favorites.
            if let (View::Image(item), Some(View::Gallery(group))) = (view, self.hubs.view()) {
                let group = group.as_deref();
                let restored = self.hubs.filtered_media(group)
                    .position(|m| m.path == item.path)
                    .unwrap_or_else(|| row.min(self.hubs.filtered_media(group).count().saturating_sub(1)));
                self.hubs.row = restored;
            }
        }
        if self.hubs.stack.is_empty() {
            self.overlay = if std::mem::take(&mut self.hubs.from_search) { Overlay::Search } else { Overlay::None };
        }
        self.changed();
    }
    pub(super) fn media_label(&self, item: &Media) -> String {
        let game = item
            .group
            .strip_prefix("Steam-")
            .and_then(|id| self.library.games.iter().find(|entry| entry.id == id));
        match game {
            Some(game) => format!(
                "{} · {}",
                game.label,
                item.path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .chars()
                    .take(19)
                    .collect::<String>()
            ),
            None => item.label(),
        }
    }

    fn collection_entries<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a Entry> + 'a {
        let ids = self.hubs.collections.get(name);
        self.library
            .games
            .iter()
            .filter(move |entry| ids.is_some_and(|ids| ids.contains(&entry.id)))
    }

    fn row_count(&self, view: &View) -> usize {
        match view {
            View::Achievements(entry) => self.hubs.goals(&entry.id).len(),
            View::Gallery(group) => self.hubs.filtered_media(group.as_deref()).count(),
            View::Collection(name) => self.collection_entries(name).count(),
            _ => self.rows(view).len(),
        }
    }

    fn visible_rows(&self, view: &View, first: usize) -> Vec<(String, String)> {
        match view {
            View::Collection(name) => self
                .collection_entries(name)
                .skip(first)
                .take(7)
                .map(|entry| (entry.label.clone(), "Game Hub".into()))
                .collect(),
            _ => self.rows(view).into_iter().skip(first).take(7).collect(),
        }
    }

    fn save_collection(&mut self, entry: Entry) {
        let name = self.search.trim().to_owned();
        if name.is_empty() {
            return;
        }
        let previous = self.hubs.collections.clone();
        self.hubs
            .collections
            .entry(name)
            .or_default()
            .insert(entry.id);
        if self.save_hubs() {
            self.search_keyboard = None;
            self.hub_back();
        } else {
            self.hubs.collections = previous;
        }
        self.refresh_library_collections();
    }
    fn achievement_games(&self) -> &[Entry] {
        &self.games[..self.games.len().min(super::GAME_LIMIT)]
    }

    fn next_achievement_game(&self, current: &str) -> Option<String> {
        let games = self.achievement_games();
        let next = games
            .iter()
            .position(|entry| entry.id == current)
            .map_or(0, |i| i + 1);
        games
            .get(next)
            .or_else(|| games.first())
            .map(|entry| entry.id.clone())
    }

    fn welcome_achievement_game(&self) -> Option<&Entry> {
        let games = self.achievement_games();
        games
            .iter()
            .find(|entry| Some(&entry.id) == self.hubs.welcome_achievement.as_ref())
            .or_else(|| games.first())
    }

    fn achievement_progress(&self, entry: &Entry) -> GameProgress {
        entry
            .id
            .parse()
            .ok()
            .and_then(|id| self.hubs.achievements.get(&id).copied())
            .unwrap_or_default()
    }

    pub(super) fn control_achievements(&self) -> Option<String> {
        let game = self.control_game.as_ref()?.parse::<u32>().ok()?;
        let progress = *self.hubs.achievements.get(&game)?;
        progress.total.filter(|n| *n > 0).map(|_| achievement_counts(progress))
    }

    pub(super) fn carousel_achievement_progress(&self) -> Option<GameProgress> {
        if self.page != Page::Games {
            return None;
        }
        self.carousel_entry(self.selected())
            .filter(|entry| !entry.id.is_empty())
            .map(|entry| self.achievement_progress(entry))
    }

    pub(super) fn carousel_achievement_rect(layout: Layout) -> Rect {
        let bottom = layout.home_controls_bottom();
        let height = layout.y(170.0);
        Rect(1995.0, bottom - height, 627.0, height)
    }

    pub(super) fn paint_carousel_achievements(
        &self,
        cr: &Context,
        layout: Layout,
        progress: GameProgress,
    ) -> Result<(), cairo::Error> {
        let Rect(x, y, w, h) = Self::carousel_achievement_rect(layout);
        cr.rectangle(x, y, w, h);
        cr.set_source_rgba(
            0.014,
            0.026,
            0.046,
            if self.high_contrast { 0.94 } else { 0.73 },
        );
        cr.fill()?;

        let muted = if self.high_contrast {
            WHITE
        } else {
            (0.65, 0.70, 0.76)
        };
        let icon_size = layout.y(62.0);
        cr.save()?;
        cr.translate(x + 35.0, y + (h - icon_size) / 2.0);
        cr.scale(icon_size / 32.0, icon_size / 32.0);
        cr.set_source_rgb(muted.0, muted.1, muted.2);
        cr.set_line_width(3.0);
        cr.move_to(7.0, 3.0);
        cr.line_to(1.5, 3.0);
        cr.curve_to(1.5, 12.0, 6.0, 17.0, 16.0, 17.0);
        cr.curve_to(26.0, 17.0, 30.5, 12.0, 30.5, 3.0);
        cr.line_to(25.0, 3.0);
        cr.stroke()?;
        cr.move_to(6.0, 0.0);
        cr.line_to(26.0, 0.0);
        cr.curve_to(26.0, 11.0, 23.0, 17.0, 18.0, 19.0);
        cr.curve_to(18.0, 26.0, 20.0, 28.0, 22.0, 30.0);
        cr.line_to(22.0, 32.0);
        cr.line_to(10.0, 32.0);
        cr.line_to(10.0, 30.0);
        cr.curve_to(12.0, 28.0, 14.0, 26.0, 14.0, 19.0);
        cr.curve_to(9.0, 17.0, 6.0, 11.0, 6.0, 0.0);
        cr.close_path();
        cr.fill()?;
        cr.restore()?;

        let percent = progress.percent().map_or_else(|| "—".into(), |n| format!("{n}%"));
        let earned = format!(
            "{}/{}",
            achievement_count(progress.unlocked),
            achievement_count(progress.total),
        );
        for (anchor, align, caption, value) in [
            (x + 132.0, Align::Left, "Achievements", percent),
            (x + w - 38.0, Align::Right, "Earned", earned),
        ] {
            label(
                cr,
                caption,
                (anchor, y + layout.y(63.0)),
                layout.y(35.0),
                350,
                muted,
                align,
            );
            label(
                cr,
                &value,
                (anchor, y + layout.y(128.0)),
                layout.y(49.0),
                350,
                WHITE,
                align,
            );
        }
        Ok(())
    }

    fn rows(&self, view: &View) -> Vec<(String, String)> {
        let option = |title: &str| (title.to_owned(), String::new());
        match view {
            View::Game(entry) => vec![
                option(if self.running_games.contains(&entry.id) {
                    "Continue"
                } else {
                    "Play"
                }),
                (
                    "Captures".into(),
                    self.hubs
                        .media(Some(&format!("Steam-{}", entry.id)))
                        .count()
                        .to_string(),
                ),
                ("Steam Achievements".into(), achievement_counts(self.achievement_progress(entry))),
                option("Add to Collection"),
                (
                    "Performance Preset".into(),
                    ["Display Settings", "Low Latency", "Compatibility"]
                        [self.game_preset(&entry.id) as usize]
                        .into(),
                ),
                (
                    "When I Go Home".into(),
                    if self.hubs.keep_running.contains(&entry.id) {
                        "Keep running and mute"
                    } else { "Park and mute" }.into(),
                ),
            ],
            View::PickCollection => self.hubs.collections.iter().map(|(name, ids)| {
                (name.clone(), if ids.len() == 1 { "1 game".into() } else { format!("{} games", ids.len()) })
            }).collect(),
            View::Collections(entry) => {
                let mut rows: Vec<_> = self
                    .hubs
                    .collections
                    .iter()
                    .map(|(name, ids)| {
                        (
                            name.clone(),
                            entry.as_ref().map_or_else(
                                || format!("{} games", ids.len()),
                                |entry| {
                                    if ids.contains(&entry.id) {
                                        "Added".into()
                                    } else {
                                        "Add".into()
                                    }
                                },
                            ),
                        )
                    })
                    .collect();
                if entry.is_some() {
                    rows.push(option("New Collection"));
                }
                rows
            }
            View::Collection(_) | View::Gallery(_) => Vec::new(),
            View::Customize => WIDGETS
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    (
                        (*name).into(),
                        if self.hubs.widgets & (1 << i) != 0 {
                            "Shown"
                        } else {
                            "Hidden"
                        }
                        .into(),
                    )
                })
                .chain(std::iter::once((
                    "Background".into(),
                    BACKGROUNDS[self.hubs.theme as usize].into(),
                )))
                .chain(std::iter::once((
                    "Showcase after inactivity".into(),
                    ["Off", "1 minute", "5 minutes", "10 minutes"][self.hubs.welcome.idle].into(),
                )))
                .chain(std::iter::once((
                    "Showcase slideshow".into(),
                    if self.hubs.album.slideshow { "Favorites" } else { "Off" }.into(),
                )))
                .collect(),
            View::Displays => self
                .hubs
                .displays
                .iter()
                .map(|d| (d.name.clone(), mode_name(d.current)))
                .collect(),
            View::Modes(display) => {
                let mut rows: Vec<_> = display
                    .modes
                    .iter()
                    .map(|m| {
                        (
                            mode_name(*m),
                            if *m == display.current { "Current" } else { "" }.into(),
                        )
                    })
                    .collect();
                if let Some(vrr) = display.vrr {
                    rows.insert(
                        0,
                        (
                            "Variable Refresh Rate".into(),
                            if vrr { "On" } else { "Off" }.into(),
                        ),
                    );
                }
                rows
            }
            View::Confirm(_) => vec![option("Keep Changes"), option("Restore Previous Mode")],
            View::Achievements(_) | View::Name(_) | View::Image(_) | View::Wallpaper(_) => Vec::new(),
        }
    }
    pub(super) fn press_hubs(&mut self, sym: Keysym) -> HomeAction {
        let Some(view) = self.hubs.view().cloned() else {
            return HomeAction::None;
        };
        if let View::Name(entry) = view {
            if sym == Keysym::Escape {
                self.search_keyboard = None;
                self.hub_back();
            } else if self.search_keyboard.is_some() && self.press_search_keyboard(sym).is_some() {
                if self.search_keyboard.is_none() && matches!(sym, Keysym::Return | Keysym::KP_Enter | Keysym::F24 | Keysym::Menu) {
                    self.save_collection(entry);
                }
            } else if matches!(sym, Keysym::Return | Keysym::KP_Enter) {
                self.save_collection(entry);
            } else {
                if sym == Keysym::BackSpace {
                    self.search.pop();
                } else if let Some(ch) = sym
                    .key_char()
                    .filter(|ch| !ch.is_control() && self.search.chars().count() < 32)
                {
                    self.search.push(ch);
                }
                self.changed();
            }
            return HomeAction::None;
        }
        if let View::Image(item) | View::Wallpaper(item) = &view {
            self.press_image(item, matches!(view, View::Wallpaper(_)), sym);
            return HomeAction::None;
        }
        let count = self.row_count(&view);
        if let View::Gallery(group) = &view {
            if sym == Keysym::F8 {
                let item = self.hubs.filtered_media(group.as_deref()).nth(self.hubs.row).cloned();
                if let Some(item) = item {
                    self.toggle_capture_favorite(&item);
                    self.hubs.row = self.hubs.row.min(self.row_count(&view).saturating_sub(1));
                }
                return HomeAction::None;
            }
            if matches!(sym, Keysym::Tab | Keysym::ISO_Left_Tab) {
                self.hubs.gallery_filter = super::wrap(self.hubs.gallery_filter,
                    if sym == Keysym::Tab { 1 } else { -1 }, MEDIA_FILTERS.len());
                self.hubs.row = 0;
                self.changed();
                return HomeAction::None;
            }
            let delta = match sym {
                Keysym::Up => Some(-3),
                Keysym::Down => Some(3),
                Keysym::Left => Some(-1),
                Keysym::Right => Some(1),
                _ => None,
            };
            if let Some(delta) = delta {
                if (delta != -3 || self.hubs.row >= 3) && (delta != 3 || (self.hubs.row / 3 + 1) * 3 < count) {
                    self.hubs.row = bounded(self.hubs.row, delta, count);
                    self.changed();
                }
                return HomeAction::None;
            }
        }
        match sym {
            Keysym::Escape | Keysym::Left if matches!(view, View::Confirm(_)) => {
                return HomeAction::FinishDisplay(false)
            }
            Keysym::Escape | Keysym::Left => self.hub_back(),
            Keysym::Up | Keysym::Down => {
                self.hubs.row =
                    bounded(self.hubs.row, if sym == Keysym::Up { -1 } else { 1 }, count);
                self.changed();
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space | Keysym::Right if count != 0 => {
                return self.activate_hub(view, self.hubs.row.min(count - 1))
            }
            _ => (),
        }
        HomeAction::None
    }
    fn activate_hub(&mut self, view: View, row: usize) -> HomeAction {
        self.notice = None;
        match view {
            View::Achievements(entry) => self.toggle_pin(&entry.id, row),
            View::Game(entry) => match row {
                0 => {
                    return HomeAction::LaunchGame {
                        id: entry.id,
                        title: entry.label,
                        art: entry.hero,
                    }
                }
                1 => self.open_hub(View::Gallery(Some(format!("Steam-{}", entry.id)))),
                2 => self.open_goals(entry),
                3 => self.open_hub(View::Collections(Some(entry))),
                5 => {
                    let id = entry.id;
                    let old = self.hubs.keep_running.remove(&id);
                    if !old { self.hubs.keep_running.insert(id.clone()); }
                    if !self.save_hubs() {
                        if old { self.hubs.keep_running.insert(id); } else { self.hubs.keep_running.remove(&id); }
                        self.notice = Some("Could not save Home behavior".into());
                    }
                }
                _ => {
                    let old = self.game_preset(&entry.id);
                    self.hubs.presets.insert(entry.id.clone(), (old + 1) % 3);
                    if !self.save_hubs() {
                        self.hubs.presets.insert(entry.id, old);
                    }
                }
            },
            View::PickCollection => {
                self.hub_back();
                self.choose_library_collection(row);
            }
            View::Collections(entry) => {
                if let Some(name) = self.hubs.collections.keys().nth(row).cloned() {
                    if let Some(entry) = entry {
                        let previous = self.hubs.collections.clone();
                        if let Some(ids) = self.hubs.collections.get_mut(&name) {
                            if !ids.remove(&entry.id) {
                                ids.insert(entry.id);
                            }
                        }
                        if !self.save_hubs() {
                            self.hubs.collections = previous;
                        }
                        self.refresh_library_collections();
                    } else {
                        self.open_hub(View::Collection(name));
                    }
                } else if let Some(entry) = entry {
                    self.search.clear();
                    self.search_keyboard = Some(super::search_keyboard::SearchKeyboard::default());
                    self.open_hub(View::Name(entry));
                }
            }
            View::Collection(name) => {
                let entry = self.collection_entries(&name).nth(row).cloned();
                if let Some(entry) = entry {
                    self.game_hub(entry);
                }
            }
            View::Gallery(group) => {
                let media = self.hubs.filtered_media(group.as_deref()).nth(row).cloned();
                if let Some(media) = media {
                    if media.video {
                        return HomeAction::PlayCapture(media.path);
                    }
                    self.open_hub(View::Image(media));
                }
            }
            View::Customize => {
                if row == WIDGETS.len() + 2 {
                    self.hubs.album.slideshow ^= true;
                    if !self.save_hubs() {
                        self.hubs.album.slideshow ^= true;
                    } else {
                        self.cue(if self.hubs.album.slideshow { Cue::CheckOn } else { Cue::CheckOff });
                    }
                    return HomeAction::None;
                }
                if row == WIDGETS.len() + 1 {
                    let old = self.hubs.welcome.idle;
                    self.hubs.welcome.idle = (old + 1) % welcome::IDLE.len();
                    if !self.save_hubs() { self.hubs.welcome.idle = old; }
                    return HomeAction::None;
                }
                let before = self.hubs.welcome.before_quiet;
                let old = (self.hubs.widgets, self.hubs.theme);
                if row < WIDGETS.len() {
                    self.hubs.welcome.before_quiet = None;
                    self.hubs.widgets ^= 1 << row;
                } else {
                    let count = GALLERY_THEME + u8::from(self.hubs.album.background.is_some());
                    self.hubs.theme = (self.hubs.theme + 1) % count;
                }
                if !self.save_hubs() {
                    self.hubs.welcome.before_quiet = before;
                    (self.hubs.widgets, self.hubs.theme) = old;
                } else if (self.hubs.widgets, self.hubs.theme) != old {
                    if row < WIDGETS.len() {
                        self.cue(if self.hubs.widgets & (1 << row) != 0 { Cue::CheckOn } else { Cue::CheckOff });
                    }
                    self.restore_card();
                    self.scene.invalidate_welcome_cards();
                }
            }
            View::Displays => {
                if let Some(display) = self.hubs.displays.get(row).cloned() {
                    self.open_hub(View::Modes(display));
                }
            }
            View::Modes(display) => {
                let index = match display.vrr {
                    Some(enabled) if row == 0 => return HomeAction::SetVrr(display.name, !enabled),
                    Some(_) => row - 1,
                    None => row,
                };
                if let Some(mode) = display
                    .modes
                    .get(index)
                    .copied()
                    .filter(|m| *m != display.current)
                {
                    return HomeAction::PreviewDisplay(display.name, mode);
                }
            }
            View::Confirm(_) => return HomeAction::FinishDisplay(row == 0),
            View::Name(_) | View::Image(_) | View::Wallpaper(_) => (),
        }
        self.changed();
        HomeAction::None
    }
    pub(super) fn click_hubs(&mut self, x: f64, y: f64) -> HomeAction {
        let Some(view) = self.hubs.view().cloned() else {
            return HomeAction::None;
        };
        if let View::Name(entry) = view {
            if self.click_search_keyboard(x, y) && self.search_keyboard.is_none() {
                self.save_collection(entry);
            }
            return HomeAction::None;
        }
        if Rect(65.0, 35.0, 115.0, 55.0).contains(x, y) {
            return self.press_hubs(Keysym::Escape);
        }
        if matches!(view, View::Image(_) | View::Wallpaper(_)) {
            self.click_image(x, y);
            return HomeAction::None;
        }
        let count = self.row_count(&view);
        if matches!(view, View::Gallery(_)) {
            if count > 0 && FAVORITE_ACTION.contains(x, y) {
                return self.press_hubs(Keysym::F8);
            }
            if let Some(index) = (0..MEDIA_FILTERS.len()).find(|&i| filter_tab(i).contains(x, y)) {
                self.hubs.gallery_filter = index;
                self.hubs.row = 0;
                self.changed();
                return HomeAction::None;
            }
            let first = self.hubs.row / 6 * 6;
            if let Some(i) = (0..6).find(|&i| first + i < count && gallery_cell(i).contains(x, y)) {
                self.hubs.row = first + i;
                return self.activate_hub(view, self.hubs.row);
            }
            return HomeAction::None;
        }
        let first = self.hubs.row.min(count.saturating_sub(1)).saturating_sub(6);
        for (offset, index) in (first..count).take(7).enumerate() {
            if row_rect(offset).contains(x, y) {
                if self.hubs.row != index {
                    self.changed();
                }
                self.hubs.row = index;
                return self.activate_hub(view, index);
            }
        }
        HomeAction::None
    }
    pub(super) fn paint_hubs(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let Some(view) = self.hubs.view().cloned() else {
            return Ok(());
        };
        if let View::Image(item) | View::Wallpaper(item) = &view {
            return self.paint_image(cr, layout, item, matches!(view, View::Wallpaper(_)));
        }
        match &view {
            View::Customize if self.welcome_uses_wave() => {
                Self::paint_library_background(cr, layout, self.library_background().as_ref())?;
            }
            View::Customize if self.hubs.theme == GALLERY_THEME => {
                let wallpaper = self.welcome_wallpaper();
                self.paint_welcome_backdrop(cr, layout, wallpaper.as_ref())?;
                cr.set_source_rgba(0., 0., 0., 0.68);
                cr.paint()?;
            }
            View::Achievements(_) | View::Gallery(_) | View::Collections(_) | View::Collection(_) | View::PickCollection => {
                Self::paint_library_background(cr, layout, self.library_background().as_ref())?;
            }
            View::Game(entry) => {
                let hero = entry.hero.as_deref().and_then(|path| self.art(path));
                self.paint_background_art(cr, layout, hero.as_ref(), true)?;
            }
            _ => self.paint_warm_gradient(cr, layout)?,
        }
        cr.save()?;
        layout.content_transform(cr);
        if matches!(view, View::Customize) && matches!(self.hubs.theme, 1 | 2) {
            let color = if self.hubs.theme == 1 {
                (0.06, 0.19, 0.4)
            } else {
                (0.34, 0.11, 0.06)
            };
            let glow = cairo::RadialGradient::new(930.0, 450.0, 0.0, 930.0, 450.0, 760.0);
            glow.add_color_stop_rgba(0.0, color.0, color.1, color.2, 0.85);
            glow.add_color_stop_rgba(1.0, color.0, color.1, color.2, 0.0);
            cr.set_source(glow)?;
            cr.paint()?;
        }
        let (title, subtitle) = match &view {
            View::Game(entry) => {
                let stats = match self.hubs.game_data.get(&entry.id).map(|info| info.minutes) {
                    Some(Some(m)) => format!("{} h {} min played on Steam", m / 60, m % 60),
                    Some(None) => "Steam playtime unavailable".into(),
                    None => "Reading Steam playtime…".into(),
                };
                if let Some(art) = entry.logo.as_deref().and_then(|path| self.art(path)) {
                    image(cr, &art, (733., 220., 432., 256.), false)?;
                }
                (entry.label.clone(), stats)
            }
            View::Achievements(entry) => {
                self.paint_goals(cr, entry)?;
                return cr.restore();
            }
            View::PickCollection => ("Choose a collection".into(), "Game Library".into()),
            View::Collections(_) => ("Collections".into(), "Choose a collection".into()),
            View::Collection(name) => (name.clone(), "Installed games".into()),
            View::Name(_) => (
                "New Collection".into(),
                "Choose Save on the keyboard to finish".into(),
            ),
            View::Gallery(_) => ("Media Gallery".into(), "Screenshots and recordings".into()),
            View::Image(_) | View::Wallpaper(_) => unreachable!(),
            View::Customize => (
                "Customize Welcome Hub".into(),
                "Select widgets and background".into(),
            ),
            View::Displays => (
                "Screen and Video".into(),
                "Select a connected display".into(),
            ),
            View::Modes(display) => (display.name.clone(), "Resolution and refresh rate".into()),
            View::Confirm(name) => (
                name.clone(),
                "Keep this mode? Automatic restore after 15 seconds.".into(),
            ),
        };
        label(cr, "‹ Back", (72.0, 76.0), 22.0, 500, GREY, Align::Left);
        if let View::Gallery(group) = &view {
            label(cr, &title, (188., 76.), 31., 350, WHITE, Align::Left);
            for (i, title) in MEDIA_FILTERS.iter().enumerate() {
                let Rect(x, y, _, _) = filter_tab(i);
                let active = self.hubs.gallery_filter == i;
                label(cr, title, (x + 10., y + 32.), 21., if active { 600 } else { 350 },
                    if active { WHITE } else { GREY }, Align::Left);
            }
            let count = self.row_count(&view);
            let active = self.hubs.row.min(count.saturating_sub(1));
            let first = active / 6 * 6;
            if count == 0 {
                cr.set_source_rgb(0.72, 0.74, 0.77);
                paint_gallery_icon(cr, 640., 346., 72.)?;
                label(cr, if self.hubs.gallery_filter == 3 { "No favorites yet" } else { "No captures yet" }, (640., 431.), 25., 350, WHITE, Align::Center);
            } else {
                let status = format!("Newest first     {} / {count}", active + 1);
                label(cr, &status, (1168., 200.), 17., 400, GREY, Align::Right);
            }
            let items: Vec<_> = self.hubs.filtered_media(group.as_deref()).skip(first).take(6).cloned().collect();
            if let Some(selected) = items.get(active - first) {
                let action = if self.hubs.album.favorites.contains(&selected.path) {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                };
                let key = self.prompts().west;
                let Rect(x, y, w, h) = FAVORITE_ACTION;
                paint_hub_panel(cr, FAVORITE_ACTION, h / 2.)?;
                label(cr, &format!("{key}    {action}"), (x + w / 2., y + 26.), 16., 450, WHITE, Align::Center);
            }
            for (i, item) in items.iter().enumerate() {
                let title = self.media_label(item);
                let title = if item.video { format!("▶  {title}") } else { title };
                let cell = gallery_cell(i);
                self.paint_thumbnail(cr, cell, item.preview().as_deref(), &title, active == first + i)?;
                if self.hubs.album.favorites.contains(&item.path) {
                    gallery::favorite_badge(cr, cell)?;
                }
            }
            return cr.restore();
        }
        clip_label(cr, &title, Rect(72.0, 108.0, 1136.0, 65.0), 43.0, WHITE)?;
        label(cr, &subtitle, (72.0, 198.0), 21.0, 400, GREY, Align::Left);
        if matches!(view, View::Name(_)) {
            let query = self.query_with_caret();
            pill(
                cr,
                Rect(72.0, 235.0, 565.0, 55.0),
                if self.search.is_empty() {
                    "Collection name"
                } else {
                    &query
                },
                "",
                true,
            )?;
            self.paint_search_keyboard(cr)?;
        } else {
            let count = self.row_count(&view);
            let active = self.hubs.row.min(count.saturating_sub(1));
            let first = active.saturating_sub(6);
            for (offset, (title, value)) in self.visible_rows(&view, first).iter().enumerate() {
                let icon = (matches!(view, View::Game(..)) && first + offset == 2)
                    .then_some(WelcomeCard::Achievements);
                paint_pill(
                    cr,
                    row_rect(offset),
                    title,
                    value,
                    first + offset == active,
                    icon,
                )?;
            }
            if matches!(view, View::Customize) && active == WIDGETS.len() + 2 {
                let count = self.favorite_screenshots().count();
                let hint = match count {
                    0 => "Add screenshots to Favorites in Media Gallery.".into(),
                    1 => "Show your favorite screenshot in Showcase.".into(),
                    _ => format!("Cycle through {count} favorite screenshots in Showcase."),
                };
                label(cr, &hint, (72., 679.), 20., 400, GREY, Align::Left);
            }
            if matches!(view, View::Game(_)) && active == 5 {
                label(cr, "Parking can disconnect online games. Keeping a game running uses more power.",
                    (72., 621.), 20., 400, GREY, Align::Left);
            }
            if count == 0 {
                label(
                    cr,
                    "No items yet",
                    (72.0, 270.0),
                    23.0,
                    400,
                    GREY,
                    Align::Left,
                );
            }

        }
        if let Some(notice) = &self.notice {
            pill(cr, Rect(72.0, 655.0, 1136.0, 48.0), notice, "", false)?;
        }
        cr.restore()
    }
}
const FAVORITE_ACTION: Rect = Rect(112., 169., 255., 41.);
const MEDIA_FILTERS: [&str; 4] = ["All", "Screenshots", "Recordings", "Favorites"];

fn filter_tab(index: usize) -> Rect {
    let (x, w) = [(102., 78.), (180., 175.), (355., 161.), (516., 150.)][index];
    Rect(x, 106., w, 52.)
}

fn gallery_cell(index: usize) -> Rect {
    Rect(112. + (index % 3) as f64 * 356., 232. + (index / 3) as f64 * 211., 344., 193.5)
}

fn row_rect(index: usize) -> Rect {
    Rect(72.0, 230.0 + index as f64 * 60.0, 585.0, 52.0)
}
fn clip_label(
    cr: &Context,
    text: &str,
    rect: Rect,
    size: f64,
    color: (f64, f64, f64),
) -> Result<(), cairo::Error> {
    let Rect(x, y, w, h) = rect;
    cr.save()?;
    cr.rectangle(x, y, w, h);
    cr.clip();
    label(cr, text, (x, y + h * 0.74), size, 600, color, Align::Left);
    cr.restore()
}
fn achievement_count(value: Option<usize>) -> String {
    value.map_or_else(|| "—".into(), |n| n.to_string())
}

fn achievement_counts(progress: GameProgress) -> String {
    format!(
        "{} unlocked · {} total",
        achievement_count(progress.unlocked),
        achievement_count(progress.total)
    )
}

fn pill(
    cr: &Context,
    rect: Rect,
    title: &str,
    value: &str,
    active: bool,
) -> Result<(), cairo::Error> {
    paint_pill(cr, rect, title, value, active, None)
}

fn paint_pill(
    cr: &Context,
    rect: Rect,
    title: &str,
    value: &str,
    active: bool,
    icon: Option<WelcomeCard>,
) -> Result<(), cairo::Error> {
    let Rect(x, y, w, h) = rect;
    if active {
        rect.fill(cr, 4., (1., 1., 1., 0.10))?;
        super::visual::orbit(cr, rect, 4.)?;
    } else {
        cr.rectangle(x, y + h + 3., w, 0.75);
        cr.set_source_rgba(1., 1., 1., 0.18);
        cr.fill()?;
    }
    let foreground = WHITE;
    let mut inset = 18.0;
    if let Some(icon) = icon {
        let (r, g, b) = if active { foreground } else { icon.accent() };
        cr.set_source_rgb(r, g, b);
        paint_card_icon(cr, icon, x + 14.0, y + (h - 28.0) / 2.0, 28.0)?;
        inset += 32.0;
    }
    clip_label(
        cr,
        title,
        Rect(
            x + inset,
            y,
            w - inset - if value.is_empty() { 18.0 } else { 204.0 },
            h,
        ),
        22.0,
        foreground,
    )?;
    label(
        cr,
        value,
        (x + w - 18.0, y + h * 0.74),
        18.0,
        500,
        if active { foreground } else { GREY },
        Align::Right,
    );
    Ok(())
}

impl Home {
    pub(crate) fn refresh_displays(&mut self, displays: Vec<Display>) {
        if let Some((View::Modes(current), _)) = self.hubs.stack.last_mut() {
            if let Some(display) = displays.iter().find(|display| display.name == current.name) {
                *current = display.clone();
            }
        }
        self.hubs.displays = displays;
        self.changed();
    }
    pub(crate) fn recording_status(&mut self, manual: bool, replay: bool) {
        let message = if manual && !self.recording_manual {
            self.cue(Cue::RecordStart);
            self.status.show_capture(super::CaptureNotice::RecordingStarted);
            Some("Recording started")
        } else if replay && !self.recording_replay {
            self.cue(Cue::RecordStart);
            Some("Replay buffer enabled")
        } else if self.recording_manual && !manual {
            Some("Recording stopped")
        } else if self.recording_replay && !replay {
            self.cue(Cue::RecordSaved);
            Some("Replay buffer disabled")
        } else {
            None
        };
        if manual || replay { self.wake_welcome(); }
        if self.recording_manual != manual {
            self.recording_since = manual.then(std::time::Instant::now);
        }
        self.recording_manual = manual;
        self.recording_replay = replay;
        if let Some(message) = message {
            self.record_notification(message);
        }
        self.changed();
    }
    pub(crate) fn recording_saving(&mut self) {
        self.status.show_capture(super::CaptureNotice::RecordingSaving);
    }
    pub(crate) fn media_saved(&mut self, path: PathBuf) {
        self.cue(Cue::RecordSaved);
        self.status.show_capture(super::CaptureNotice::RecordingSaved);
        self.record_capture(&format!(
            "Recording saved · {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ), path);
    }
    pub(crate) fn recording_error(&mut self, error: String) {
        self.status.show_capture(super::CaptureNotice::RecordingFailed);
        self.control_error(&error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn root() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "ps5-wc-hubs-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }
    #[test]
    fn capture_search_returns_to_the_same_query_and_gallery_filters_by_type() {
        let root = root();
        for file in ["screenshots/Local/landscape.png", "recordings/Local/replay.mp4"] {
            let path = root.join("state").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, []).unwrap();
        }
        let mut home = Home::new_before_catalog();
        home.update_media(crate::capture::media_library(&root));
        home.open_search();
        home.press_inner(Keysym::ISO_Left_Tab);
        home.search = "land".into();
        assert_eq!(home.search_indices().len(), 1);
        home.press_inner(Keysym::Return);
        assert!(matches!(home.hubs.view(), Some(View::Image(_))));
        home.press_inner(Keysym::Escape);
        assert_eq!(home.overlay, Overlay::Search);
        assert_eq!(home.search, "land");
        assert_eq!(home.search_page, super::super::SearchTab::Captures);
        home.search = "video".into();
        assert!(matches!(home.activate(), HomeAction::PlayCapture(_)));
        home.press_inner(Keysym::Escape);
        home.open_gallery();
        for (count, video) in [(1, false), (1, true), (0, false), (2, false)] {
            home.press_inner(Keysym::Tab);
            assert_eq!(home.row_count(&View::Gallery(None)), count);
            if count == 1 {
                assert_eq!(home.hubs.filtered_media(None).next().unwrap().video, video);
            }
        }
        let Rect(x, y, w, h) = filter_tab(1);
        home.click_hubs(x + w / 2., y + h / 2.);
        assert_eq!(home.hubs.gallery_filter, 1);
        let Rect(x, y, w, h) = gallery_cell(0);
        assert_eq!(w / h, 16. / 9.);
        home.click_hubs(x + w / 2., y + h / 2.);
        assert!(matches!(home.hubs.view(), Some(View::Image(_))));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn welcome_grid_matches_the_reference_and_reflows_hidden_widgets() {
        let layout = Layout { height: 1620. };
        for (index, (x, y, h)) in [
            (180., 528., 328.), (716., 528., 152.), (1252., 528., 152.),
            (180., 880., 152.), (716., 704., 328.), (1252., 704., 328.),
            (1782., 528., 504.),
        ].into_iter().enumerate() {
            let Rect(left, top, width, height) = welcome::Grid::default().rect(layout, index, 7);
            assert_eq!((left / 1.5, top / 1.5, width / 1.5, height / 1.5), (x, y, 504., h));
        }
        let mut home = Home::new_before_catalog();
        for mask in 0_u8..32 {
            home.hubs.widgets = mask;
            let count = home.welcome_cards().count();
            assert_eq!(count, 1 + mask.count_ones() as usize + usize::from(mask == 31));
            for (i, card) in home.welcome_cards().enumerate() {
                let Rect(x, y, w, h) = home.hubs.welcome.layout(home.hubs.widgets).rect(layout, i, count);
                assert!(y + h <= layout.height);
                if matches!(card, WelcomeCard::Achievements | WelcomeCard::Captures | WelcomeCard::Recent) {
                    assert!(h >= 328. * 1.5, "widget mask {mask} compressed slot {i}");
                }
                for j in 0..i {
                    let Rect(a, b, c, d) = home.hubs.welcome.layout(home.hubs.widgets).rect(layout, j, count);
                    assert!(a + c <= x || x + w <= a || b + d <= y || y + h <= b);
                }
            }
        }
    }

    #[test]
    fn welcome_library_navigation_restores_the_correct_neighbor() {
        let mut home = Home::new_before_catalog();
        home.reduced_motion = true;
        home.hubs.widgets = 31;
        for i in [2, 5] {
            home.focus_welcome(Some(i));
            home.press_welcome(Keysym::Right);
            assert_eq!(home.hubs.welcome_focus, Some(LIBRARY_CARD));
            assert!(!home.carousel_focused());
            assert_eq!(home.welcome_offset(std::time::Instant::now()), HUB_PAN);
            home.press_welcome(Keysym::Right);
            assert_eq!(home.hubs.welcome_focus, Some(LIBRARY_CARD));
            home.press_welcome(Keysym::Left);
            assert_eq!(home.hubs.welcome_focus, Some(i));
            assert_eq!(home.welcome_offset(std::time::Instant::now()), 0.);
        }
        home.press_welcome(Keysym::Escape);
        assert!(home.carousel_focused());
    }

    #[test]
    fn welcome_pointer_picking_accounts_for_library_pan() {
        let mut home = Home::new_before_catalog();
        home.reduced_motion = true;
        home.hubs.widgets = 31;
        home.focus_welcome(Some(LIBRARY_CARD));
        // Battery card shifted one column left.
        let layout = Layout { height: 1620. };
        home.click_welcome(layout, 900. * 1.5, 403. * 1.5).unwrap();
        assert_eq!(home.hubs.welcome_focus, Some(2));
    }

    #[test]
    fn unlock_requires_a_known_baseline_for_the_same_account() {
        let mut hubs = Hubs::default();
        let progress = |n| GameProgress { unlocked: Some(n), total: Some(10) };
        let mut snapshot = welcome_snapshot(None, &mut WelcomeCache::default());
        snapshot.account = Some(7);
        snapshot.achievements.insert(42, progress(2));
        assert!(snapshot.unlock(&hubs).is_none());
        hubs.account = Some(7);
        hubs.achievements.insert(42, progress(1));
        assert_eq!(snapshot.unlock(&hubs), Some((42, Cue::Achievement)));
        snapshot.achievements.insert(42, progress(10));
        assert_eq!(snapshot.unlock(&hubs), Some((42, Cue::Platinum)));
        snapshot.achievements.insert(42, GameProgress { unlocked: Some(2), total: Some(2) });
        assert_eq!(snapshot.unlock(&hubs), Some((42, Cue::Achievement)));
        snapshot.achievements.insert(42, progress(2));
        hubs.achievements.insert(42, progress(2));
        assert!(snapshot.unlock(&hubs).is_none());
        hubs.account = Some(8);
        hubs.achievements.insert(42, progress(0));
        assert!(snapshot.unlock(&hubs).is_none());
    }

    #[test]
    fn manifest_cache_tracks_same_size_replacements_and_removals() {
        let root = root();
        let apps = root.join("steamapps");
        fs::create_dir_all(&apps).unwrap();
        let path = apps.join("appmanifest_42.acf");
        let mut cache = WelcomeCache::default();
        for size in [12, 34] {
            let tmp = apps.join("new");
            fs::write(&tmp, format!(r#""BytesToDownload" "{size}""#)).unwrap();
            fs::rename(tmp, &path).unwrap();
            assert_eq!(downloads(&root, &mut cache).bytes, size);
            assert_eq!(downloads(&root, &mut cache).bytes, size);
        }
        fs::remove_file(path).unwrap();
        assert_eq!(downloads(&root, &mut cache).count, 0);
        assert!(cache.manifests.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn download_card_uses_one_unit_and_waits_for_a_known_total() {
        let mut stats = SteamDownloads { count: 3, bytes: 0, received: 0 };
        assert_eq!(stats.transfer_progress(), ("Waiting to download".into(), None));
        stats.bytes = 29 * 1024 * 1024;
        assert_eq!(stats.transfer_progress(), ("0 of 29 MiB".into(), Some(0.)));
        stats.received = stats.bytes / 2;
        assert_eq!(stats.transfer_progress(), ("14.5 of 29 MiB".into(), Some(0.5)));
    }

    #[test]
    fn steam_snapshot_reads_timestamp_accounts_and_deduplicates_downloads() {
        let root = root();
        fs::create_dir_all(root.join("config")).unwrap();
        fs::create_dir_all(root.join("userdata/1/config")).unwrap();
        fs::create_dir_all(root.join("steamapps/downloading/42")).unwrap();
        fs::write(
            root.join("config/loginusers.vdf"),
            "\"users\"\n{\n\"76561197960265729\"\n{\n\"timestamp\" \"123\"\n}\n}\n",
        )
        .unwrap();
        fs::write(
            root.join("userdata/1/config/localconfig.vdf"),
            "\"apps\"\n{\n\"42\"\n{\n\"LastPlayed\" \"456\"\n\"Playtime\" \"125\"\n}\n}\n",
        )
        .unwrap();
        fs::write(
            root.join("steamapps/appmanifest_42.acf"),
            "\"BytesToDownload\" \"2000\"\n\"BytesDownloaded\" \"900\"\n",
        )
        .unwrap();
        assert_eq!(
            welcome_snapshot(Some(&root), &mut WelcomeCache::default()).recent.as_ref(),
            &[("42".into(), 125)]
        );
        assert_eq!(activities::game_data(&root, "42").unwrap().minutes, Some(125));
        assert_eq!(
            downloads(&root, &mut WelcomeCache::default()),
            SteamDownloads {
                count: 1,
                bytes: 2000,
                received: 900
            }
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn game_home_policy_is_opt_in_and_scoped_to_one_steam_game() {
        use crate::game_session::Mode;
        let mut home = Home::new_before_catalog();
        home.root = root();
        home.hubs = Hubs::load(&home.root);
        let entry = Entry { id: "42".into(), label: "Fixture".into(), image: None,
            hero: None, logo: None, description: None };
        home.game_hub(entry);
        assert_eq!(home.game_home_mode("42"), Mode::Parked);
        for _ in 0..5 { home.press_hubs(Keysym::Down); }
        home.press_hubs(Keysym::Return);
        assert_eq!(home.game_home_mode("42"), Mode::Muted);
        assert_eq!(home.game_home_mode("43"), Mode::Parked);
        assert!(Hubs::load(&home.root).keep_running.contains("42"));
        home.press_hubs(Keysym::Return);
        assert_eq!(home.game_home_mode("42"), Mode::Parked);
        assert!(Hubs::load(&home.root).keep_running.is_empty());
        fs::remove_dir_all(home.root).unwrap();
    }

    #[test]
    fn collections_and_preferences_survive_restart() {
        let root = root();
        let mut hubs = Hubs::load(&root);
        hubs.collections.insert(
            "Couch co-op 🎮".into(),
            ["42".to_owned(), "1030300".to_owned()].into(),
        );
        hubs.collections
            .insert("Empty collection".into(), BTreeSet::new());
        hubs.presets.insert("42".into(), 2);
        hubs.keep_running.insert("42".into());
        hubs.widgets = 5;
        hubs.theme = 2;
        hubs.save(&root).unwrap();
        let read = Hubs::load(&root);
        assert_eq!(read.collections, hubs.collections);
        assert_eq!(read.presets, hubs.presets);
        assert_eq!(read.keep_running, hubs.keep_running);

        assert_eq!((read.widgets, read.theme), (5, 2));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn black_wave_is_selectable_and_preserves_the_custom_welcome_wallpaper() {
        let root = root();
        let original = root.join("state/welcome-theme/wallpaper.png");
        fs::create_dir_all(original.parent().unwrap()).unwrap();
        fs::write(&original, b"custom").unwrap();
        let mut home = Home::new_before_catalog();
        home.root = root.clone();
        home.hubs = Hubs::load(&root);
        home.intro.done = true;
        home.open_welcome_hub();
        for key in [Keysym::F6, Keysym::Right, Keysym::Right, Keysym::Return] {
            home.press_welcome(key);
        }
        assert!(matches!(home.hubs.view(), Some(View::Customize)));
        assert_eq!(home.hubs.row, WIDGETS.len());
        for name in ["Blue", "Ember", "Black Wave"] {
            home.press_hubs(Keysym::Return);
            assert_eq!(home.rows(&View::Customize)[WIDGETS.len()].1, name);
        }
        home.press_hubs(Keysym::Escape);
        assert!(home.uses_library_backdrop());
        home.hubs = Hubs::load(&root);
        let path = root.join("assets/ui/library-wave.png");
        assert_eq!(home.welcome_wallpaper_path().as_ref(), Some(&path));
        assert!(home.welcome_uses_art(&path));
        assert!(home.uses_library_backdrop());
        home.customize_welcome();
        home.activate_hub(View::Customize, WIDGETS.len());
        home.press_hubs(Keysym::Escape);
        assert!(!home.uses_library_backdrop());
        assert_eq!(home.welcome_wallpaper_path().as_ref(), Some(&original));
        assert_eq!(fs::read(original).unwrap(), b"custom");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_settings_keep_values_in_range() {
        let root = root();
        fs::create_dir_all(root.join("state")).unwrap();
        fs::write(
            root.join("state/hubs.conf"),
            "welcome\t1\t255\t255\npreset\t42\t255\ncollection\tTest\t42\t../bad\n",
        )
        .unwrap();
        let hubs = Hubs::load(&root);
        assert_eq!((hubs.widgets, hubs.theme), (31, 2));
        assert_eq!(hubs.preset("42"), 2);
        assert_eq!(hubs.collections["Test"].len(), 1);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn steam_registry_parser_handles_quoted_braces_and_repeated_app_ids() {
        let data = "\"Unrelated\"\n{\n\"42\"\n{\n\"noise\" \"{still quoted}\"\n}\n}\n\"Software\"\n{\n\"Valve\"\n{\n\"Steam\"\n{\n\"apps\"\n{\n\"42\"\n{\n\"Playtime\" \"125\"\n}\n}\n}\n}\n}\n";
        let apps = section(data, "apps").unwrap();
        assert!(section(apps, "42").unwrap().contains("125"));
    }
    #[test]
    fn leaving_hub_restores_library_selection_and_scroll() {
        let mut home = Home::new();
        home.library.open = true;
        home.library.selected = 9;
        home.library.offset = 1024.0;
        home.open_collections();
        assert_eq!(home.overlay, Overlay::Hubs);
        home.press_hubs(Keysym::Escape);
        assert_eq!(home.overlay, Overlay::None);
        assert!(home.library.open);
        assert_eq!(home.library.selected, 9);
        assert_eq!(home.library.offset, 1024.0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum WelcomeCard {
    Recent = 4,
    Downloads = 2,
    Controller = 0,
    Achievements = 1,
    Captures = 3,
    Customize = 5,
    Library = 6,
}

impl WelcomeCard {
    fn title(self) -> &'static str {
        match self {
            Self::Recent => "Recently Played",
            Self::Downloads => "Steam Downloads",
            Self::Controller => "Controller",
            Self::Achievements => "Steam Achievements",
            Self::Captures => "Media Gallery",
            Self::Customize => "Customize Hub",
            Self::Library => "Game Library",
        }
    }

    fn accent(self) -> (f64, f64, f64) {
        match self {
            Self::Recent => (0.39, 0.81, 0.86),
            Self::Downloads => (0.44, 0.62, 1.0),
            Self::Controller => (0.49, 0.87, 0.72),
            Self::Achievements => (0.95, 0.77, 0.43),
            Self::Captures => (0.84, 0.62, 0.87),
            Self::Customize => (0.89, 0.74, 0.51),
            Self::Library => WHITE,
        }
    }
}

// The reference mosaic is three 152px rows with 24px vertical gutters.
// Use the 1920x1080 reference for layout, independently of output scale.
const LIBRARY_CARD: usize = 6;
const HUB_PAN: f64 = (1782.0 - 1252.0) * 1.5;
const PAN_DURATION: f64 = 0.32;

pub(super) fn paint_gallery_icon(cr: &Context, cx: f64, cy: f64, size: f64) -> Result<(), cairo::Error> {
    paint_card_icon(cr, WelcomeCard::Captures, cx - size / 2., cy - size / 2., size)
}

pub(super) fn paint_goal_icon(cr: &Context, x: f64, y: f64, size: f64) -> Result<(), cairo::Error> {
    paint_card_icon(cr, WelcomeCard::Achievements, x, y, size)
}

fn paint_card_icon(
    cr: &Context,
    card: WelcomeCard,
    x: f64,
    y: f64,
    size: f64,
) -> Result<(), cairo::Error> {
    cr.save()?;
    cr.translate(x, y);
    cr.scale(size / 32.0, size / 32.0);
    cr.new_path();
    cr.set_line_width(2.2);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    match card {
        WelcomeCard::Recent => {
            cr.arc(16.0, 16.0, 11.0, 0.0, std::f64::consts::TAU);
            cr.move_to(16.0, 9.0);
            cr.line_to(16.0, 16.0);
            cr.line_to(21.0, 19.0);
        }
        WelcomeCard::Downloads => {
            cr.move_to(16.0, 5.0);
            cr.line_to(16.0, 21.0);
            cr.move_to(10.0, 15.0);
            cr.line_to(16.0, 21.0);
            cr.line_to(22.0, 15.0);
            cr.move_to(6.0, 22.0);
            cr.line_to(6.0, 27.0);
            cr.line_to(26.0, 27.0);
            cr.line_to(26.0, 22.0);
        }
        WelcomeCard::Controller => {
            cr.move_to(9.0, 10.0);
            cr.curve_to(5.0, 10.0, 3.0, 19.0, 4.0, 23.0);
            cr.curve_to(5.0, 27.0, 9.0, 24.0, 12.0, 21.0);
            cr.line_to(20.0, 21.0);
            cr.curve_to(23.0, 24.0, 27.0, 27.0, 28.0, 23.0);
            cr.curve_to(29.0, 19.0, 27.0, 10.0, 23.0, 10.0);
            cr.close_path();
            cr.move_to(8.0, 15.0);
            cr.line_to(14.0, 15.0);
            cr.move_to(11.0, 12.0);
            cr.line_to(11.0, 18.0);
            cr.new_sub_path();
            cr.arc(22.0, 15.0, 1.0, 0.0, std::f64::consts::TAU);
        }
        WelcomeCard::Achievements => {
            cr.move_to(9.0, 5.0);
            cr.line_to(23.0, 5.0);
            cr.line_to(22.0, 13.0);
            cr.curve_to(22.0, 18.0, 10.0, 18.0, 10.0, 13.0);
            cr.close_path();
            cr.move_to(9.0, 7.0);
            cr.line_to(4.0, 7.0);
            cr.curve_to(4.0, 12.0, 6.0, 14.0, 10.0, 14.0);
            cr.move_to(23.0, 7.0);
            cr.line_to(28.0, 7.0);
            cr.curve_to(28.0, 12.0, 26.0, 14.0, 22.0, 14.0);
            cr.move_to(16.0, 17.0);
            cr.line_to(16.0, 26.0);
            cr.move_to(10.0, 26.0);
            cr.line_to(22.0, 26.0);
        }
        WelcomeCard::Captures => {
            super::rounded(cr, 5.0, 6.0, 22.0, 20.0, 3.0);
            cr.move_to(6.0, 22.0);
            cr.line_to(12.0, 15.0);
            cr.line_to(16.0, 19.0);
            cr.line_to(21.0, 14.0);
            cr.line_to(26.0, 19.0);
            cr.new_sub_path();
            cr.arc(12.0, 11.0, 1.0, 0.0, std::f64::consts::TAU);
        }
        WelcomeCard::Library => {
            for row in 0..2 {
                for col in 0..3 {
                    cr.rectangle(3. + 9. * f64::from(col), 6. + 10. * f64::from(row), 7., 8.);
                }
            }
            cr.fill()?;
        }
        WelcomeCard::Customize => {
            for (row, stop) in [(8.0, 11.0), (16.0, 21.0), (24.0, 15.0)] {
                cr.move_to(5.0, row);
                cr.line_to(27.0, row);
                cr.move_to(stop, row - 3.0);
                cr.line_to(stop, row + 3.0);
            }
        }
    }
    cr.stroke()?;
    cr.restore()
}

impl Home {
    pub(super) fn welcome_selected(&self) -> bool {
        self.page == super::Page::Games
            && !self.library.open
            && self.game == 0
            && matches!(self.overlay, Overlay::None | Overlay::Control)
    }

    pub(super) fn reset_welcome_focus(&mut self) {
        if self.hubs.welcome.leave() { self.scene.invalidate_welcome_cards(); }
        self.hubs.welcome_focus = None;
        self.hubs.welcome_scroll = None;
    }

    pub(super) fn welcome_panning(&self, now: std::time::Instant) -> bool {
        self.welcome_selected() && (self.welcome_moving(now) || self.hubs.welcome_scroll.is_some_and(|(start, _)| {
            now.saturating_duration_since(start).as_secs_f64() < PAN_DURATION
        }))
    }

    pub(super) fn welcome_offset(&self, now: std::time::Instant) -> f64 {
        let end = if self.hubs.welcome_focus == Some(LIBRARY_CARD) { HUB_PAN } else { 0. };
        if let Some((start, from)) = self.hubs.welcome_scroll {
            let t = now.saturating_duration_since(start).as_secs_f64() / PAN_DURATION;
            from + (end - from) * super::visual::carousel_easing(t)
        } else {
            end
        }
    }

    fn focus_welcome(&mut self, next: Option<usize>) {
        let previous = self.hubs.welcome_focus;
        if (next == Some(LIBRARY_CARD)) != (previous == Some(LIBRARY_CARD)) {
            let now = std::time::Instant::now();
            self.hubs.welcome_scroll = (!self.reduced_motion).then(|| (now, self.welcome_offset(now)));
            if next == Some(LIBRARY_CARD) {
                self.hubs.library_origin = previous.filter(|&i| i == 2 || i == 5).unwrap_or(2);
            }
        }
        self.enter_or_leave(next);
        self.hubs.welcome_focus = next;
        self.changed();
    }

    fn welcome_cards(&self) -> impl Iterator<Item = WelcomeCard> + '_ {
        self.hubs.welcome.layout(self.welcome_mask()).cards(self.welcome_mask())
    }

    pub(super) fn press_welcome(&mut self, sym: Keysym) -> Option<HomeAction> {
        if !self.welcome_selected() || self.overlay != Overlay::None {
            return None;
        }
        self.press_entered(sym)
    }

    fn activate_welcome_card(&mut self, index: usize) -> HomeAction {
        let card = self.welcome_cards().nth(index);
        match card {
            Some(WelcomeCard::Recent) => {
                let entry = self.hubs.recent.first().and_then(|(id, _)| {
                    self.library
                        .games
                        .iter()
                        .find(|entry| &entry.id == id)
                        .cloned()
                });
                if let Some(entry) = entry {
                    self.game_hub(entry);
                } else {
                    return HomeAction::SteamPage("steam://open/games".into());
                }
            }
            Some(WelcomeCard::Downloads) => {
                return HomeAction::SteamPage("steam://open/downloads".into())
            }
            Some(WelcomeCard::Achievements) => {
                let current = self
                    .welcome_achievement_game()
                    .map_or("", |entry| entry.id.as_str());
                self.hubs.welcome_achievement = self.next_achievement_game(current);
                self.scene.invalidate_welcome_cards();
                self.changed();
            }
            Some(WelcomeCard::Captures) => self.open_gallery(),
            Some(WelcomeCard::Customize) => self.customize_welcome(),
            Some(WelcomeCard::Library) => self.open_library(),
            _ => (),
        }
        HomeAction::None
    }

    pub(super) fn click_welcome(&mut self, layout: Layout, x: f64, y: f64) -> Option<HomeAction> {
        if !self.welcome_selected() {
            return None;
        }
        self.welcome_pointer(layout, x, y)
    }

    pub(super) fn welcome_theme(&self) -> u64 {
        u64::from(self.hubs.theme) | (self.hubs.album.revision << 8)
    }

    pub(super) fn paint_welcome_tile(&self, cr: &Context, rect: Rect) -> Result<(), cairo::Error> {
        let Rect(x, y, size, _) = rect;
        paint_hub_panel(cr, rect, 34.)?;
        cr.save()?;
        cr.translate(x, y);
        cr.scale(size / 100.0, size / 100.0);
        cr.set_line_width(1.65);
        for (glyph, cx, cy, rotation) in [
            ('□', 38.0, 43.0, 0.0),
            ('△', 59.0, 39.5, -0.27),
            ('×', 38.0, 61.5, 0.0),
            ('○', 56.3, 61.5, 0.0),
        ] {
            cr.save()?;
            cr.translate(cx, cy);
            cr.rotate(rotation);
            super::rounded(cr, -8.0, -8.0, 16.0, 16.0, 0.5);
            cr.set_source_rgb(0.94, 0.94, 0.93);
            cr.fill()?;
            cr.set_source_rgb(0.12, 0.13, 0.14);
            match glyph {
                '□' => cr.rectangle(-4.85, -4.85, 9.7, 9.7),
                '△' => {
                    cr.move_to(0.0, -5.35);
                    cr.line_to(5.3, 4.5);
                    cr.line_to(-5.3, 4.5);
                    cr.close_path();
                }
                '×' => {
                    cr.move_to(-5.0, -5.0);
                    cr.line_to(5.0, 5.0);
                    cr.move_to(5.0, -5.0);
                    cr.line_to(-5.0, 5.0);
                }
                _ => cr.arc(0.0, 0.0, 5.25, 0.0, std::f64::consts::TAU),
            }
            cr.stroke()?;
            cr.restore()?;
        }
        cr.restore()
    }

    pub(super) fn welcome_uses_wave(&self) -> bool {
        self.hubs.theme == BLACK_WAVE || (self.hubs.theme == GALLERY_THEME &&
            self.hubs.album.background.as_ref().is_none_or(|path| matches!(self.art.get(path), Some(None))))
    }

    pub(super) fn welcome_wallpaper_path(&self) -> Option<PathBuf> {
        if self.welcome_uses_wave() { return Some(self.asset(super::library::LIBRARY_WAVE)); }
        match self.hubs.theme {
            0 => Some(self.hubs.wallpaper.clone()),
            GALLERY_THEME => self.hubs.album.background.clone(),
            _ => None,
        }
    }

    pub(super) fn welcome_wallpaper(&mut self) -> Option<cairo::ImageSurface> {
        self.welcome_wallpaper_path()
            .and_then(|path| self.art(&path))
    }

    pub(super) fn paint_welcome_backdrop(
        &self,
        cr: &Context,
        layout: Layout,
        wallpaper: Option<&cairo::ImageSurface>,
    ) -> Result<(), cairo::Error> {
        if let Some(wallpaper) = wallpaper {
            return image(
                cr,
                wallpaper,
                (0.0, 0.0, super::visual::DESIGN_WIDTH, layout.height),
                true,
            );
        }

        let (light, edge) = match self.hubs.theme {
            1 => ((0.06, 0.29, 0.76), (0.32, 0.72, 1.0)),
            2 => ((0.47, 0.14, 0.20), (1.0, 0.53, 0.30)),
            _ => ((0.10, 0.21, 0.62), (0.34, 0.64, 0.94)),
        };
        cr.set_source_rgb(0.020, 0.026, 0.054);
        cr.paint()?;
        let glow = cairo::RadialGradient::new(
            2210.0,
            layout.y(520.0),
            0.0,
            2210.0,
            layout.y(520.0),
            1650.0,
        );
        glow.add_color_stop_rgba(0.0, light.0, light.1, light.2, 0.88);
        glow.add_color_stop_rgba(0.55, light.0, light.1, light.2, 0.30);
        glow.add_color_stop_rgba(1.0, light.0, light.1, light.2, 0.0);
        cr.set_source(glow)?;
        cr.paint()?;

        // Contours are rendered once per theme and output size.
        for band in 0..8 {
            let offset = f64::from(band) * 42.0;
            cr.move_to(-150.0, layout.y(1240.0 + offset));
            cr.curve_to(
                630.0,
                layout.y(315.0 + offset),
                1060.0,
                layout.y(1270.0 + offset),
                1660.0,
                layout.y(695.0 + offset),
            );
            cr.curve_to(
                2210.0,
                layout.y(170.0 + offset),
                2410.0,
                layout.y(995.0 + offset),
                3020.0,
                layout.y(290.0 + offset),
            );
            let tint = cairo::LinearGradient::new(0.0, 0.0, 2880.0, 0.0);
            tint.add_color_stop_rgba(0.0, 0.44, 0.34, 0.78, 0.02);
            tint.add_color_stop_rgba(0.46, 0.48, 0.39, 0.85, 0.09);
            tint.add_color_stop_rgba(
                0.79,
                edge.0,
                edge.1,
                edge.2,
                if band % 3 == 0 { 0.27 } else { 0.12 },
            );
            tint.add_color_stop_rgba(1.0, edge.0, edge.1, edge.2, 0.06);
            cr.set_source(tint)?;
            cr.set_line_width(if band % 3 == 0 { 5.0 } else { 2.5 });
            cr.stroke()?;
        }
        Ok(())
    }

    fn recent_covers(&self) -> impl Iterator<Item = &std::path::Path> {
        self.hubs.recent.iter().take(32).filter_map(|(id, _)| {
            self.games.iter().find(|game| &game.id == id)?.image.as_deref()
        }).take(4)
    }

    fn library_artwork(&self) -> Option<&std::path::Path> {
        self.games.iter().rev().find_map(|entry| entry.image.as_deref().or(entry.hero.as_deref()))
    }

    pub(super) fn welcome_uses_art(&self, path: &std::path::Path) -> bool {
        self.last_capture.as_deref() == Some(path)
            || self.recent_entry().and_then(|game| game.hero.as_deref()) == Some(path)
            || self.library_artwork() == Some(path)
            || self.welcome_wallpaper_path().as_deref() == Some(path)
            || self.welcome_achievement_game().and_then(|game| game.logo.as_deref()) == Some(path)
            || self.recent_covers().any(|cover| cover == path)
    }

    pub(super) fn welcome_library_rect(&self, layout: Layout) -> Option<Rect> {
        let count = self.welcome_cards().count();
        (count > LIBRARY_CARD).then(|| self.hubs.welcome.layout(self.welcome_mask()).rect(layout, LIBRARY_CARD, count))
    }

    pub(super) fn welcome_bounds(&self, layout: Layout) -> Rect {
        let count = self.welcome_cards().count().min(LIBRARY_CARD);
        let Rect(x, y, _, _) = self.hubs.welcome.layout(self.welcome_mask()).rect(layout, 0, count);
        let (right, bottom) = (0..count).fold((x, y), |(right, bottom), index| {
            let Rect(left, top, w, h) = self.hubs.welcome.layout(self.welcome_mask()).rect(layout, index, count);
            (right.max(left + w), bottom.max(top + h))
        });
        Rect(x, y, right - x, bottom - y)
    }

    pub(super) fn welcome_focus_rect(&self, layout: Layout) -> Option<(usize, Rect)> {
        if self.welcome_toolbar_active() { return None; }
        let index = self.hubs.welcome_focus?;
        let count = self.welcome_cards().count();
        (index < count).then(|| (index, self.hubs.welcome.layout(self.welcome_mask()).rect(layout, index, count)))
    }

    pub(super) fn paint_welcome_focus(&self, cr: &Context, rect: Rect) -> Result<(), cairo::Error> {
        let Rect(x, y, w, h) = rect;
        if self.welcome_lifted() {
            super::rounded(cr, x, y, w, h, 24.);
            cr.set_source_rgba(0.68, 0.83, 1., 0.19);
            cr.fill()?;
            return self.focus_ring(cr, Rect(x - 8., y - 8., w + 16., h + 16.), 32.);
        }
        self.focus_ring(cr, Rect(x - 5., y - 5., w + 10., h + 10.), 30.)
    }

    // Only immutable data crosses the login worker boundary. Cairo surfaces
    // stay on the thread that decoded them.
    pub(super) fn welcome_content(&self) -> WelcomeContent {
        let game = self.welcome_achievement_game();
        WelcomeContent {
            grid: self.hubs.welcome.layout(self.welcome_mask()),
            cards: self.welcome_cards().collect(),
            recent: self.hubs.recent.first().map(|(id, minutes)| {
                let entry = self.library.games.iter().find(|entry| &entry.id == id);
                (entry.map_or_else(|| format!("Steam app {id}"), |entry| entry.label.clone()), *minutes)
            }),
            covers: self.recent_covers().map(PathBuf::from).collect(),
            downloads: self.hubs.downloads.clone(),
            controller: self.status.controller,
            battery: self.status.battery,
            title: game.map_or_else(|| "No Steam games".into(), |entry| entry.label.clone()),
            logo: game.and_then(|entry| entry.logo.clone()),
            stats: game.map_or_else(GameProgress::default, |entry| self.achievement_progress(entry)),
            capture: self.last_capture.clone(),
            media_count: self.hubs.media.len(),
            wallpaper: self.welcome_wallpaper_path(),
            library: self.library_artwork().map(PathBuf::from),
            game_count: self.library.games.len(),
        }
    }

    pub(super) fn paint_welcome_cards(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        self.welcome_content().paint_cards(cr, layout, |path| self.art(path))
    }

    pub(super) fn paint_welcome_library(&mut self, cr: &Context, layout: Layout, rect: Rect) -> Result<(), cairo::Error> {
        self.welcome_content().paint_library(cr, layout, rect, |path| self.art(path))
    }
}

pub(super) struct WelcomeContent {
    grid: welcome::Grid,
    cards: Vec<WelcomeCard>,
    recent: Option<(String, u64)>,
    covers: Vec<PathBuf>,
    downloads: Option<SteamDownloads>,
    controller: bool,
    battery: Option<u8>,
    title: String,
    logo: Option<PathBuf>,
    stats: GameProgress,
    capture: Option<PathBuf>,
    media_count: usize,
    wallpaper: Option<PathBuf>,
    library: Option<PathBuf>,
    game_count: usize,
}

impl WelcomeContent {
    pub(super) fn paint_cards(&self, cr: &Context, layout: Layout,
        mut load: impl FnMut(&std::path::Path) -> Option<cairo::ImageSurface>) -> Result<(), cairo::Error> {
        let count = self.cards.len().min(LIBRARY_CARD);
        for (index, &card) in self.cards.iter().take(count).enumerate() {
            self.paint_widget(cr, layout, card, self.grid.rect(layout, index, count), &mut load)?;
        }
        Ok(())
    }

    pub(super) fn paint_library(&self, cr: &Context, layout: Layout, rect: Rect,
        load: impl FnMut(&std::path::Path) -> Option<cairo::ImageSurface>) -> Result<(), cairo::Error> {
        self.paint_widget(cr, layout, WelcomeCard::Library, rect, load)
    }

    fn paint_widget(&self, cr: &Context, layout: Layout, card: WelcomeCard, rect @ Rect(x, y, w, h): Rect,
                    mut load: impl FnMut(&std::path::Path) -> Option<cairo::ImageSurface>) -> Result<(), cairo::Error> {
        let art = match card {
            WelcomeCard::Captures => self.capture.as_deref(),
            WelcomeCard::Customize => self.wallpaper.as_deref(),
            WelcomeCard::Library => self.library.as_deref(),
            _ => None,
        }.and_then(&mut load);
        cr.save()?;
        super::rounded(cr, x, y, w, h, 24.);
        cr.clip();
        let panel = cairo::LinearGradient::new(x, y, x - w * 0.12, y + h);
        panel.add_color_stop_rgb(0., 0.087, 0.102, 0.118);
        panel.add_color_stop_rgb(0.55, 0.108, 0.123, 0.137);
        panel.add_color_stop_rgb(1., 0.145, 0.158, 0.171);
        cr.set_source(panel)?;
        cr.paint()?;
        if let Some(art) = &art {
            image(cr, art, (x, y, w, h), true)?;
            let shade = cairo::LinearGradient::new(x, y, x, y + h);
            shade.add_color_stop_rgba(0., 0., 0., 0., 0.76);
            shade.add_color_stop_rgba(0.42, 0., 0., 0., 0.06);
            shade.add_color_stop_rgba(0.63, 0., 0., 0., 0.28);
            shade.add_color_stop_rgba(1., 0.015, 0.02, 0.04, 0.96);
            cr.set_source(shade)?;
            cr.paint()?;
        }
        // Keep typography and circular icons uniform on both 16:9 and 16:10.
        let unit = (layout.height / 1080.).min(w / 504.);
        let title_y = y + 45. * unit;
        if card == WelcomeCard::Controller {
            self.paint_accessory(cr, rect, unit)?;
            return cr.restore();
        }
        cr.set_source_rgb(1., 1., 1.);
        paint_card_icon(cr, card, x + 19. * unit, y + 18. * unit, 34. * unit)?;
        label(cr, card.title(), (x + 58. * unit, title_y), 21. * unit, 650, WHITE, Align::Left);

        let left = x + 22. * unit;
        let bottom = y + h - 28. * unit;
        let secondary = (0.84, 0.85, 0.86);
        let line = |value: &str, baseline, size, width| {
            super::native::short_label(cr, value, (left, baseline), width, size * unit, 350);
        };
        let compact = h < layout.height * 0.20;
        match card {
            WelcomeCard::Recent if compact => {
                if let Some((name, minutes)) = &self.recent {
                    line(name, bottom - 32. * unit, 22., w - 44. * unit);
                    line(&format!("{} h {} min on Steam", minutes / 60, minutes % 60),
                        bottom, 19., w - 44. * unit);
                } else {
                    line("No recent Steam activity", bottom, 21., w - 44. * unit);
                }
            }
            WelcomeCard::Achievements if compact => {
                let earned = self.stats.unlocked;
                let total = self.stats.total;
                let counts = format!("{} / {}", achievement_count(earned), achievement_count(total));
                line(&self.title, bottom - 27. * unit, 21., w - 210. * unit);
                let green = (0.39, 0.88, 0.58);
                label(cr, &counts, (x + w - 22. * unit, bottom - 27. * unit),
                    23. * unit, 600, green, Align::Right);
                let fraction = earned.zip(total).filter(|&(_, n)| n != 0)
                    .map(|(done, n)| done as f64 / n as f64);
                paint_card_progress(cr, layout, rect, fraction, green)?;
            }
            WelcomeCard::Recent => {
                let covers = &self.covers;
                let diameter = 94. * unit;
                let pitch = 118. * unit;
                let start = x + (w - (covers.len() as f64 - 1.) * pitch) / 2.;
                let center_y = y + h * 0.46;
                for (i, path) in covers.iter().enumerate() {
                    let cx = start + i as f64 * pitch;
                    cr.save()?;
                    cr.arc(cx, center_y, diameter / 2., 0., std::f64::consts::TAU);
                    cr.clip();
                    if let Some(art) = load(path) {
                        image(cr, &art, (cx - diameter / 2., center_y - diameter / 2., diameter, diameter), true)?;
                    }
                    cr.restore()?;
                }
                if covers.is_empty() {
                    cr.set_source_rgba(1., 1., 1., 0.2);
                    let size = 90. * unit;
                    paint_card_icon(cr, card, x + (w - size) / 2., center_y - size / 2., size)?;
                } else {
                    cr.set_source_rgb(0.04, 0.95, 0.56);
                    cr.arc(x + w - 55. * unit, title_y - 7. * unit, 7. * unit, 0., std::f64::consts::TAU);
                    cr.fill()?;
                    label(cr, &covers.len().to_string(), (x + w - 24. * unit, title_y),
                        22. * unit, 650, WHITE, Align::Right);
                }
                if let Some((name, minutes)) = &self.recent {
                    line(name, bottom - 31. * unit, 21., w - 44. * unit);
                    label(cr, &format!("{} h {} min on Steam", minutes / 60, minutes % 60),
                        (left, bottom), 20. * unit, 350, secondary, Align::Left);
                } else {
                    line("No recent Steam activity", bottom, 21., w - 44. * unit);
                }
            }
            WelcomeCard::Downloads => {
                let (note, fraction) = match &self.downloads {
                    Some(stats) if stats.count > 0 => {
                        label(cr, &format!("{} pending", stats.count),
                            (x + w - 22. * unit, title_y), 19. * unit, 400, secondary, Align::Right);
                        stats.transfer_progress()
                    }
                    Some(_) => ("All downloads are up to date".into(), None),
                    None => ("Steam unavailable".into(), None),
                };
                let baseline = if fraction.is_some() { bottom - 24. * unit } else { bottom };
                line(&note, baseline, 21., w - 44. * unit);
                if fraction.is_some() {
                    paint_card_progress(cr, layout, rect, fraction, (0.54, 0.81, 1.))?;
                }
            }
            WelcomeCard::Customize => {
                line("Widgets and themes", bottom, 21., w - 44. * unit);
            }
            WelcomeCard::Achievements => self.paint_achievement_card(cr, layout, rect, load)?,
            WelcomeCard::Captures => {
                let count = self.media_count;
                let text = match count {
                    0 => "No captures yet".into(),
                    1 => "1 capture".into(),
                    _ => format!("{count} captures"),
                };
                if art.is_none() && !compact {
                    cr.set_source_rgba(1., 1., 1., 0.2);
                    let size = unit * 90.;
                    paint_card_icon(cr, card, x + (w - size) * 0.5, y + (h - size) * 0.5, size)?;
                }
                line(&text, bottom, 21., w - 44. * unit);
            }
            WelcomeCard::Library => {
                let count = self.game_count;
                let noun = if count == 1 { "game" } else { "games" };
                line(&format!("{count} {noun}"), bottom, 21., w - 44. * unit);
            }
            WelcomeCard::Controller => unreachable!(),
        }
        cr.restore()
    }

    fn paint_accessory(&self, cr: &Context, Rect(x, y, w, h): Rect, unit: f64) -> Result<(), cairo::Error> {
        use std::f64::consts::{FRAC_PI_2, TAU};
        let level = self.battery.filter(|_| self.controller);
        let cx = x + 100. * unit;
        let cy = y + h * 0.5;
        let r = 54. * unit;
        cr.set_line_width(4. * unit);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_source_rgb(0.23, 0.25, 0.27);
        cr.arc(cx, cy, r, 0., TAU);
        cr.stroke()?;
        if let Some(percent) = level {
            if percent > 30 {
                cr.set_source_rgb(0.04, 0.94, 0.59);
            } else {
                cr.set_source_rgb(1., 0.66, 0.18);
            }
            cr.arc(cx, cy, r, -FRAC_PI_2, TAU * f64::from(percent.min(100)) / 100. - FRAC_PI_2);
            cr.stroke()?;
        }
        cr.save()?;
        cr.translate(cx, cy);
        cr.scale(unit, unit);
        cr.set_source_rgb(1., 1., 1.);
        cr.move_to(-12., -9.);
        cr.curve_to(-17., -2., -21., 4., -19., -7.);
        cr.line_to(-17., -20.);
        cr.curve_to(-16., -27., -10., -27., -6., -23.);
        cr.line_to(6., -23.);
        cr.curve_to(10., -27., 16., -27., 17., -20.);
        cr.line_to(19., -7.);
        cr.curve_to(21., 4., 17., -2., 12., -9.);
        cr.close_path();
        cr.fill()?;
        cr.set_line_width(1.5);
        cr.rectangle(-9., 17., 19., 11.);
        cr.stroke()?;
        cr.rectangle(-11.5, 20., 2., 5.);
        if let Some(percent) = level {
            for i in 0..(usize::from(percent.min(100)) * 3).div_ceil(100) {
                cr.rectangle(4. - i as f64 * 5., 19., 4., 7.);
            }
        } else {
            cr.rectangle(-3., 22., 7., 1.5);
        }
        cr.fill()?;
        cr.restore()?;
        let left = x + 178. * unit;
        let status = level.map_or_else(
            || if self.controller { "Connected" } else { "Disconnected" }.to_owned(),
            |n| format!("{n}%"),
        );
        label(cr, "Controller", (left, cy - 5. * unit), 21. * unit, 650, WHITE, Align::Left);
        super::native::short_label(cr, &status, (left, cy + 25. * unit), w - 200. * unit, 20. * unit, 350);
        Ok(())
    }

    fn paint_achievement_card(
        &self,
        cr: &Context,
        layout: Layout,
        rect: Rect,
        load: impl FnOnce(&std::path::Path) -> Option<cairo::ImageSurface>,
    ) -> Result<(), cairo::Error> {
        let Rect(x, y, w, h) = rect;
        let stats = self.stats;
        let green = (0.39, 0.88, 0.58);
        let content_top = y + layout.y(105.0);
        let content_bottom = y + h - layout.y(45.0);
        let half = (content_bottom - content_top) / 2.0;
        let split = content_top + half;
        let stats_center = split + half / 2.0;
        let count_size = (half * 0.38).min(layout.y(64.0));
        let caption_size = (half * 0.19).min(layout.y(32.0));
        let count_baseline = stats_center + count_size * 0.37 - caption_size * 0.69;
        let caption_baseline = count_baseline + caption_size * 1.30;

        let logo_top = content_top;
        let logo_bottom = split - layout.y(8.0);
        let logo_center = (logo_top + logo_bottom) / 2.0;
        if let Some(logo) = self.logo.as_deref().and_then(load) {
            let (iw, ih) = (f64::from(logo.width()), f64::from(logo.height()));
            let scale = ((w - 104.0) / iw).min((logo_bottom - logo_top) / ih);
            let (width, height) = (iw * scale, ih * scale);
            image(
                cr,
                &logo,
                (
                    x + (w - width) / 2.0,
                    logo_center - height / 2.0,
                    width,
                    height,
                ),
                false,
            )?;
        } else {
            let title_size = layout.y(46.0);
            cr.save()?;
            cr.rectangle(x + 34.0, logo_top, w - 68.0, logo_bottom - logo_top);
            cr.clip();
            label(
                cr,
                &self.title,
                (x + w / 2.0, logo_center + title_size * 0.33),
                title_size,
                600,
                WHITE,
                Align::Center,
            );
            cr.restore()?;
        }

        let divider_height = count_size * 0.74 + caption_size * 1.40;
        cr.rectangle(
            x + w / 2.0 - 1.0,
            stats_center - divider_height / 2.0,
            2.0,
            divider_height,
        );
        cr.set_source_rgba(0.78, 0.82, 0.88, 0.18);
        cr.fill()?;

        for (center, value, caption, color) in [
            (x + w * 0.27, stats.unlocked, "Unlocked", green),
            (x + w * 0.73, stats.total, "Total", WHITE),
        ] {
            label(
                cr,
                &achievement_count(value),
                (center, count_baseline),
                count_size,
                700,
                color,
                Align::Center,
            );
            label(
                cr,
                caption,
                (center, caption_baseline),
                caption_size,
                500,
                (0.77, 0.80, 0.86),
                Align::Center,
            );
        }

        let progress = stats
            .unlocked
            .zip(stats.total)
            .filter(|&(_, total)| total > 0)
            .map(|(unlocked, total)| unlocked as f64 / total as f64);
        paint_card_progress(cr, layout, rect, progress, green)
    }
}

fn paint_card_progress(
    cr: &Context,
    layout: Layout,
    Rect(x, y, w, h): Rect,
    progress: Option<f64>,
    accent: (f64, f64, f64),
) -> Result<(), cairo::Error> {
    let left = x + 34.0;
    let top = y + h - layout.y(26.0);
    let width = w - 68.0;
    let height = layout.y(5.0);
    cr.rectangle(left, top, width, height);
    cr.set_source_rgb(0.23, 0.28, 0.36);
    cr.fill()?;
    if let Some(progress) = progress {
        cr.rectangle(left, top, width * progress.clamp(0.0, 1.0), height);
        cr.set_source_rgb(accent.0, accent.1, accent.2);
        cr.fill()?;
    }
    Ok(())
}
