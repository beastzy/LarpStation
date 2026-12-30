//! Console DE's compositor-owned launcher and desktop rendering.
mod audio;
mod themes;
mod control;
mod devices;
mod favorites;
mod feedback;
mod focus_sheen;
mod hubs;
mod steam_achievements;
mod steamgrid;
mod intro;
mod library;
mod library_preview;
mod launch;
mod native;
mod notifications;
mod prompts;
mod scene;
mod search_keyboard;
mod settings_icons;
mod settings_search;
mod services;
mod spotify_library;
mod status;
pub(crate) mod updates;
mod visual;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Sender},
    time::{Duration, Instant},
};

use cairo::{Context, FontSlant, FontWeight, Format, ImageSurface};
use chrono::Local;
use gio::prelude::*;
use smithay::{
    backend::renderer::{ImportAll, ImportMem, Renderer},
    input::keyboard::Keysym,
    output::Output,
    reexports::calloop::channel::{channel, Event},
};

use crate::render::CustomRenderElements;
pub use crate::recording::RecordingAction;
pub(crate) use services::VolumeKey;
use crate::{state::Backend, AnvilState};

use audio::{Audio, Cue};
use feedback::Feedback;
use control::{VignetteEdge, CONTROL};
use intro::{Intro, Phase};
use native::{load_art, IconTheme};
use scene::Scene;
use status::{CaptureNotice, Peripheral, Status};
use visual::{CarouselMotion, Layout, Particle, DESIGN_WIDTH, WELCOME_DURATION};

const WIDTH: f64 = 1280.0;
const HEIGHT: f64 = 720.0;
// Eight tiles total. Both rows end in Library and Games starts with Welcome.
const HOME_SLOTS: usize = 8;
const APP_LIMIT: usize = HOME_SLOTS - 1;
const GAME_LIMIT: usize = HOME_SLOTS - 2;
// Limit expensive full-size artwork during login, independent of carousel length.
const PRELOAD_LIMIT: usize = 7;
const SEARCH_COLUMNS: usize = 4;
const GRID_CAPACITY: usize = SEARCH_COLUMNS * 2;

fn search_cell(i: usize) -> visual::Rect {
    visual::Rect(115. + (i % SEARCH_COLUMNS) as f64 * 267., 181. + (i / SEARCH_COLUMNS) as f64 * 267., 247., 247.)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchTab { Games, Apps, Settings, Captures }

#[derive(Debug, PartialEq)]
struct SearchResult {
    title: String,
    art: Option<PathBuf>,
    category: Option<usize>,
}

fn search_tabs() -> [(SearchTab, &'static str, visual::Rect); 4] {
    [
        (SearchTab::Games, "Games", visual::Rect(106., 21., 99., 46.)),
        (SearchTab::Apps, "Apps", visual::Rect(213., 21., 82., 46.)),
        (SearchTab::Settings, "Settings", visual::Rect(305., 21., 120., 46.)),
        (SearchTab::Captures, "Captures", visual::Rect(433., 21., 136., 46.)),
    ]
}
const SCALES: [f64; 6] = [1.0, 1.25, 1.33, 1.5, 1.66, 2.0];
const MENU_SIZES: [f64; 5] = [0.7, 1.0, 1.3, 1.6, 2.0];
const MENU_WEIGHTS: [i32; 3] = [400, 600, 800];
const GPUS: [&str; 3] = ["nvidia", "amd", "off"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Games,
    Apps,
    Settings,
}

impl Page {
    fn library_title(self) -> Option<&'static str> {
        match self {
            Self::Games => Some("Game Library"),
            Self::Apps => Some("App Library"),
            Self::Settings => None,
        }
    }
}

const PAGES: [Page; 3] = [Page::Games, Page::Apps, Page::Settings];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeaderItem {
    Games,
    Apps,
    Search,
    Settings,
    Profile,
}

const HEADER: [HeaderItem; 5] = [
    HeaderItem::Games,
    HeaderItem::Apps,
    HeaderItem::Search,
    HeaderItem::Settings,
    HeaderItem::Profile,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Overlay {
    None,
    Control,
    Search,
    More,
    Hubs,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: String,
    label: String,
    image: Option<PathBuf>,
    hero: Option<PathBuf>,
    logo: Option<PathBuf>,
    description: Option<String>,
}

#[derive(Debug)]
pub enum HomeAction {
    None,
    Command {
        program: String,
        arguments: Vec<String>,
        hide_home: bool,
    },
    LaunchApp(String),
    LaunchGame {
        id: String,
        title: String,
        art: Option<PathBuf>,
    },
    CancelGame,
    InspectSteam,
    ToggleControl,
    OpenCreate,
    Capture,
    Recording(RecordingAction),
    PlayCapture(PathBuf),
    SteamPage(String),
    OpenDisplays,
    PreviewDisplay(String, smithay::output::Mode),
    FinishDisplay(bool),
    SetVrr(String, bool),
    Suspend,
    CheckUpdates,
    InstallUpdate(String),
    InstallComponent(&'static str),
    ResumeControl,
    ShowHome,
    RefreshSwitcher,
    ResumeWindow(usize),
    CloseWindow(usize),
    Resume,
    Switch,
    Scale(f64),
    Quit,
}

impl HomeAction {
    fn run(program: &str, args: &[&str]) -> Self {
        Self::Command {
            program: program.into(),
            arguments: args.iter().map(|arg| (*arg).into()).collect(),
            hide_home: false,
        }
    }
}

#[derive(Debug)]
pub struct Home {
    pub root: PathBuf,
    pub visible: bool,
    pub scale: f64,
    page: Page,
    overlay: Overlay,
    game: usize,
    app: usize,
    setting: usize,
    category: usize,
    settings_rows: [usize; SETTINGS.len()],
    settings_options: bool,
    devices: devices::Devices,
    update_screen: Option<updates::Screen>,
    scale_menu: Option<usize>,
    return_page: Page,
    return_library: bool,
    menu_size: f64,
    menu_weight: i32,
    reduced_motion: bool,
    high_contrast: bool,
    swap_confirm: bool,
    prompt_style: prompts::Style,
    do_not_disturb: bool,
    desktop_notifications: bool,
    notifications: VecDeque<notifications::Notice>,
    notification_return: usize,
    notifications_unread: bool,
    banner: Option<(String, Instant, u64)>,
    clock_text: Option<(u64, String)>,
    last_capture: Option<PathBuf>,
    gpu: usize,
    action_focus: usize,
    header_focus: Option<HeaderItem>,
    carousel_motion: Option<CarouselMotion>,
    orbit_started: Instant,
    last_frame_time: Option<Instant>,
    search: String,
    search_selection: usize,
    search_field: bool,
    search_page: SearchTab,
    saved_search: Option<String>,
    search_positions: [usize; 4],
    return_search: bool,
    search_keyboard: Option<search_keyboard::SearchKeyboard>,
    library: library::Library,
    game_catalog_requests: Option<Sender<u64>>,
    pub(crate) app_launch_generation: u64,
    more: usize,
    profile: PathBuf,
    intro: Intro,
    pub(crate) launch: Option<launch::Launch>,
    audio: Option<Audio>,
    themes: themes::Themes,
    audio_active: bool,
    cue_serial: std::cell::Cell<u64>,
    mix: [u8; 2],
    sound_profile: usize,
    status: Status,
    particles: Vec<Particle>,
    view_height: f64,
    resolution: (i32, i32),
    control: usize,
    control_power: Option<usize>,
    home_before_control: bool,
    overlay_before_control: Overlay,
    control_opened: Option<Instant>,
    control_panel: Option<control::Panel>,
    control_row: usize,
    music: control::MusicCarousel,
    pub(crate) control_game: Option<String>,
    pub(crate) control_game_surface: Option<smithay::reexports::wayland_server::protocol::wl_surface::WlSurface>,
    control_windows: Vec<control::SwitcherEntry>,
    recent_switcher: Option<control::Recent>,
    switcher_revision: u64,
    switcher_focus: control::SwitcherFocus,
    rail_motion: Option<control::RailMotion>,
    dock: [control::Control; CONTROL.len()],
    hidden_cursor: Option<usize>,
    editing_dock: Option<([control::Control; CONTROL.len()], usize)>,
    panel_opened: Option<Instant>,
    live_card: Option<control::LiveCard>,
    live_motion: Option<(Instant, [f64; 3])>,
    recording_since: Option<Instant>,
    control_parent: Option<control::Panel>,
    control_message: Option<String>,
    services: services::Snapshot,
    album_cover: Option<ImageSurface>,
    spotify_player: Option<services::spotify::Player>,
    spotify_library: spotify_library::Library,
    service_requests: Option<Sender<services::Request>>,
    pub(crate) running_games: HashSet<String>,
    favorites: favorites::Favorites,
    hubs: hubs::Hubs,
    recording_manual: bool,
    recording_replay: bool,
    share_console: bool,
    share_pending: Option<Instant>,
    share_draft: Option<bool>,
    welcome_tile: Entry,
    games: Vec<Entry>,
    apps: Vec<Entry>,
    version: u64,
    art: HashMap<PathBuf, Option<ImageSurface>>,
    media_art: VecDeque<PathBuf>,
    queued_art: HashSet<PathBuf>,
    art_requests: Option<Sender<PathBuf>>,
    art_revision: u64,
    header_art_revision: u64,
    scene: Scene,
    notice: Option<String>,
}

impl Home {
    pub fn new() -> Self {
        let mut home = Self::new_before_catalog();
        home.load_catalog();
        home
    }

    pub(crate) fn new_before_catalog() -> Self {
        let root = std::env::var_os("CONSOLE_DE_WAYLAND_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let scale = fs::read_to_string(root.join("scale"))
            .ok()
            .and_then(|value| value.trim().parse::<f64>().ok())
            .filter(|value| (1.0..=2.0).contains(value))
            .unwrap_or(1.0);
        let menu_size = read_choice(&root, "menu_font_size", &MENU_SIZES, 1.3);
        let menu_weight = read_choice(&root, "menu_font_weight", &MENU_WEIGHTS, 400);
        let gpu = fs::read_to_string(root.join("gpu"))
            .ok()
            .and_then(|text| GPUS.iter().position(|value| *value == text.trim()))
            .unwrap_or(0);
        let read_toggle = |name| fs::read_to_string(root.join(name)).is_ok_and(|value| value.trim() == "on");
        let reduced_motion = read_toggle("reduced_motion");
        let high_contrast = read_toggle("high_contrast");
        let swap_confirm = read_toggle("swap_confirm");
        let desktop_notifications = read_toggle("desktop_notifications");
        let do_not_disturb = read_toggle("do_not_disturb");
        let share_console = read_toggle("share_console");
        let sound_profile = fs::read_to_string(root.join("sound_profile")).ok()
            .and_then(|name| audio::PROFILES.iter().position(|v| *v == name.trim()))
            .unwrap_or(0);
        let mix = ["music_volume", "effects_volume"].map(|file| {
            fs::read_to_string(root.join(file)).ok()
                .and_then(|raw| raw.trim().parse::<u8>().ok())
                .filter(|level| *level <= 100).unwrap_or(100)
        });
        let mut intro = Intro::default();
        let login_choice = std::env::var_os("LARPSTATION_LOGIN_CHOICE").is_some();
        intro.done = reduced_motion || login_choice;
        intro.greeter_entrance = std::env::var_os("PS5_WC_SKIP_WELCOME").is_some();
        intro.notices = reduced_motion;
        let dock = fs::read_to_string(root.join("control_order")).ok()
            .and_then(|raw| control::parse_order(&raw)).unwrap_or(CONTROL);
        let profile = visual::profile(&root);
        let favorites = favorites::Favorites::read(&root);
        let hubs = hubs::Hubs::load(&root);
        let welcome_tile = Entry {
            id: String::new(),
            label: "Welcome Hub".into(),
            image: None,
            hero: None,
            logo: None,
            description: None,
        };
        Self {
            themes: themes::Themes::new(&root),
            root,
            visible: true,
            scale,
            page: if login_choice { Page::Settings } else { Page::Games },
            overlay: Overlay::None,
            game: 0,
            app: 0,
            setting: 0,
            category: 0,
            settings_rows: [0; SETTINGS.len()],
            settings_options: false,
            devices: Default::default(),
            update_screen: login_choice.then(updates::Screen::login_choice),
            scale_menu: None,
            return_page: Page::Games,
            return_library: false,
            menu_size,
            menu_weight,
            reduced_motion,
            high_contrast,
            swap_confirm,
            prompt_style: prompts::Style::Keyboard,
            do_not_disturb,
            desktop_notifications,
            notifications: VecDeque::new(),
            notification_return: 0,
            notifications_unread: false,
            banner: None,
            clock_text: None,
            last_capture: None,
            gpu,
            action_focus: 0,
            header_focus: None,
            carousel_motion: None,
            orbit_started: Instant::now(),
            last_frame_time: None,
            search: String::new(),
            search_selection: 0,
            search_field: false,
            search_page: SearchTab::Games,
            saved_search: None,
            search_positions: [0; 4],
            return_search: false,
            search_keyboard: None,
            library: library::Library::default(),
            game_catalog_requests: None,
            app_launch_generation: 0,
            more: 0,
            profile,
            intro,
            launch: None,
            audio: None,
            audio_active: false,
            cue_serial: Default::default(),
            sound_profile,
            mix,
            status: Status::default(),
            particles: visual::particles(),
            view_height: visual::DESIGN_HEIGHT,
            resolution: (2880, 1800),
            control: 0,
            control_power: None,
            home_before_control: false,
            overlay_before_control: Overlay::None,
            control_opened: None,
            control_panel: None,
            control_row: 0,
            music: Default::default(),
            control_game: None,
            control_game_surface: None,
            control_windows: Vec::new(),
            recent_switcher: None,
            switcher_revision: 0,
            switcher_focus: Default::default(),
            rail_motion: None,
            dock,
            editing_dock: None,
            hidden_cursor: None,
            panel_opened: None,
            live_card: None,
            live_motion: None,
            recording_since: None,
            control_parent: None,
            control_message: None,
            services: services::Snapshot::default(),
            album_cover: None,
            spotify_player: None,
            spotify_library: Default::default(),
            service_requests: None,
            running_games: HashSet::new(),
            favorites,
            hubs,
            recording_manual: false,
            recording_replay: false,
            share_console,
            share_pending: None,
            share_draft: None,
            welcome_tile,
            games: Vec::new(),
            apps: Vec::new(),
            version: 0,
            art: HashMap::new(),
            media_art: VecDeque::new(),
            queued_art: HashSet::new(),
            art_requests: None,
            art_revision: 0,
            header_art_revision: 0,
            scene: Scene::default(),
            notice: None,
        }
    }

    pub(crate) fn load_catalog(&mut self) {
        self.install_catalog(steam_games(&self.root), apps());
    }

    // SDDM leaves the same wallpaper on screen. Decode it alongside device
    // discovery, before the first scanout, without moving a live Cairo context.
    pub(crate) fn preload_wallpaper(&self) -> Option<impl FnOnce(&mut Home)> {
        let path = self.welcome_wallpaper_path()?;
        let source = path.clone();
        let decode = std::thread::Builder::new().name("login-wallpaper".into())
            .spawn(move || load_art(&source)?.take_data().ok()).ok()?;
        Some(move |home: &mut Home| {
            if let Ok(Some(data)) = decode.join() {
                home.art.insert(path, Some(data.into_inner()));
            }
        })
    }

    pub(crate) fn preload_catalog(&mut self) -> impl FnOnce(&mut Home) + 'static {
        let audio = Audio::start(&self.root, true);
        audio.profile(self.sound_profile);
        self.audio = Some(audio);
        let root = self.root.clone();
        let catalog = std::thread::Builder::new().name("home-catalog".into())
            .spawn(move || (steam_games(&root), apps()));
        move |home| match catalog.ok().and_then(|job| job.join().ok()) {
            Some((games, applications)) => home.install_catalog(games, applications),
            None => home.load_catalog(),
        }
    }

    fn install_catalog(&mut self, games: Vec<Entry>, applications: Vec<Entry>) {
        self.games = games;
        self.library.games = self.games.clone();
        sort_catalog(&mut self.library.games);
        self.library.apps = ordered(&self.root, "app_order", applications);
        self.apps = self.library.apps.clone();
        self.favorites.prioritize(Page::Games, &mut self.games);
        self.favorites.prioritize(Page::Apps, &mut self.apps);
        self.refresh_library_view();
        if self.last_frame_time.is_some() {
            self.scene.invalidate_games();
            self.scene.invalidate_apps();
            self.changed();
        }
    }

    pub(crate) fn begin_greeter_entrance(&mut self, ready_at: Instant) {
        // The first vblank callback can belong to a wallpaper frame submitted
        // before initialization finished. Use the current clock as the origin
        // so catching up to the next vblank cannot consume the entrance.
        self.intro.started = Some(ready_at);
    }

    pub fn changed(&mut self) {
        self.sync_theme(false);
        self.version = self.version.wrapping_add(1);
    }

    pub fn uses_keyboard(&self) -> bool {
        self.visible || self.overlay == Overlay::Control
    }

    pub fn show(&mut self) {
        self.reset_activities();
        self.close_devices();
        self.remember_search();
        self.reset_control();
        self.launch = None;
        self.visible = true;
        self.overlay = Overlay::None;
        self.sync_music();
        self.action_focus = 0;
        self.header_focus = None;
        self.reset_welcome_focus();
        self.scale_menu = None;
        self.notice = None;
        self.changed();
    }

    pub fn hide(&mut self) {
        self.close_devices();
        self.remember_search();
        self.reset_control();
        self.launch = None;
        self.visible = false;
        self.sync_music();
        self.overlay = Overlay::None;
        self.carousel_motion = None;
        self.changed();
    }

    fn reset_control(&mut self) {
        self.close_guide_device();
        if self.control_open() {
            self.watch_services(false);
        }
        self.cancel_dock_edit();
        self.rail_motion = None;
        self.share_draft = None;
        self.cancel_share();
        self.control_windows.clear();
        self.panel_opened = None;
        self.control_game = None;
        self.control_game_surface = None;
        self.control_opened = None;
        self.control_panel = None;
        self.control_power = None;
        self.live_card = None;
        self.live_motion = None;
        self.control_parent = None;
        self.control_message = None;
    }

    pub fn toggle_control(&mut self) -> HomeAction {
        if self.control_open() {
            self.reset_control();
            self.visible = self.home_before_control;
            self.overlay = self.overlay_before_control;
            self.sync_music();
            self.cue(Cue::ControlClose);
            self.changed();
            return if self.visible { HomeAction::None } else { HomeAction::ResumeControl };
        }
        self.home_before_control = self.visible;
        self.overlay_before_control = self.overlay;
        self.overlay = Overlay::Control;
        self.scale_menu = None;
        self.sync_music();
        self.control_opened = Some(Instant::now());
        self.watch_services(true);
        self.refresh_welcome();
        self.cue(Cue::ControlOpen);
        self.changed();
        HomeAction::None
    }

    pub fn show_error(&mut self, error: String) {
        self.cue(Cue::Error);
        self.record_notification(&error);
        self.notice = Some(error);
        self.visible = true;
        self.sync_music();
        self.changed();
    }

    pub fn refresh(&mut self) {
        self.reset_activities();
        self.refresh_libraries();
        self.scan_themes();
        self.sync_theme(true);
        self.game = self.game.min(self.games.len().min(GAME_LIMIT) + 1);
        self.app = self.app.min(self.apps.len().min(APP_LIMIT));
        self.search_selection = self
            .search_selection
            .min(self.search_indices().len().saturating_sub(1));
        self.art.clear();
        self.scene = Scene::default();
        self.art_revision = self.art_revision.wrapping_add(1);
        self.carousel_motion = None;
        self.changed();
    }

    fn entries(&self) -> &[Entry] {
        let entries = match self.results_page() {
            Page::Games => &self.games[..],
            Page::Apps => &self.apps[..],
            Page::Settings => &[],
        };
        if self.overlay == Overlay::Search {
            entries
        } else {
            let limit = if self.page == Page::Games { GAME_LIMIT } else { APP_LIMIT };
            &entries[..entries.len().min(limit)]
        }
    }

    fn carousel_count(&self) -> usize {
        self.entries().len() + usize::from(self.page == Page::Games)
    }

    fn carousel_entry(&self, index: usize) -> Option<&Entry> {
        if self.page == Page::Games {
            if index == 0 { Some(&self.welcome_tile) } else { self.entries().get(index - 1) }
        } else {
            self.entries().get(index)
        }
    }

    fn carousel_title(&self, index: usize) -> Option<&str> {
        if index == self.carousel_count() {
            return self.page.library_title();
        }
        self.carousel_entry(index).map(|entry| entry.label.as_str())
    }

    fn results_page(&self) -> Page {
        if self.overlay != Overlay::Search { return self.page; }
        match self.search_page {
            SearchTab::Games => Page::Games,
            SearchTab::Apps => Page::Apps,
            SearchTab::Captures | SearchTab::Settings => self.page,
        }
    }

    fn capture_search_path(&self) -> Option<PathBuf> {
        let index = *self.capture_results().get(self.search_selection)?;
        Some(self.hubs.media.get(index)?.path.clone())
    }

    fn capture_results(&self) -> Vec<usize> {
        let filter = gio::glib::casefold(self.search.trim());
        let words: Vec<_> = filter.split_whitespace().collect();
        self.hubs.media.iter().enumerate().filter_map(|(i, item)| {
            let kind = if item.video { "recording video" } else { "screenshot" };
            if words.is_empty() { return Some(i); }
            let title = gio::glib::casefold(&self.media_label(item));
            let filename = item.path.file_name().unwrap_or_default().to_string_lossy();
            let filename = gio::glib::casefold(&filename);
            words.iter().all(|word| kind.contains(*word) || title.contains(*word) || filename.contains(*word))
                .then_some(i)
        }).collect()
    }

    fn search_indices(&self) -> Vec<usize> {
        if self.overlay == Overlay::Search && self.search_page == SearchTab::Settings {
            return settings_search::matches(&self.search);
        }
        if self.overlay == Overlay::Search && self.search_page == SearchTab::Captures {
            return self.capture_results();
        }
        let filter = gio::glib::casefold(self.search.trim());
        let words: Vec<_> = filter.split_whitespace().collect();
        self.entries()
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                if self.overlay != Overlay::Search || words.is_empty() { return true; }
                let name = gio::glib::casefold(&entry.label);
                words.iter().all(|word| name.contains(*word))
            })
            .map(|(index, _)| index)
            .collect()
    }

    fn open_page(&mut self, page: Page) {
        self.reset_activities();
        self.close_devices();
        self.reset_welcome_focus();
        self.return_search = false;
        let from_library = std::mem::take(&mut self.library.open);
        self.overlay = Overlay::None;
        self.scale_menu = None;
        self.action_focus = 0;
        self.header_focus = None;
        self.carousel_motion = None;
        if self.page != page {
            if page == Page::Settings {
                self.return_page = self.page;
                self.return_library = from_library;
                self.category = 0;
                self.settings_options = false;
            }
            self.page = page;
            self.set_selected(0);
        } else if from_library {
            self.set_selected(0);
        }
        self.changed();
    }

    fn cycle_page(&mut self, delta: isize) {
        if self.library.open {
            self.switch_library_tab(delta);
            return;
        }
        let index = PAGES.iter().position(|page| *page == self.page).unwrap_or(0);
        self.open_page(PAGES[wrap(index, delta, PAGES.len())]);
    }

    fn enter_header(&mut self) {
        self.header_focus = Some(match self.page {
            Page::Games => HeaderItem::Games,
            Page::Apps => HeaderItem::Apps,
            Page::Settings => HeaderItem::Settings,
        });
        self.changed();
    }

    fn activate_header(&mut self, item: HeaderItem) -> HomeAction {
        self.header_focus = None;
        self.changed();
        match item {
            HeaderItem::Games => self.open_page(Page::Games),
            HeaderItem::Apps => self.open_page(Page::Apps),
            HeaderItem::Settings => self.open_page(Page::Settings),
            HeaderItem::Search => self.open_search(),
            HeaderItem::Profile => return HomeAction::ToggleControl,
        }
        HomeAction::None
    }

    fn header_page(&self) -> Page {
        if self.library.open { Page::Apps } else { self.page }
    }

    fn press_header(&mut self, item: HeaderItem, sym: Keysym) -> HomeAction {
        match sym {
            Keysym::Left | Keysym::Right => {
                let headers = if self.library.open { &HEADER[2..] } else { &HEADER[..] };
                let index = headers
                    .iter()
                    .position(|candidate| *candidate == item)
                    .unwrap_or(0);
                let delta = if sym == Keysym::Left { -1 } else { 1 };
                self.header_focus = Some(headers[bounded(index, delta, headers.len())]);
            }
            Keysym::Down | Keysym::Escape => self.header_focus = None,
            Keysym::Return | Keysym::KP_Enter | Keysym::space => return self.activate_header(item),
            _ => return HomeAction::None,
        }
        self.changed();
        HomeAction::None
    }

    fn leave_settings(&mut self) {
        self.return_search = false;
        self.page = self.return_page;
        self.library.open = std::mem::take(&mut self.return_library);
        self.header_focus = None;
        self.refresh_library_view();
        self.changed();
    }

    fn open_search(&mut self) {
        if self.page == Page::Settings { self.leave_settings(); }
        if let Some(query) = self.saved_search.take() {
            self.search = query;
        } else {
            self.search_page = if self.page == Page::Apps { SearchTab::Apps } else { SearchTab::Games };
            self.search.clear();
        }
        self.overlay = Overlay::Search;
        self.search_keyboard = None;
        self.header_focus = None;
        self.carousel_motion = None;
        self.notice = None;
        self.restore_search_position();
    }

    fn open_library_search(&mut self) {
        // A library shortcut always starts in its own catalog, even after a capture search.
        self.saved_search = None;
        self.action_focus = 0;
        self.open_search();
        self.search_field = true;
    }

    fn restore_search_position(&mut self) {
        let count = self.search_indices().len();
        self.search_selection = self.search_positions[self.search_page as usize].min(count.saturating_sub(1));
        self.search_field = self.search_keyboard.is_some() || count == 0;
        self.changed();
    }

    fn switch_search_tab(&mut self, page: SearchTab) {
        self.search_positions[self.search_page as usize] = self.search_selection;
        self.search_page = page;
        self.restore_search_position();
    }

    fn query_changed(&mut self) {
        self.search_positions = [0; 4];
        self.search_selection = 0;
        self.changed();
    }

    fn remember_search(&mut self) {
        if self.overlay == Overlay::Search {
            self.search_positions[self.search_page as usize] = self.search_selection;
            self.saved_search = Some(std::mem::take(&mut self.search));
            self.search_keyboard = None;
        }
    }

    fn close_overlay(&mut self) {
        self.reset_activities();
        self.remember_search();
        self.overlay = Overlay::None;
        self.action_focus = 0;
        self.set_selected(self.selected().min(self.carousel_count()));
        self.changed();
    }

    fn action_menu(&mut self) {
        if self.favorite_entry().is_some() {
            self.themes.reset_menu();
            self.more = 0;
            self.overlay = Overlay::More;
            self.changed();
        }
    }

    pub(crate) fn restore_screenshot(&mut self, path: PathBuf) {
        self.last_capture = Some(path);
        self.scene.invalidate_welcome_cards();
        self.changed();
    }

    pub(crate) fn capture_complete(&mut self, result: Result<PathBuf, String>) {
        match result {
            Ok(path) => {
                self.restore_screenshot(path.clone());
                self.cue(Cue::Screenshot);
                self.status.show_capture(CaptureNotice::ScreenshotSaved);
                self.record_capture("Screenshot saved", path);
            }
            Err(error) => {
                self.cue(Cue::ErrorToast);
                self.status.show_capture(CaptureNotice::ScreenshotFailed);
                self.record_notification(&format!("Could not save screenshot: {error}"));
            }
        }
    }

    fn persist_setting(&mut self, file: &str, value: &str) {
        if let Err(error) = fs::write(self.root.join(file), value) {
            self.show_error(format!("Could not save {file}: {error}"));
        }
        self.changed();
    }

    fn persist_toggle(&mut self, file: &str, enable: bool) {
        let serial = self.cue_serial.get();
        self.persist_setting(file, if enable { "on" } else { "off" });
        if self.cue_serial.get() == serial { self.cue(Cue::switch(enable)); }
    }

    fn activate_setting(&mut self, direction: isize) -> HomeAction {
        match (self.category, self.setting) {
            (0, 0) => {
                let nearest = SCALES
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| (*a - self.scale).abs().total_cmp(&(*b - self.scale).abs()))
                    .map_or(0, |(index, _)| index);
                self.scale_menu = Some(nearest);
            }
            (0, 1) => {
                self.gpu = wrap(self.gpu, direction, GPUS.len());
                self.persist_setting("gpu", GPUS[self.gpu]);
            }
            (0, 2) => {
                self.menu_size = next_choice(MENU_SIZES, self.menu_size, direction);
                self.persist_setting("menu_font_size", &self.menu_size.to_string());
            }
            (0, 3) => {
                self.menu_weight = next_choice(MENU_WEIGHTS, self.menu_weight, direction);
                self.persist_setting("menu_font_weight", &self.menu_weight.to_string());
            }
            (1, 0) => return HomeAction::Quit,
            (1, 1) => return HomeAction::run("systemctl", &["poweroff"]),
            (1, 2) => {
                return HomeAction::Command {
                    program: "foot".into(),
                    arguments: vec![],
                    hide_home: true,
                }
            }
            (1, 3) => return HomeAction::Suspend,
            (1, 4) => {
                self.update_screen = Some(updates::Screen::Checking(self.version));
                self.changed();
                return HomeAction::CheckUpdates;
            }
            (0, 4) => return HomeAction::OpenDisplays,
            (7, 0) => {
                self.do_not_disturb = !self.do_not_disturb;
                self.banner = None;
                self.persist_toggle("do_not_disturb", self.do_not_disturb);
            }
            (7, 1) => {
                self.desktop_notifications = !self.desktop_notifications;
                self.persist_toggle("desktop_notifications", self.desktop_notifications);
            }
            (6, 5) => {
                self.sound_profile = wrap(self.sound_profile, direction, audio::PROFILES.len());
                self.persist_setting("sound_profile", audio::PROFILES[self.sound_profile]);
                if let Some(audio) = &self.audio { audio.profile(self.sound_profile); }
                self.cue(Cue::Move);
            }
            (6, 2) => self.open_theme_settings(),
            (6, index @ 0..=1) => {
                let level = (self.mix[index] as isize + direction * 5).clamp(0, 100) as u8;
                if level != self.mix[index] {
                    self.mix[index] = level;
                    self.sync_music();
                    self.persist_setting(["music_volume", "effects_volume"][index], &level.to_string());
                    self.cue(Cue::Slider);
                } else {
                    return HomeAction::None;
                }
            }
            (5, 0) => {
                self.open_welcome_hub();
                self.press_welcome(Keysym::Down);
            }
            (8, 0) => self.open_controller_test(),
            (8, 1) => self.open_wifi(),
            (8, 2) => self.open_device_panel(devices::Kind::Bluetooth),
            (6, 3) => self.open_device_panel(devices::Kind::Sound(services::Audio::Output)),
            (6, 4) => self.open_device_panel(devices::Kind::Sound(services::Audio::Input)),
            (1, 5) => self.open_device_panel(devices::Kind::Storage),
            (5, 1) => self.customize_welcome(),
            (5, 2) => self.open_collections(),
            (5, 3) => self.open_gallery(),
            (4, 0) => {
                self.reduced_motion = !self.reduced_motion;
                self.carousel_motion = None;
                self.library.entered = None;
                self.library.stop_scroll();
                self.persist_toggle("reduced_motion", self.reduced_motion);
            }
            (4, 1) => {
                self.high_contrast = !self.high_contrast;
                self.library.revision = self.library.revision.wrapping_add(1);
                self.persist_toggle("high_contrast", self.high_contrast);
            }
            (4, 2) => {
                self.swap_confirm = !self.swap_confirm;
                self.persist_toggle("swap_confirm", self.swap_confirm);
            }
            _ => (),
        }
        self.changed();
        HomeAction::None
    }

    fn choose_scale(&mut self, index: usize) -> HomeAction {
        self.scale_menu = None;
        let nearest = SCALES[index];
        if (self.scale - nearest).abs() > 0.011 {
            self.scale = nearest;
        }
        self.changed();
        HomeAction::Scale(self.scale)
    }

    fn setting_value(&self, index: usize) -> String {
        match (self.category, index) {
            (0, 0) => format!("{:.0} %", self.scale * 100.0),
            (0, 1) => GPUS[self.gpu].to_uppercase(),
            (0, 2) => format!("{:.1}x", self.menu_size),
            (0, 3) => self.menu_weight.to_string(),
            (0, 4) => "Configure".into(),
            (0, 5) => "SDR rendering".into(),
            (2, 0) => "Wayland · Smithay 0.7".into(),
            (2, 1) => option_env!("CONSOLE_DE_BUILD").unwrap_or("Local build").into(),
            (2, 2) => format!("{}×{}", self.resolution.0, self.resolution.1),
            (3, 0) => fs::read_to_string("/proc/loadavg")
                .ok()
                .and_then(|data| data.split_whitespace().next().map(str::to_owned))
                .unwrap_or_default(),
            (3, 1) => system_memory().unwrap_or_default(),
            (3, 2) => fs::read_to_string("/proc/self/status")
                .ok()
                .and_then(|data| {
                    data.lines()
                        .find_map(|row| row.strip_prefix("VmRSS:").map(|s| s.trim().to_owned()))
                })
                .unwrap_or_default(),
            (8, 0) => self.controller_summary(),
            (8, 1) => "Browse Networks".into(),
            (8, 2) => "Manage".into(),
            (6, 3 | 4) => "Choose Device".into(),
            (6, 5) => audio::PROFILES[self.sound_profile].into(),
            (1, 5) => "View Usage".into(),
            (7, 0) => if self.do_not_disturb { "On" } else { "Off" }.into(),
            (7, 1) => if self.desktop_notifications { "On" } else { "Off" }.into(),
            (6, 2) => self.themes.setting_value().into(),
            (6, 0..=1) => format!("{} %", self.mix[index]),
            (3, 3) => std::process::id().to_string(),
            (4, 0) => if self.reduced_motion { "On" } else { "Off" }.into(),
            (4, 1) => if self.high_contrast { "On" } else { "Off" }.into(),
            (4, 2) => if self.swap_confirm { "East / Circle" } else { "South / Cross" }.into(),
            _ => String::new(),
        }
    }

    fn selected(&self) -> usize {
        if self.overlay == Overlay::Search {
            return self.search_selection;
        }
        match self.page {
            Page::Games => self.game,
            Page::Apps => self.app,
            Page::Settings => self.setting,
        }
    }

    fn set_selected(&mut self, index: usize) {
        if self.overlay == Overlay::Search {
            self.search_selection = index;
            return;
        }
        match self.page {
            Page::Games => self.game = index,
            Page::Apps => self.app = index,
            Page::Settings => self.setting = index,
        }
    }

    fn select_tile(&mut self, index: usize, now: Instant) {
        let selected = self.selected();
        if index == selected {
            return;
        }
        self.reset_activities();
        let sample = self.last_frame_time.map_or(now, |last| last.max(now));
        let mut previous = self.carousel_pose(sample);
        if let Some(time) = self.intro_at(sample).and_then(|phase| phase.entrance) {
            previous = previous.entering(time);
        }
        self.carousel_motion = Some(CarouselMotion::new(
            previous,
            index,
            sample,
            self.carousel_motion.as_ref(),
            self.reduced_motion,
        ));
        self.set_selected(index);
        self.reset_welcome_focus();
        if self.welcome_selected() { self.refresh_welcome(); }
        self.notice = None;
        self.changed();
    }

    fn step(&mut self, amount: isize) {
        if self.overlay == Overlay::Search {
            let count = self.search_indices().len();
            let current = self.selected();
            let col = current % SEARCH_COLUMNS;
            if (amount == -1 && col == 0) || (amount == 1 && col + 1 == SEARCH_COLUMNS)
                || (amount > 1 && current - col + SEARCH_COLUMNS >= count) {
                return;
            }
            self.set_selected(bounded(current, amount, count));
        } else {
            let next = bounded(self.selected(), amount, self.carousel_count() + 1);
            self.select_tile(next, Instant::now());
            return;
        }
        self.notice = None;
        self.changed();
    }

    fn setting_help(&self) -> &'static str {
        match (self.category, self.settings_options.then_some(self.setting)) {
            (0, Some(0)) => "Choose the display scale for this session.",
            (0, Some(1)) => "Choose the preferred graphics processor for games.",
            (0, Some(2 | 3)) => "Use Left and Right to adjust the Home menu text.",
            (0, Some(4)) => "Unconfirmed display modes revert automatically after 15 seconds.",
            (0, Some(5)) => "This compositor currently outputs standard dynamic range video.",
            (0, _) => "Adjust scaling, menu text, resolution and refresh rate.",
            (1, Some(0)) => "End this session and return to the login screen.",
            (1, Some(1)) => "Shut down the computer. Save your work first.",
            (1, Some(2)) => "Open a terminal in this Wayland session.",
            (1, Some(3)) => "Put the computer to sleep and keep this session open.",
            (1, Some(4)) => "Check the installed branch for updates and review before installing.",
            (1, Some(5)) => "Review Steam libraries, captures and local disk usage.",
            (1, _) => "Manage power, end this session or check for updates.",
            (2, _) => "View the compositor version, build and active resolution.",
            (3, _) => "View current system load and compositor memory usage.",
            (4, Some(0)) => "Reduce movement during navigation and screen transitions.",
            (4, Some(1)) => "Increase contrast for text and focus outlines.",
            (4, Some(2)) => "Swap Confirm and Back on the controller.",
            (4, _) => "Adjust movement, contrast and controller buttons.",
            (5, Some(1)) => "Choose which cards appear on your Welcome Hub.",
            (5, Some(3)) => "Browse saved screenshots and recordings by game.",
            (5, _) => "Customize your Welcome Hub and browse collections and captures.",
            (6, Some(5)) => "Use Left and Right to preview a navigation sound profile.",
            (6, Some(2)) => "Choose music for games on the Home carousel.",
            (6, Some(3)) => "Choose the default speakers or headset for this session.",
            (6, Some(4)) => "Choose the default microphone. This leaves its mute state unchanged.",
            (6, _) => "Use Left and Right to change Home audio without changing game volume.",
            (7, Some(0)) => "Silence notification banners while keeping notification history.",
            (7, _) => "Choose which alerts appear during your session.",
            (8, Some(0)) => "Check the D-pad, face buttons, triggers, stick clicks and shoulder buttons.",
            (8, Some(1)) => "Find and connect to nearby Wi-Fi networks using NetworkManager.",
            (8, Some(2)) => "Find, pair or reconnect Bluetooth controllers and headsets.",
            (8, _) => "Test controls, manage Bluetooth accessories and connect to Wi-Fi.",
            _ => "",
        }
    }

    fn select_category(&mut self, category: usize) {
        self.settings_rows[self.category] = self.setting;
        self.category = category;
        self.setting = self.settings_rows[category];
        self.settings_options = false;
    }

    fn press_settings(&mut self, sym: Keysym) -> HomeAction {
        match sym {
            Keysym::Up
                if (self.settings_options && self.setting == 0)
                    || (!self.settings_options && self.category == 0) =>
            {
                self.enter_header()
            }
            Keysym::Up | Keysym::Down => {
                let direction = if sym == Keysym::Up { -1 } else { 1 };
                if self.settings_options {
                    self.setting = bounded(self.setting, direction, SETTINGS[self.category].1.len());
                } else {
                    self.select_category(bounded(self.category, direction, SETTINGS.len()));
                }
            }
            Keysym::Left
                if self.settings_options
                    && (matches!(self.category, 4 | 7) || (self.category == 6 && matches!(self.setting, 0 | 1 | 5))
                        || (self.category == 0 && (1..=3).contains(&self.setting))) =>
            {
                return self.activate_setting(-1)
            }
            Keysym::Left => self.settings_options = false,
            Keysym::Right
                if self.settings_options
                    && (matches!(self.category, 4 | 6 | 7) || (self.category == 0 && self.setting <= 3)) =>
            {
                return self.activate_setting(1)
            }
            Keysym::Right => self.settings_options = true,
            Keysym::Return | Keysym::KP_Enter | Keysym::space if self.settings_options => {
                return self.activate_setting(1)
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space => self.settings_options = true,
            Keysym::Escape if self.return_search => {
                self.leave_settings();
                self.open_search();
                return HomeAction::None;
            }
            Keysym::Escape if self.settings_options => self.settings_options = false,
            Keysym::Escape => self.leave_settings(),
            _ => (),
        }
        self.changed();
        HomeAction::None
    }

    fn cue(&self, cue: Cue) {
        if self.audio_active {
            if let Some(audio) = &self.audio {
                self.cue_serial.set(self.cue_serial.get().wrapping_add(1));
                audio.cue(cue);
            }
        }
    }

    fn external_music(&self) -> bool {
        self.spotify_player.is_some_and(|player| player.playing)
            || self.control_open() && self.services.media.as_ref().is_some_and(|m| m.playing)
    }

    fn sync_music(&mut self) {
        self.sync_theme(false);
        if let Some(audio) = &self.audio {
            let factor = if self.external_music() || !self.audio_active || !self.visible || self.launch.is_some() {
                0.0
            } else if self.control_open() {
                0.45
            } else {
                1.0
            };
            let effects = if self.audio_active { f32::from(self.mix[1]) / 100. } else { 0.0 };
            audio.mix(factor * f32::from(self.mix[0]) / 100., effects);
        }
    }

    pub(crate) fn set_audio_active(&mut self, active: bool) {
        if !active && self.audio_active {
            self.intro.audio_deadline = None;
            if let Some(audio) = &self.audio { audio.cancel_entrance(); }
        }
        self.audio_active = active;
        self.sync_music();
    }

    pub(crate) fn output_volume_key(&self, key: VolumeKey) {
        if let Some(worker) = &self.service_requests {
            let _ = worker.send(services::Request::OutputKey(key));
        }
    }

    fn show_peripherals(&mut self, kind: Peripheral, now: Instant) {
        // The sign-in status and its cue are part of Home's entrance.
        if self.do_not_disturb && kind != Peripheral::Login {
            return;
        }
        // Device discovery may complete in several passes. Update the existing
        // login chips through status.revision without restarting their sound or fade.
        if !self.intro.done && kind != Peripheral::Login && self.status.login_visible(now) {
            return;
        }
        self.status.show(kind, now);
        self.cue(Cue::Peripherals);
    }

    pub(crate) fn update_controller(&mut self, count: usize, battery: Option<u8>) {
        self.update_device_count(count, battery);
        let connected = count > 0;
        if self.status.controller == connected && self.status.battery == battery {
            return;
        }
        let just_connected = connected && !self.status.controller;
        let disconnected = !connected && self.status.controller;
        let low = connected && battery.is_some_and(|n| n <= 15)
            && self.status.battery.is_some_and(|n| n > 15);
        self.status.controller = connected;
        self.status.battery = battery;
        self.scene.invalidate_welcome_cards();
        self.status.revision = self.status.revision.wrapping_add(1);
        if disconnected { self.cancel_share(); }
        if disconnected && self.intro.notices {
            let message = if self.visible { "Controller disconnected" } else {
                "Controller disconnected · Home opens Control Center"
            };
            self.notify(message, Cue::Notification);
        } else if low && self.intro.notices {
            self.notify("Controller battery low", Cue::Notification);
        } else if just_connected && self.intro.notices {
            self.record_notification("Controller connected");
            self.show_peripherals(Peripheral::Controller, Instant::now());
        }
    }

    fn update_microphone(&mut self, enabled: bool) {
        let previous = self.status.mic.replace(enabled);
        if previous != Some(enabled) {
            self.status.revision = self.status.revision.wrapping_add(1);
            if previous.is_some() && self.intro.notices {
                self.record_notification(if enabled { "Microphone on" } else { "Microphone muted" });
                self.show_peripherals(Peripheral::Microphone, Instant::now());
            }
        }
    }

    fn intro_at(&self, now: Instant) -> Option<Phase> {
        self.intro.phase(now)
    }

    pub(crate) fn greeter_entrance_active(&self) -> bool {
        self.intro.greeter_entrance && !self.intro.done
    }

    fn advance_intro(&mut self, now: Instant) {
        if self.intro.done {
            if !self.intro.notices {
                self.intro.notices = true;
                self.show_peripherals(Peripheral::Login, now);
            }
            return;
        }
        if self.intro.audio_deadline.is_some() {
            let opened = self.audio.as_ref().and_then(|audio| audio.opened.get()).copied();
            if !self.intro.align_audio(now, opened) {
                return;
            }
        }
        let start = *self.intro.started.get_or_insert(now);
        let elapsed = self.intro.elapsed(now).unwrap_or_default();
        if !self.intro.home_cue && elapsed >= self.intro.entrance_start() {
            self.intro.home_cue = true;
            if let Some(audio) = self.audio.as_ref().filter(|_| self.audio_active) {
                // The first presented frame can be late. Keep the sound on the
                // same timeline instead of replaying its attack over the popup.
                audio.cue_at(Cue::Home, start + Duration::from_secs_f64(self.intro.entrance_start()));
            }
        }
        let ready = self.status.mic.is_some() || self.status.controller;
        if !self.intro.notices && elapsed >= self.intro.notices_start(ready) {
            self.intro.notices = true;
            self.show_peripherals(Peripheral::Login, now);
        }
        self.intro.done = elapsed >= self.intro.end();
    }

    fn finish_intro(&mut self) {
        if self.intro.done {
            return;
        }
        self.intro.audio_deadline = None;
        // An interrupted entrance must not replay pending chimes over input.
        if let Some(audio) = &self.audio {
            audio.cancel_entrance();
        }
        self.intro.home_cue = true;
        self.intro.notices = true;
        self.intro.done = true;
        self.changed();
    }

    pub(crate) fn observe_render_time(&mut self, work: Duration, period: Duration) {
        if self.visible && self.overlay == Overlay::None {
            self.intro.observe_welcome_render(Instant::now(), work, period);
        }
    }

    pub(crate) fn animating(&self) -> bool {
        let now = Instant::now();
        self.launch_is_animating(now)
            || (!self.reduced_motion && self.banner_alpha(now).is_some_and(|alpha| alpha < 1.))
            || (!self.reduced_motion && self.status.capture_at(now).is_some_and(|(_, alpha)| alpha < 1.0))
            || (!self.reduced_motion && self.status.volume_at(now).is_some_and(|(_, alpha)| alpha < 1.0))
            || (self.overlay == Overlay::Hubs && self.hub_progress(now) < 1.0)
            || (self.control_open() && (self.control_progress(now) < 1.0 || self.panel_progress(now) < 1.0 || self.live_moving(now) || self.rail_moving(now)))
            || (self.scene.border_animating && (self.visible || self.control_open()))
            || self.focus_sheen_phase(now).is_some()
            || (self.visible
                && (!self.intro.done
                    || self.status.moving(now)
                    || self.update_sheen_progress().is_some()
                    || self.welcome_panning(now)
                    || self.activity_moving(now)
                    || self.library_animating(now)
                    || self.carousel_orbit(now).is_some()
                    || self
                        .carousel_motion
                        .as_ref()
                        .is_some_and(|motion| motion.active(now))))
    }

    fn input_ready(&mut self, skip: bool, now: Instant) -> bool {
        if self.intro.done {
            return true;
        }
        if !self.intro.greeter_entrance
            && self.intro.elapsed(now).is_none_or(|elapsed| elapsed < WELCOME_DURATION)
        {
            if skip {
                self.finish_intro();
            }
            return false;
        }
        true
    }

    pub(crate) fn press_gamepad(&mut self, sym: Keysym) -> HomeAction {
        if self.test_button(sym) { return HomeAction::None; }
        let sym = if self.swap_confirm {
            match sym {
                Keysym::Return => Keysym::Escape,
                Keysym::Escape => Keysym::Return,
                _ => sym,
            }
        } else {
            sym
        };
        self.press_from(sym, true)
    }

    pub fn press(&mut self, sym: Keysym) -> HomeAction {
        self.set_prompt_style(prompts::Style::Keyboard);
        self.press_from(sym, false)
    }

    fn press_from(&mut self, sym: Keysym, controller: bool) -> HomeAction {
        if self.launch.is_some() {
            return self.launch_key(sym, Instant::now());
        }
        let now = Instant::now();
        if !self.input_ready(sym == Keysym::Escape, now) {
            return HomeAction::None;
        }
        let previous = Feedback::read(self);
        let action = if controller && self.press_devices(sym, true) {
            HomeAction::None
        } else if let Some(action) = controller.then(|| self.press_update_password(sym, true)).flatten() {
            action
        } else {
            self.press_inner(sym)
        };
        if previous.version != self.version {
            if self.intro.first_direction.is_none() && previous.overlay == Overlay::None
                && matches!(sym, Keysym::Left | Keysym::Right | Keysym::Up | Keysym::Down)
            {
                self.intro.first_direction = Some(now);
                tracing::info!(since_intro_ms = self.intro.started.map(|start|
                    now.saturating_duration_since(start).as_millis()), "Home accepted first direction");
            }
            self.finish_intro();
        }
        // Space is normally a confirmation, but it can also be a password character.
        let private_space = !controller && sym == Keysym::space && self.password_keyboard_open();
        if !private_space {
            previous.play(self, &action, Feedback::key(sym));
        }
        action
    }

    fn press_inner(&mut self, sym: Keysym) -> HomeAction {
        if self.wake_welcome() { return HomeAction::None; }
        if self.overlay == Overlay::None && self.welcome_selected() && self.hubs.welcome_focus.is_some() {
            if let Some(action) = self.press_welcome(sym) { return action; }
        }
        if self.press_devices(sym, false) { return HomeAction::None; }
        if self.update_screen_visible() {
            return self.press_update(sym);
        }
        if self.overlay == Overlay::Hubs {
            return self.press_hubs(sym);
        }
        if self.overlay == Overlay::Control {
            return self.press_control(sym);
        }
        if let Some(selected) = self.scale_menu {
            self.scale_menu = match sym {
                Keysym::Escape => None,
                Keysym::Up | Keysym::Left => Some(wrap(selected, -1, SCALES.len())),
                Keysym::Down | Keysym::Right => Some(wrap(selected, 1, SCALES.len())),
                Keysym::Return | Keysym::KP_Enter | Keysym::space => return self.choose_scale(selected),
                _ => Some(selected),
            };
            self.changed();
            return HomeAction::None;
        }
        if self.theme_menu_open() {
            self.press_theme(sym);
            return HomeAction::None;
        }
        if self.overlay == Overlay::More {
            match sym {
                Keysym::Escape => self.close_overlay(),
                Keysym::Up | Keysym::Down => {
                    let delta = if sym == Keysym::Up { -1 } else { 1 };
                    self.more = bounded(self.more, delta, self.more_labels().len());
                    self.changed();
                }
                Keysym::Return | Keysym::KP_Enter | Keysym::space => return self.activate_more(),
                _ => (),
            }
            return HomeAction::None;
        }
        if self.overlay == Overlay::Search {
            if let Some(action) = self.press_search_keyboard(sym) {
                return action;
            }
            if matches!(sym, Keysym::Tab | Keysym::ISO_Left_Tab) {
                let tabs = search_tabs();
                let pos = tabs.iter().position(|t| t.0 == self.search_page).unwrap_or(0);
                let delta = if sym == Keysym::Tab { 1 } else { -1 };
                self.switch_search_tab(tabs[wrap(pos, delta, tabs.len())].0);
                return HomeAction::None;
            }
            if matches!(sym, Keysym::F8 | Keysym::Delete) {
                self.search.clear();
                self.query_changed();
                return HomeAction::None;
            }
            let field = self.search_field;
            if sym == Keysym::Menu || (matches!(sym, Keysym::Return | Keysym::KP_Enter)
                && (field || self.search_indices().is_empty()))
            {
                self.open_search_keyboard();
                return HomeAction::None;
            }
            if sym == Keysym::Up && self.search_selection < SEARCH_COLUMNS {
                self.search_field = true;
                self.changed();
                return HomeAction::None;
            }
            if field && matches!(sym, Keysym::Down | Keysym::Left | Keysym::Right | Keysym::Up) {
                if sym == Keysym::Down && !self.search_indices().is_empty() {
                    self.search_field = false;
                    self.changed();
                }
                return HomeAction::None;
            }
            let edit = match sym {
                Keysym::BackSpace => self.search.pop().is_some(),
                _ => sym.key_char().filter(|ch| !ch.is_control()).is_some_and(|ch| {
                    if self.search.chars().count() < 48 {
                        self.search.push(ch);
                    } else {
                        self.cue(Cue::InvalidText);
                    }
                    true
                }),
            };
            if edit {
                self.query_changed();
                return HomeAction::None;
            }
        }
        if self.overlay == Overlay::None {
            if let Some(delta) = match sym {
                Keysym::Tab => Some(1),
                Keysym::ISO_Left_Tab => Some(-1),
                _ => None,
            } {
                self.cycle_page(delta);
                return HomeAction::None;
            }
        }
        if self.overlay == Overlay::None {
            match sym {
                Keysym::F5 => {
                    self.refresh();
                    return HomeAction::None;
                }
                Keysym::F2 => {
                    self.open_page(Page::Settings);
                    return HomeAction::None;
                }
                Keysym::F1 => return HomeAction::ToggleControl,
                Keysym::F3 => {
                    self.open_search();
                    return HomeAction::None;
                }
                _ => (),
            }
            if self.library.open {
                match sym {
                    Keysym::c if self.page == Page::Games => {
                        self.open_collections();
                        return HomeAction::None;
                    }
                    Keysym::h if self.page == Page::Games => {
                        self.open_game_hub();
                        return HomeAction::None;
                    }
                    Keysym::g => {
                        self.open_gallery();
                        return HomeAction::None;
                    }
                    _ => return self.press_library(sym),
                }
            }
            if let Some(item) = self.header_focus {
                return self.press_header(item, sym);
            }
            if self.page == Page::Settings {
                return self.press_settings(sym);
            }
        }
        if self.overlay == Overlay::None {
            if let Some(action) = self.press_activities(sym) { return action; }
        }
        if self.hubs.welcome_focus.is_none() {
            if let Some(action) = self.press_welcome(sym) { return action; }
        }
        match sym {
            Keysym::Escape => {
                if self.overlay != Overlay::None {
                    self.close_overlay();
                } else if self.library_tile_selected() && self.action_focus > 0 {
                    self.action_focus = 0;
                    self.changed();
                } else {
                    self.hide();
                    return HomeAction::Resume;
                }
            }
            Keysym::F5 => self.refresh(),
            Keysym::F1 => return HomeAction::ToggleControl,
            Keysym::l if self.overlay == Overlay::None => self.open_library(),
            Keysym::c if self.overlay == Overlay::None && self.page == Page::Games => {
                self.open_collections()
            }
            Keysym::w if self.overlay == Overlay::None => self.open_welcome_hub(),
            Keysym::g if self.overlay == Overlay::None => self.open_gallery(),
            Keysym::h if self.overlay == Overlay::None && self.page == Page::Games => {
                self.open_game_hub()
            }
            Keysym::Menu if self.overlay == Overlay::None => self.action_menu(),
            Keysym::Down if self.overlay == Overlay::None => {
                if self.action_focus == 0 && !self.welcome_selected() {
                    self.action_focus = 1;
                    self.changed();
                }
            }
            Keysym::Up if self.overlay == Overlay::None => {
                if self.action_focus > 0 {
                    self.action_focus -= 1;
                    self.changed();
                } else {
                    self.enter_header();
                }
            }
            Keysym::Left if self.overlay == Overlay::None && self.action_focus > 0 => {
                self.action_focus -= 1;
                self.changed();
            }
            Keysym::Right if self.overlay == Overlay::None && self.action_focus > 0 => {
                self.action_focus = if self.action_focus == 1 { 2 } else { 0 };
                self.changed();
            }
            Keysym::Left => self.step(-1),
            Keysym::Right => self.step(1),
            Keysym::Up => self.step(if self.overlay == Overlay::Search {
                -(SEARCH_COLUMNS as isize)
            } else {
                -1
            }),
            Keysym::Down => self.step(if self.overlay == Overlay::Search {
                SEARCH_COLUMNS as isize
            } else {
                1
            }),
            Keysym::Return | Keysym::KP_Enter | Keysym::space
                if self.action_focus == 2 && self.overlay == Overlay::None =>
            {
                if self.library_tile_selected() {
                    self.open_library_search();
                } else {
                    self.action_menu();
                }
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space => return self.activate(),
            _ => {}
        }
        HomeAction::None
    }

    pub fn click(&mut self, x: f64, y: f64) -> HomeAction {
        if self.launch.is_some() {
            return HomeAction::None;
        }
        let now = Instant::now();
        if !self.input_ready(false, now) {
            return HomeAction::None;
        }
        let previous = Feedback::read(self);
        let action = self.click_inner(x, y, now);
        if previous.version != self.version {
            self.finish_intro();
        }
        previous.play(self, &action, Some(Cue::Select));
        action
    }

    fn click_inner(&mut self, x: f64, y: f64, now: Instant) -> HomeAction {
        if self.wake_welcome() { return HomeAction::None; }
        if self.click_devices(x, y) { return HomeAction::None; }
        if self.update_screen_visible() {
            return self.click_update(x, y);
        }
        if self.overlay == Overlay::Hubs {
            let (x, y) = Layout { height: self.view_height }.content_point(x, y);
            return self.click_hubs(x, y);
        }
        let entrance = self.intro_at(now).and_then(|phase| phase.entrance);
        if self.overlay == Overlay::Control {
            let layout = Layout {
                height: self.view_height,
            };
            return self.click_control(layout, x * DESIGN_WIDTH, y * layout.height);
        }
        if self.overlay == Overlay::Search {
            let (x, y) = Layout { height: self.view_height }.content_point(x, y);
            for (page, _, rect) in search_tabs() {
                if rect.contains(x, y) {
                    self.switch_search_tab(page);
                    return HomeAction::None;
                }
            }
            if visual::Rect(1000., 75., 82., 54.).contains(x, y) && !self.search.is_empty() {
                self.search.clear();
                self.search_keyboard = self.search_keyboard.map(|_| Default::default());
                self.query_changed();
                return HomeAction::None;
            }
            if self.click_search_keyboard(x, y) {
                return HomeAction::None;
            }
            let first = self.selected() / GRID_CAPACITY * GRID_CAPACITY;
            if let Some(i) = (0..GRID_CAPACITY).find(|&i| self.result_rect(i).contains(x, y)) {
                if first + i < self.search_indices().len() {
                    self.search_keyboard = None;
                    self.search_field = false;
                    self.set_selected(first + i);
                    return self.activate();
                }
            }
            return HomeAction::None;
        }
        if self.theme_menu_open() {
            self.click_theme(x, y);
            return HomeAction::None;
        }
        if self.overlay == Overlay::More {
            let (x, y) = (x * WIDTH, y * HEIGHT);
            let bottom = 346.0 + self.more_labels().len() as f64 * 58.0;
            if (414.0..866.0).contains(&x) && (346.0..bottom).contains(&y) {
                self.more = ((y - 346.0) / 58.0) as usize;
                return self.activate_more();
            }
            self.close_overlay();
            return HomeAction::None;
        }
        let layout = Layout {
            height: self.view_height,
        };
        let (x, y) = (x * DESIGN_WIDTH, y * layout.height);
        if self.scale_menu.is_some() {
            if let Some(index) = (0..SCALES.len()).find(|index| layout.scale_choice(*index).contains(x, y)) {
                return self.choose_scale(index);
            }
            self.scale_menu = None;
            self.changed();
            return HomeAction::None;
        }
        let y = y - self.activity_offset(layout, now);
        if let Some(action) = self.click_activity(layout, x, y, now) { return action; }
        if self.welcome_selected() && self.hubs.welcome_focus.is_some() {
            return self.click_welcome(layout, x, y).unwrap_or(HomeAction::None);
        }
        if let Some(item) = HEADER
            .into_iter()
            .filter(|_| self.page != Page::Settings || self.header_focus.is_some())
            .filter(|item| !self.library.open || (self.header_focus.is_some() && !matches!(item, HeaderItem::Games | HeaderItem::Apps)))
            .find(|item| layout.header_hit(*item, self.header_page(), self.menu_size).contains(x, y))
        {
            return self.activate_header(item);
        }
        if self.header_focus.take().is_some() {
            self.changed();
        }
        if self.library.open {
            return self.click_library(layout, x, y);
        }
        if self.page == Page::Settings {
            if self.settings_options && layout.settings_back().contains(x, y) {
                return self.press_settings(Keysym::Escape);
            }
            let count = if self.settings_options { SETTINGS[self.category].1.len() } else { SETTINGS.len() };
            if let Some(index) = (0..count).find(|i| layout.settings_row(*i).contains(x, y)) {
                if self.settings_options {
                    self.setting = index;
                    return self.activate_setting(1);
                }
                self.select_category(index);
                self.settings_options = true;
                self.changed();
            }
        } else {
            if let Some(action) = self.click_welcome(layout, x, y) { return action; }
            let selected = self.selected();
            if let Some((index, _, _)) = layout
                .tiles(self.carousel_pose(now), self.carousel_count(), entrance)
                .find(|(_, rect, _)| rect.contains(x, y))
            {
                self.select_tile(index, now);
                self.action_focus = 0;
                self.changed();
                if selected == index || index == self.carousel_count() {
                    return self.activate();
                }
            }
            if !self.welcome_selected() {
                let (action, more) = layout.buttons();
                if action.contains(x, y) {
                    return self.activate();
                }
                if more.contains(x, y) {
                    if self.library_tile_selected() {
                        self.open_library_search();
                    } else {
                        self.action_menu();
                    }
                }
            }
        }
        HomeAction::None
    }

    fn activate_more(&mut self) -> HomeAction {
        let option = self.more;
        if option == 4 && self.page == Page::Games {
            self.choose_game_theme();
            return HomeAction::None;
        }
        self.close_overlay();
        match option {
            0 if self.library.open => self.activate_library(),
            0 => self.activate(),
            1 => {
                self.toggle_favorite();
                HomeAction::None
            }
            2 if self.page == Page::Games => {
                self.open_game_hub();
                HomeAction::None
            }
            3 if self.page == Page::Games => {
                self.open_collections();
                HomeAction::None
            }
            _ => {
                self.open_library();
                HomeAction::None
            }
        }
    }

    fn activate(&mut self) -> HomeAction {
        let selected = self.selected();
        let index = if self.overlay == Overlay::Search {
            match self.search_indices().get(selected) {
                Some(&index) if self.search_page == SearchTab::Settings => {
                    self.open_setting_result(index);
                    return HomeAction::None;
                }
                Some(&index) if self.search_page == SearchTab::Captures => return self.open_search_capture(index),
                Some(index) => *index,
                None => return HomeAction::None,
            }
        } else {
            selected
        };
        if self.welcome_selected() {
            return self.press_welcome(Keysym::Return).unwrap_or(HomeAction::None);
        }
        let item = if self.overlay == Overlay::Search { self.entries().get(index) } else { self.carousel_entry(index) };
        let Some(item) = item else {
            self.open_library();
            return HomeAction::None;
        };
        if self.results_page() == Page::Games {
            return HomeAction::LaunchGame {
                id: item.id.clone(),
                title: item.label.clone(),
                art: item.hero.clone(),
            };
        }
        HomeAction::LaunchApp(item.id.clone())
    }

    /// Move a recently opened game to the front of the carousel,
    /// placing it immediately after the Welcome Hub tile.
    pub(crate) fn promote_recent_game(&mut self, id: &str) {
        self.remember_switcher_game(id);
        if !self.games.iter().any(|entry| entry.id == id) {
            return;
        }
        if self.favorites.recent_game.as_deref() != Some(id) {
            self.favorites.recent_game = Some(id.to_owned());
            self.favorites.prioritize(Page::Games, &mut self.games);
            self.save_recent_order("game_order", &self.games);
            self.refresh_library_view();
            self.library.revision = self.library.revision.wrapping_add(1);
            self.scene.invalidate_games();
        }
        self.game = 1;
        self.carousel_motion = None;
        self.changed();
    }

    pub fn render<R>(
        &mut self,
        renderer: &mut R,
        output: &Output,
        enabled: bool,
        presentation_time: Instant,
    ) -> Vec<CustomRenderElements<R>>
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        if !enabled
            || (!self.uses_keyboard()
                && self.launch.is_none()
                && self.banner_alpha(presentation_time).is_none()
                && self.status.capture_at(presentation_time).is_none()
                && self.status.volume_at(presentation_time).is_none())
        {
            return Vec::new();
        }
        let Some(mode) = output.current_mode() else {
            return Vec::new();
        };
        let physical = output.current_transform().transform_size(mode.size);
        if physical.w <= 0 || physical.h <= 0 {
            return Vec::new();
        }
        let size = (physical.w, physical.h);
        self.view_height = DESIGN_WIDTH * f64::from(physical.h) / f64::from(physical.w);
        if size != self.resolution {
            self.scene = Scene::default();
            self.resolution = size;
            self.refresh_library_view();
        }
        let now = self
            .last_frame_time
            .map_or(presentation_time, |last| last.max(presentation_time));
        self.last_frame_time = Some(now);
        self.advance_intro(now);
        self.check_launch(Instant::now());
        // The header changes once a minute. Avoid timezone lookups and string
        // allocation on every animation tick.
        let minute = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default().as_secs() / 60;
        let (_, time) = self.clock_text.take().filter(|(stamp, _)| *stamp == minute)
            .unwrap_or_else(|| (minute, Local::now().format("%H:%M").to_string()));
        let mut scene = std::mem::take(&mut self.scene);
        let elements = scene.render(
            self,
            renderer,
            size,
            output.current_scale().fractional_scale(),
            now,
            &time,
            minute,
        );
        if !self.intro.first_response && !elements.is_empty() {
            if let Some(at) = self.intro.first_direction {
                self.intro.first_response = true;
                tracing::info!(input_to_scene_us = at.elapsed().as_micros(),
                    "First Home scene prepared after navigation");
            }
        }
        self.clock_text = Some((minute, time));
        self.scene = scene;
        elements
    }

    pub fn save_preview(&mut self, file: &Path, view: &str) -> Result<(), Box<dyn std::error::Error>> {
        let sheet = matches!(view, "control-sound" | "control-mic" | "control-profile" | "control-power"
            | "control-notifications" | "control-gallery" | "control-bluetooth" | "control-empty");
        let guide = sheet || matches!(view, "control" | "control-controller" | "control-live" | "control-goal"
            | "switcher" | "switcher-app" | "switcher-empty" | "switcher-close" | "music" | "music-app"
            | "music-stream" | "music-idle" | "music-library" | "music-tracks" | "music-setup" | "music-connect"
            | "create" | "share-shortcuts" | "dock-edit");
        self.page = match view {
            _ if guide => Page::Games,
            "welcome" | "games" | "launch" | "play" | "activities" | "achievements" | "hub" | "gallery"
            | "settings-search" | "gallery-image" | "wallpaper-preview" | "welcome-quiet"
            | "welcome-hub" | "welcome-open" | "welcome-edit" | "showcase" | "collections" | "displays"
            | "search" | "keyboard" | "library" | "library-tile" | "header" => Page::Games,
            "apps" | "apps-header" | "app-library" | "app-library-tile" => Page::Apps,
            "updates" | "larp-in" | "settings" | "sound" | "themes" | "controller-test" | "wifi" | "bluetooth" | "audio-output" | "storage" => Page::Settings,
            _ => {
                return Err(format!(
                    "Unknown view {view:?}. Choose welcome, games, launch, apps, apps-header, header, library, app-library, library-tile, app-library-tile, search, keyboard, settings, updates, larp-in, sound, themes, wifi, controller-test, bluetooth, audio-output, storage, control, switcher, switcher-app, switcher-empty, switcher-close, music, music-app, music-stream, music-idle, music-library, music-tracks, music-setup, music-connect, control-sound, control-mic, control-profile, control-power, control-notifications, control-gallery, control-bluetooth, control-empty, control-controller, control-live, control-goal, create, share-shortcuts, dock-edit, play, activities, hub, achievements, collections, gallery, gallery-image, wallpaper-preview, settings-search, welcome-quiet, welcome-hub, welcome-open, welcome-edit, showcase, or displays."
                )
                .into())
            }
        };
        if guide {
            self.overlay = Overlay::Control;
        }
        match view {
            "music" | "music-app" | "music-stream" | "music-idle" | "music-library" | "music-tracks" | "music-setup" | "music-connect" => {
                self.game = usize::from(!self.games.is_empty());
                if view == "music-idle" {
                    self.spotify_player = Some(services::spotify::Player { playing: false, can_toggle: true });
                }
                if matches!(view,"music-app"|"music-stream") {
                    self.services.media = Some(services::preview_source(view=="music-stream"));
                }
                if view == "music" {
                    self.preview_playlists();
                }
                self.preview_music(view == "music");
                self.preview_spotify_library(view);
            }
            "switcher" | "switcher-app" | "switcher-empty" | "switcher-close" => self.preview_switcher(view),
            _ if sheet => self.preview_sheet(view),
            "control-controller" => self.preview_controller_panel(),
            "control-live" | "control-goal" => {
                // Standalone preview only. Never start a recording or contact a player.
                self.game = usize::from(!self.games.is_empty());
                self.control_game = self.games.first().map(|g| g.id.clone());
                self.load_welcome_preview();
                if view == "control-goal" { self.preview_goal(); }
                self.recording_manual = true;
                self.services.media = Some(services::Media {
                    title: "Media preview".into(),
                    playing: true,
                    ..Default::default()
                });
                self.press_control(Keysym::Up);
            }
            "dock-edit" => {
                self.dock = CONTROL;
                self.control = 3;
                self.press_control(Keysym::Menu);
                self.press_control(Keysym::Down);
                self.press_control(Keysym::Down);
                self.press_control(Keysym::Up);
            }
            "create" | "share-shortcuts" => {
                self.game = usize::from(!self.games.is_empty());
                self.load_welcome_preview();
                self.open_create();
                if view == "share-shortcuts" {
                    self.control_row = 5;
                    self.share_draft = Some(true);
                }
            }
            "controller-test" | "wifi" | "bluetooth" | "audio-output" | "storage" => self.preview_devices(view),
            "themes" => self.open_theme_settings(),
            "sound" => {
                self.select_category(6);
                self.settings_options = true;
            }
            "library" | "app-library" => self.open_library(),
            "library-tile" | "app-library-tile" => self.set_selected(self.carousel_count()),
            "search" => self.open_search(),
            "settings-search" => {
                self.open_search();
                self.switch_search_tab(SearchTab::Settings);
                self.search = "sound".into();
                self.query_changed();
            }
            "keyboard" => {
                self.open_search();
                self.open_search_keyboard();
            }
            "apps-header" => self.enter_header(),
            "header" => {
                self.game = usize::from(!self.games.is_empty());
                self.load_welcome_preview();
                self.header_focus = Some(HeaderItem::Search);
            }
            "games" | "control" if !self.games.is_empty() => {
                self.game = 1;
                self.load_welcome_preview();
            }
            "play" | "activities" if !self.games.is_empty() => {
                self.game = 1;
                self.load_welcome_preview();
                self.action_focus = 1;
                if view == "activities" {
                    self.update_media(crate::capture::media_library(&self.root));
                    self.preview_activities();
                }
            }
            "hub" | "achievements" => {
                self.game = 1;
                self.load_welcome_preview();
                self.preview_game_data();
                self.open_game_hub();
                if view == "achievements" {
                    for key in [Keysym::Down, Keysym::Down, Keysym::Return] {
                        self.press_hubs(key);
                    }
                }
            }
            "gallery" | "gallery-image" | "wallpaper-preview" => {
                self.update_media(crate::capture::media_library(&self.root));
                self.open_gallery();
                if view != "gallery" {
                    self.press_hubs(Keysym::Tab);
                    if self.hubs.media.iter().all(|item| item.video) {
                        return Err("Preview requires a screenshot in Media Gallery".into());
                    }
                    self.press_hubs(Keysym::Return);
                    if view == "wallpaper-preview" { self.press_hubs(Keysym::Return); }
                }
            }
            "welcome-hub" | "welcome-open" | "welcome-edit" | "showcase" | "welcome-quiet" => {
                self.open_welcome_hub();
                self.load_welcome_preview();
                self.update_media(crate::capture::media_library(&self.root));
                if view != "welcome-hub" {
                    self.reduced_motion = true;
                    self.press_welcome(Keysym::Down);
                    if view == "welcome-quiet" {
                        for key in [Keysym::F6, Keysym::Right, Keysym::Return, Keysym::Left] {
                            self.press_welcome(key);
                        }
                    }
                    if view == "welcome-edit" { self.press_welcome(Keysym::Menu); }
                    if view == "showcase" { self.press_welcome(Keysym::F9); }
                }
            }
            "collections" => self.open_collections(),
            "displays" => self.display_page(Vec::new()),
            _ => (),
        }
        let time = Local::now().format("%H:%M").to_string();
        let (width, height) = (1920, 1080);
        let surface = ImageSurface::create(Format::ARgb32, width, height)?;
        let cr = Context::new(&surface)?;
        let scale = f64::from(width) / DESIGN_WIDTH;
        cr.scale(scale, scale);
        let layout = Layout { height: f64::from(height) / scale };
        if matches!(view, "updates" | "larp-in") {
            self.update_screen = Some(if view == "updates" {
                updates::Screen::optional("", true)
            } else {
                updates::Screen::login_choice()
            });
            self.paint_warm_gradient(&cr, layout)?;
            self.paint_update_screen(&cr, layout)?;
        } else if view == "launch" {
            self.preview_launch(&cr, layout)?;
        } else if view == "welcome" {
            self.paint_warm_gradient(&cr, layout)?;
            visual::paint_welcome(&cr, layout, 5.15, &self.particles)?;
        } else {
            let now = Instant::now();
            let mut badge = None;
            let selection = focus_sheen::paint_with_focus(&cr, |cr| {
                self.paint_full(cr, layout, &time, now)?;
                if self.control_open() {
                    for edge in VignetteEdge::ALL {
                        edge.paint(cr, layout)?;
                    }
                    self.paint_control_scrim(cr, layout)?;
                    if self.panel_hides_details() { self.paint_rail_veil(cr, layout)?; }
                    self.paint_control(cr, layout)?;
                    if self.has_control_panel() { self.paint_control_panel(cr, layout)?; }
                    if self.rail_visible() {
                        for (i, visual::Rect(x,y,w,_), _) in self.rail_tiles(layout,None) {
                            cr.save()?;
                            cr.translate(x,y);
                            cr.scale(w/294.,w/294.);
                            self.paint_rail_tile(cr,i,false)?;
                            if let Some(rect) = self.switcher_badge(i, visual::Rect(x,y,w,w)) {
                                badge = Some((i, rect));
                            }
                            cr.restore()?;
                        }
                    }
                }
                Ok(())
            })?;
            if let Some(area) = selection {
                let phase = if self.reduced_motion { 0 } else { self.orbit_phase(now) };
                area.map((0., 0.), (1. / scale, 1. / scale)).paint_border(&cr, phase, self.high_contrast)?;
            }
            if let Some((i, visual::Rect(x, y, side, _))) = badge {
                cr.translate(x, y);
                self.paint_switcher_badge(&cr, i, side)?;
            }
        }
        surface.write_to_png(&mut fs::File::create(file)?)?;
        Ok(())
    }

    fn track_media_art(&mut self, path: &Path) {
        let Ok(relative) = path.strip_prefix(&self.root) else { return };
        if !(relative.starts_with("state/screenshots") || relative.starts_with("state/recordings"))
            || self.media_art.back().is_some_and(|last| last == path)
        {
            return;
        }
        self.media_art.retain(|cached| cached != path);
        self.media_art.push_back(path.to_owned());
        // Keep a full search page resident. Evicting visible items makes
        // their asynchronous load completions continuously invalidate peers.
        // Pin the selected Gallery wallpaper in addition to the visible
        // page. Returning Home must not require a second decode.
        while self.media_art.len() > GRID_CAPACITY {
            let pinned = self.media_art.iter().position(|p| self.hubs.is_gallery_wallpaper(p));
            if pinned.is_some() && self.media_art.len() == GRID_CAPACITY + 1 { break; }
            if let Some(old) = self.media_art.remove(usize::from(pinned == Some(0))) {
                self.art.remove(&old);
            }
        }
    }

    fn art(&mut self, path: &Path) -> Option<ImageSurface> {
        self.track_media_art(path);
        if let Some(image) = self.art.get(path) {
            return image.clone();
        }
        if self.queued_art.contains(path) {
            return None;
        }
        if let Some(requests) = &self.art_requests {
            if requests.send(path.to_owned()).is_ok() {
                self.queued_art.insert(path.to_owned());
                return None;
            }
        }
        let image = load_art(path);
        self.art.insert(path.to_owned(), image.clone());
        image
    }

    fn paint_full(
        &mut self,
        cr: &Context,
        layout: Layout,
        time: &str,
        now: Instant,
    ) -> Result<(), cairo::Error> {
        if self.theme_menu_open() {
            self.paint_warm_gradient(cr, layout)?;
            return self.paint_themes(cr, layout);
        }
        if self.visible && self.overlay == Overlay::Hubs {
            return self.paint_hubs(cr, layout);
        }
        if self.visible {
            if self.overlay == Overlay::Search {
                self.paint_warm_gradient(cr, layout)?;
            } else if self.library.open {
                self.paint_library_page(cr, layout, time)?;
            } else {
                self.paint_main(cr, layout, time, now, None)?;
            }
        }
        cr.save()?;
        if self.overlay == Overlay::Search {
            layout.content_transform(cr);
        } else {
            cr.scale(DESIGN_WIDTH / WIDTH, layout.height / HEIGHT);
        }
        match self.overlay {
            Overlay::Search => self.paint_search(cr)?,
            Overlay::More => self.paint_more(cr)?,
            Overlay::None | Overlay::Control | Overlay::Hubs => (),
        }
        if let Some(notice) = &self.notice {
            visual::paint_hub_panel(cr, visual::Rect(765., 84., 475., 49.), 24.)?;
            text(cr, notice, 780.0, 115.0, 17.0, 1.0, false)?;
        }
        cr.restore()
    }

    fn paint_search_tile(
        &mut self, cr: &Context, rect @ visual::Rect(x, y, w, h): visual::Rect,
        result: &SearchResult, focused: bool,
    ) -> Result<(), cairo::Error> {
        use native::{label, Align};
        cr.save()?;
        cr.rectangle(x, y, w, h);
        cr.clip();
        visual::hub_panel_gradient(cr, rect)?;
        cr.paint()?;
        if let Some(category) = result.category {
            settings_icons::paint(cr, category, x + w / 2., y + 82., 68.)?;
        } else if let Some(art) = result.art.as_deref().and_then(|path| self.art(path)) {
            match self.search_page {
                SearchTab::Settings => (),
                SearchTab::Games => image(cr, &art, (x, y, w, h), true)?,
                SearchTab::Apps => image(cr, &art, (x + 71., y + 18., w - 142., 105.), false)?,
                SearchTab::Captures => image(cr, &art, (x, y, w, w * 9. / 16.), true)?,
            }
        }
        let shade = cairo::LinearGradient::new(x, y + h * 0.35, x, y + h);
        shade.add_color_stop_rgba(0., 0., 0., 0., 0.);
        shade.add_color_stop_rgba(0.49, 0., 0., 0., 0.78);
        shade.add_color_stop_rgba(1., 0., 0., 0., 0.96);
        cr.set_source(&shade)?;
        cr.paint()?;
        native::short_label(cr, &result.title, (x + 16., y + 185.), w - 32., 16., 400);
        let source = match self.search_page {
            SearchTab::Settings => result.category.map_or("Settings", |category| SETTINGS[category].0),
            SearchTab::Games => "Steam",
            SearchTab::Apps => "Installed",
            SearchTab::Captures => "Media Gallery",
        };
        label(cr, source, (x + 16., y + 224.), 13., 450, (0.84, 0.85, 0.88), Align::Left);
        cr.restore()?;
        if focused {
            self.focus_ring(cr, visual::Rect(x - 4., y - 4., w + 8., h + 8.), 5.)?;
        }
        Ok(())
    }

    fn paint_thumbnail(
        &mut self, cr: &Context, rect @ visual::Rect(x, y, w, h): visual::Rect,
        path: Option<&Path>, title: &str, focused: bool,
    ) -> Result<(), cairo::Error> {
        cr.save()?;
        rounded(cr, x, y, w, h, 4.);
        cr.clip();
        visual::hub_panel_gradient(cr, rect)?;
        cr.paint()?;
        let art = path.and_then(|path| self.art(path));
        if let Some(art) = &art {
            image(cr, art, (x, y, w, h), true)?;
        }
        if focused || art.is_none() {
            let shade = cairo::LinearGradient::new(0., y + h - 64., 0., y + h);
            shade.add_color_stop_rgba(0., 0., 0., 0., 0.);
            shade.add_color_stop_rgba(1., 0., 0., 0., 0.82);
            cr.set_source(&shade)?;
            cr.paint()?;
            native::short_label(cr, title, (x + 12., y + h - 13.), w - 24., 17., 400);
        }
        cr.restore()?;
        if focused {
            self.focus_ring(cr, visual::Rect(x - 4., y - 4., w + 8., h + 8.), 8.)?;
        }
        Ok(())
    }

    fn asset(&self, relative: &str) -> PathBuf {
        self.root.join("assets").join(relative)
    }

    fn icon(&mut self, cr: &Context, relative: &str, rect: (f64, f64, f64, f64)) -> Result<(), cairo::Error> {
        if let Some(art) = self.art(&self.asset(relative)) {
            image(cr, &art, rect, false)?;
        }
        Ok(())
    }

    fn more_labels(&self) -> Vec<&'static str> {
        let action = if self.page == Page::Games {
            if self.favorite_entry().is_some_and(|entry| self.running_games.contains(&entry.id)) {
                "Continue"
            } else {
                "Play"
            }
        } else { "Open" };
        let pin = if self.favorite_entry().is_some_and(|entry| self.favorites.contains(self.page, &entry.id)) {
            "Unpin from Home"
        } else { "Pin to Home" };
        let mut labels = vec![action, pin];
        if self.page == Page::Games {
            labels.extend(["Game Hub", "Collections", "Change Theme Music"]);
        }
        if !self.library.open {
            labels.push("Open Library");
        }
        labels
    }

    fn paint_more(&mut self, cr: &Context) -> Result<(), cairo::Error> {
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.32);
        cr.paint()?;
        let items = self.more_labels();
        visual::paint_hub_panel(cr, visual::Rect(400., 304., 480., 51. + 58. * items.len() as f64), 24.)?;
        let title = self.favorite_entry().map_or("", |entry| entry.label.as_str());
        cr.save()?;
        cr.rectangle(427.0, 309.0, 430.0, 33.0);
        cr.clip();
        text(cr, title, 428.0, 333.0, 21.0, 1.0, true)?;
        cr.restore()?;
        for (index, label) in items.into_iter().enumerate() {
            let y = 346.0 + index as f64 * 58.0;
            if index == self.more {
                focus_sheen::mark(cr, visual::Rect(414., y, 452., 55.), 24.);
                pill(cr, 414.0, y, 452.0, 55.0, (0.20, 0.25, 0.35, 1.0))?;
            }
            text(cr, label, 430.0, y + 35.0, 20.0, 1.0, false)?;
        }
        Ok(())
    }

    fn result_rect(&self, i: usize) -> visual::Rect {
        let mut rect = search_cell(i);
        if self.search_keyboard.is_some() { rect.1 += search_keyboard::RESULTS_SHIFT; }
        rect
    }

    fn paint_search(&mut self, cr: &Context) -> Result<(), cairo::Error> {
        let indices = self.search_indices();
        let start = self.search_selection / GRID_CAPACITY * GRID_CAPACITY;
        self.paint_search_header(cr, indices.len())?;
        for (i, &index) in indices.iter().skip(start).take(GRID_CAPACITY).enumerate() {
            let result = self.search_result(index);
            if self.search_keyboard.is_some() && i >= SEARCH_COLUMNS { break; }
            self.paint_search_tile(cr, self.result_rect(i), &result,
                start + i == self.search_selection && !self.search_field)?;
        }
        self.paint_search_keyboard(cr)
    }

    fn search_result(&self, index: usize) -> SearchResult {
        if self.search_page == SearchTab::Settings {
            let (category, row) = settings_search::location(index);
            return SearchResult { title: SETTINGS[category].1[row].into(), art: None, category: Some(category) };
        }
        if self.search_page == SearchTab::Captures {
            let item = &self.hubs.media[index];
            let title = self.media_label(item);
            return SearchResult {
                title: if item.video { format!("▶  {title}") } else { title },
                art: item.preview(),
                category: None,
            };
        }
        let entry = &self.entries()[index];
        SearchResult {
            title: entry.label.clone(),
            art: entry.image.clone().or_else(|| entry.hero.clone()),
            category: None,
        }
    }

    fn paint_search_header(&mut self, cr: &Context, count: usize) -> Result<(), cairo::Error> {
        use native::{label, Align};
        let white = (1., 1., 1.);
        for (page, title, visual::Rect(x, y, _, _)) in search_tabs() {
            let active = self.search_page == page;
            label(cr, title, (x + 9., y + 30.), 21., 350,
                if active || self.high_contrast { white } else { (0.63, 0.64, 0.67) }, Align::Left);
        }
        let field = visual::Rect(115., 78., 992., 48.);
        field.fill(cr, 1., (0., 0., 0., 0.28))?;
        cr.set_source_rgba(1., 1., 1., 0.4);
        cr.rectangle(115., 125., 992., 1.);
        cr.rectangle(1118., 125., 48., 1.);
        cr.fill()?;
        if (self.search_field || count == 0) && self.search_keyboard.is_none() {
            visual::settings_highlight(cr, field, self.high_contrast)?;
        }
        self.icon(cr, "icons/search.png", (128., 89., 26., 26.))?;
        cr.set_source_rgb(0.95, 0.96, 1.);
        cr.set_line_width(1.6);
        rounded(cr, 1126., 92., 31., 20., 2.);
        cr.stroke()?;
        for row in 0..2 {
            for col in 0..5 {
                cr.rectangle(1130. + 5. * f64::from(col), 96. + 4. * f64::from(row), 2.5, 2.);
            }
        }
        cr.rectangle(1134., 105., 15., 2.);
        cr.fill()?;
        if self.search.is_empty() {
            let hint = match self.search_page {
                SearchTab::Settings => "Search settings",
                SearchTab::Games => "Search your games",
                SearchTab::Apps => "Search your apps",
                SearchTab::Captures => "Search screenshots and recordings",
            };
            if self.search_keyboard.is_some() {
                label(cr, "│", (160., 109.), 20., 350, white, Align::Left);
            }
            label(cr, hint, (169., 109.), 20., 350, (0.75, 0.76, 0.80), Align::Left);
        } else {
            native::short_label(cr, &self.query_with_caret(), (164., 109.), 825., 20., 350);
            label(cr, "Clear", (1040., 109.), 16., 450, white, Align::Center);
        }
        cr.save()?;
        if self.search_keyboard.is_some() { cr.translate(0., search_keyboard::RESULTS_SHIFT); }
        if count == 0 {
            let message = match self.search_page {
                SearchTab::Settings => "No settings found",
                SearchTab::Games => "No games found",
                SearchTab::Apps => "No apps found",
                SearchTab::Captures => "No captures found",
            };
            label(cr, message, (115., 221.), 26., 450, white, Align::Left);
            label(cr, "Try another search or switch tabs.", (115., 258.), 19., 350, white, Align::Left);
        } else {
            let heading = if !self.search.is_empty() { "Results" }
                else if self.search_page == SearchTab::Settings { "All settings" }
                else if self.search_page == SearchTab::Captures { "Recent captures" }
                else { "Installed" };
            label(cr, heading, (115., 160.), 17., 350, white, Align::Left);
            label(cr, &format!("{} / {count}", self.search_selection + 1), (1164., 160.),
                18., 350, white, Align::Right);
        }
        cr.restore()
    }

    fn password_keyboard_open(&self) -> bool {
        self.wifi_password_open() || (self.update_screen_visible()
            && matches!(self.update_screen, Some(updates::Screen::Running { password: Some(_), .. })))
    }

    pub(crate) fn text_keyboard_open(&self) -> bool {
        matches!(self.overlay, Overlay::Search | Overlay::Hubs) && self.search_keyboard.is_some()
    }
}

#[test]
fn settings_directory_opens_details_without_activating_actions() {
    let mut home = Home::new_before_catalog();
    home.intro.done = true;
    home.swap_confirm = false;
    home.open_page(Page::Settings);
    home.press_gamepad(Keysym::Down);
    assert_eq!(home.category, 1);
    assert!(!home.settings_options);
    assert!(matches!(home.press_gamepad(Keysym::Return), HomeAction::None));
    assert!(home.settings_options);
    home.press(Keysym::Escape);
    assert!(!home.settings_options && home.page == Page::Settings);
    let layout = Layout { height: home.view_height };
    for i in 0..SETTINGS.len() {
        let visual::Rect(x, y, w, h) = layout.settings_row(i);
        assert!(matches!(home.click((x + w/2.) / DESIGN_WIDTH, (y + h/2.) / layout.height), HomeAction::None));
        assert_eq!(home.category, i);
        assert!(home.settings_options);
        home.press(Keysym::Escape);
    }
    home.press(Keysym::Escape);
    assert_eq!(home.page, Page::Games);
}

#[test]
fn settings_details_use_directory_hit_targets_without_a_sidebar() {
    let mut home = Home::new_before_catalog();
    home.intro.done = true;
    home.open_page(Page::Settings);
    let layout = Layout { height: home.view_height };
    let click = |home: &mut Home, visual::Rect(x, y, w, h)| {
        home.click((x + w / 2.) / DESIGN_WIDTH, (y + h / 2.) / layout.height)
    };
    click(&mut home, layout.settings_row(0));
    // The left margin used to select the System category.
    home.click(350. / DESIGN_WIDTH, 0.31);
    assert!(home.settings_options && home.category == 0);
    assert!(matches!(click(&mut home, layout.settings_row(4)), HomeAction::OpenDisplays));
    click(&mut home, layout.settings_row(0));
    assert!(home.scale_menu.is_some());
    home.press(Keysym::Escape);
    click(&mut home, layout.settings_back());
    assert!(!home.settings_options && home.page == Page::Settings);
}

#[test]
fn search_tabs_preserve_query_and_home_page() {
    let mut home = Home::new_before_catalog();
    home.page = Page::Games;
    let mut app = home.welcome_tile.clone();
    app.id = "test-app".into();
    app.label = "Player".into();
    home.apps = vec![app];
    home.open_search();
    home.search = "play".into();
    home.press_inner(Keysym::Tab);
    assert_eq!(home.search, "play");
    assert!(matches!(home.activate(), HomeAction::LaunchApp(id) if id == "test-app"));
    home.press_inner(Keysym::Escape);
    assert!(home.overlay == Overlay::None && home.page == Page::Games);
}

pub(crate) fn start_login_audio<B: Backend + 'static>(state: &mut AnvilState<B>, active: bool) {
    state.home.set_audio_active(active);
    // Count discovery from mixer startup, including time spent initializing DRM.
    // A missing sound server must never block input or hold Home indefinitely.
    if active && state.home.greeter_entrance_active() && state.home.mix != [0, 0]
        && state.home.audio.is_some() && audio::pulse_session()
    {
        state.home.intro.audio_deadline = Some(Instant::now() + Duration::from_millis(2650));
    }
    services::install(state, true);
}

// Load artwork and sound before the dashboard entrance without blocking scanout.
pub(crate) fn install_runtime<B: Backend + 'static>(state: &mut AnvilState<B>, active: bool, reset_volume: bool) {
    if state.home.audio.is_none() {
        let audio = Audio::start(&state.home.root, reset_volume);
        audio.profile(state.home.sound_profile);
        state.home.audio = Some(audio);
    }
    state.home.set_audio_active(active);
    themes::install(state);
    status::monitor(state);
    updates::install(state);
    spotify_library::install(state);
    devices::install(state);
    notifications::install(state);
    if state.home.service_requests.is_none() {
        services::install(state, reset_volume);
    }
    hubs::install(state);
    crate::recording::install(state);
    crate::capture::install(state);
    let (games, updates) = channel::<(u64, Vec<Entry>)>();
    if state.handle.insert_source(updates, |event, _, state| {
        if let Event::Msg((revision, games)) = event {
            if revision == state.home.library.revision {
                state.home.update_game_library(games);
            }
        }
    }).is_ok() {
        let root = state.home.root.clone();
        let (requests, jobs) = mpsc::channel();
        state.home.game_catalog_requests = Some(requests);
        std::thread::spawn(move || {
            for revision in jobs {
                if games.send((revision, steam_games(&root))).is_err() {
                    break;
                }
            }
        });
    }

    steamgrid::install(state);
    let (send, receive) = channel::<(PathBuf, Option<cairo::ImageSurfaceDataOwned>)>();
    if let Err(error) = state.handle.insert_source(receive, |event, _, state| {
        if let Event::Msg((path, image)) = event {
            state.home.queued_art.remove(&path);
            let surface = image.map(cairo::ImageSurfaceDataOwned::into_inner);
            if surface.is_some() && state.home.welcome_uses_art(&path) {
                state.home.scene.invalidate_welcome_cards();
            }
            if path == state.home.profile || path.ends_with("icons/search.png") || path.ends_with("icons/settings.png") || path.ends_with("icons/game-library.png") {
                state.home.header_art_revision = state.home.header_art_revision.wrapping_add(1);
            }
            state.home.track_media_art(&path);
            state.home.art.insert(path, surface);
            state.home.art_revision = state.home.art_revision.wrapping_add(1);
            state.home.changed();
        }
    }) {
        tracing::warn!(%error, "Cannot preload dashboard artwork");
        return;
    }

    let home = &mut state.home;
    // Queue the visible row first, before decoding any full-screen backgrounds.
    let mut files: Vec<_> = home.games.iter().take(GAME_LIMIT)
        .filter_map(|game| game.image.clone()).collect();
    files.extend([
        "icons/search.png",
        "icons/settings.png",
        "icons/game-library.png",
        "ui/status_notice_controller_icon.png",
        "ui/status_notice_microphone_icon.png",
        "ui/status_notice_battery_outline.png",
    ]
    .into_iter()
    .map(|path| home.asset(path)));
    files.push(home.profile.clone());
    // The card worker takes a snapshot during sign-in. Prioritize its
    // artwork over backgrounds that only appear after leaving Home.
    if home.intro.greeter_entrance {
        for game in home.games.iter().take(GAME_LIMIT) {
            files.extend(game.logo.iter().chain(&game.hero).cloned());
        }
    }
    files.push(home.asset("icons/ps-background.png"));
    let warm = home.asset(visual::WARM_GRADIENT);
    if home.intro.greeter_entrance {
        files.push(warm);
    } else {
        // The compositor's Welcome screen needs this texture on its first frame.
        let _ = home.art(&warm);
    }
    if let Some(wallpaper) = home.welcome_wallpaper_path() {
        if home.intro.greeter_entrance {
            // The first frame after sign-in already needs this texture.
            let _ = home.art(&wallpaper);
        } else {
            files.push(wallpaper);
        }
    }
    files.push(home.asset(control::CAPTURE_ICON));
    files.extend(CONTROL.into_iter().map(|item| home.asset(item.icon())));
    for entry in home
        .games
        .iter()
        .take(PRELOAD_LIMIT)
        .chain(home.apps.iter().take(PRELOAD_LIMIT))
    {
        files.extend(
            [&entry.hero, &entry.image, &entry.logo]
                .into_iter()
                .flatten()
                .cloned(),
        );
    }
    files.push(home.asset(library::LIBRARY_WAVE));
    let (requests, jobs) = mpsc::channel::<PathBuf>();
    home.art_requests = Some(requests);
    for path in files {
        home.art(&path);
    }
    std::thread::spawn(move || {
        for path in jobs {
            let image = load_art(&path).and_then(|surface| surface.take_data().ok());
            if send.send((path, image)).is_err() {
                break;
            }
        }
    });
}

const SETTINGS: [(&str, &[&str]); 9] = [
    (
        "Display",
        &[
            "Display Scale",
            "GPU",
            "Menu Font Size",
            "Menu Font Weight",
            "Screen and Video",
            "HDR",
        ],
    ),
    ("System", &["Log Out", "Shut Down", "Terminal", "Suspend", "Updates", "Storage"]),
    ("About", &["LarpStation", "Installed Build", "Resolution"]),
    (
        "Performance",
        &["System Load", "System Memory", "DE Process Memory", "Process ID"],
    ),
    (
        "Accessibility",
        &[
            "Reduced Motion",
            "High Contrast",
            "Controller Confirm Button",
        ],
    ),
    (
        "Home",
        &[
            "Welcome Hub",
            "Customize Welcome Hub",
            "Collections",
            "Media Gallery",
        ],
    ),
    ("Sound", &["Home Music", "Sound Effects", "Game Theme Music", "Output Device", "Microphone", "Interface Sounds"]),
    ("Notifications", &["Do Not Disturb", "App Alerts (next login)"]),
    ("Controllers and Network", &["Test Controller Buttons", "Wi-Fi", "Bluetooth Accessories"]),
];

fn read_choice<T: Copy + PartialEq + std::str::FromStr>(
    root: &Path,
    file: &str,
    choices: &[T],
    default: T,
) -> T {
    fs::read_to_string(root.join(file))
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .filter(|value| choices.contains(value))
        .unwrap_or(default)
}

fn next_choice<T: Copy + PartialEq, const N: usize>(choices: [T; N], current: T, delta: isize) -> T {
    let index = choices.iter().position(|choice| *choice == current).unwrap_or(0);
    choices[wrap(index, delta, N)]
}

fn system_memory() -> Option<String> {
    let info = fs::read_to_string("/proc/meminfo").ok()?;
    let read = |name: &str| {
        info.lines()
            .find_map(|line| line.strip_prefix(name))?
            .split_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
    };
    let total = read("MemTotal:")?;
    let used = total - read("MemAvailable:")?;
    let gib = 1024.0 * 1024.0;
    Some(format!(
        "{:.1}/{:.1} GB ({:.0}%)",
        used / gib,
        total / gib,
        used * 100.0 / total
    ))
}

fn bounded(index: usize, delta: isize, size: usize) -> usize {
    index.saturating_add_signed(delta).min(size.saturating_sub(1))
}

fn wrap(index: usize, delta: isize, size: usize) -> usize {
    if size == 0 {
        return 0;
    }
    (index as isize + delta).rem_euclid(size as isize) as usize
}

fn rounded(cr: &Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let pi = std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + width - radius, y + radius, radius, -pi / 2.0, 0.0);
    cr.arc(x + width - radius, y + height - radius, radius, 0.0, pi / 2.0);
    cr.arc(x + radius, y + height - radius, radius, pi / 2.0, pi);
    cr.arc(x + radius, y + radius, radius, pi, 3.0 * pi / 2.0);
    cr.close_path();
}

fn pill(
    cr: &Context,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    color: (f64, f64, f64, f64),
) -> Result<(), cairo::Error> {
    rounded(cr, x, y, width, height, (height / 2.0).min(24.0));
    cr.set_source_rgba(color.0, color.1, color.2, color.3);
    cr.fill()
}

fn text(
    cr: &Context,
    label: &str,
    x: f64,
    y: f64,
    size: f64,
    alpha: f64,
    bold: bool,
) -> Result<(), cairo::Error> {
    cr.select_font_face(
        "Sans",
        FontSlant::Normal,
        if bold {
            FontWeight::Bold
        } else {
            FontWeight::Normal
        },
    );
    cr.set_font_size(size);
    cr.set_source_rgba(0.98, 0.98, 1.0, alpha);
    cr.move_to(x, y);
    cr.show_text(&label.replace('\0', ""))
}

fn image(
    cr: &Context,
    surface: &ImageSurface,
    (x, y, width, height): (f64, f64, f64, f64),
    cover: bool,
) -> Result<(), cairo::Error> {
    let (iw, ih) = (f64::from(surface.width()), f64::from(surface.height()));
    let scale = if cover {
        (width / iw).max(height / ih)
    } else {
        (width / iw).min(height / ih)
    };
    cr.save()?;
    cr.rectangle(x, y, width, height);
    cr.clip();
    cr.translate(x + (width - iw * scale) / 2.0, y + (height - ih * scale) / 2.0);
    cr.scale(scale, scale);
    cr.set_source_surface(surface, 0.0, 0.0)?;
    cr.source().set_extend(cairo::Extend::Pad);
    cr.paint()?;
    cr.restore()
}

fn field(line: &str, name: &str) -> Option<String> {
    let mut values = line.split('"');
    values.next()?;
    if values.next()? != name {
        return None;
    }
    values.next()?;
    Some(values.next()?.to_owned())
}

fn sort_catalog(entries: &mut [Entry]) {
    entries.sort_by_cached_key(|entry| (
        gio::glib::casefold(&entry.label),
        gio::glib::casefold(&entry.id),
    ));
}

fn order_entries<'a>(entries: &mut [Entry], ids: impl Iterator<Item = &'a str>) {
    let order: HashMap<_, _> = ids.enumerate().map(|(i, id)| (id, i)).collect();
    entries.sort_by_key(|entry| order.get(entry.id.as_str()).copied().unwrap_or(usize::MAX));
}

fn ordered(root: &Path, file: &str, mut entries: Vec<Entry>) -> Vec<Entry> {
    let preferences = fs::read_to_string(root.join(file)).unwrap_or_default();
    order_entries(&mut entries, preferences.lines().map(str::trim));
    entries
}

fn move_to_front(entries: &mut [Entry], index: usize) -> bool {
    if index == 0 {
        return false;
    }
    entries[..=index].rotate_right(1);
    true
}

fn steam_directory() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    crate::steam::Package::current().library(&home, &data)
}

fn steam_games(root: &Path) -> Vec<Entry> {
    let Some(steam) = steam_directory() else {
        return Vec::new();
    };
    let mut libraries = vec![steam.clone()];
    if let Ok(vdf) = fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")) {
        libraries.extend(
            vdf.lines()
                .filter_map(|line| field(line, "path"))
                .map(PathBuf::from),
        );
    }
    let cache = steam.join("appcache/librarycache");
    let extra = steamgrid::cache();
    let extra = extra.is_dir().then_some(extra);
    let mut games = HashMap::new();
    for library in libraries {
        for file in fs::read_dir(library.join("steamapps"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let filename = file.file_name();
            let Some(id) = filename
                .to_str()
                .and_then(|name| name.strip_prefix("appmanifest_"))
                .and_then(|name| name.strip_suffix(".acf"))
            else {
                continue;
            };
            if id.is_empty() || !id.bytes().all(|ch| ch.is_ascii_digit()) || games.contains_key(id) {
                continue;
            }
            let label = fs::read_to_string(file.path())
                .ok()
                .and_then(|text| text.lines().find_map(|line| field(line, "name")))
                .unwrap_or_else(|| id.into());
            if [
                "Proton",
                "Steamworks Common Redist",
                "Steam Linux Runtime",
                "SteamVR",
            ]
            .iter()
            .any(|prefix| label.starts_with(prefix))
            {
                continue;
            }
            let art = |name: &str| steam_art(&cache, id, name);
            let fallback = |name: &str| {
                let file = extra.as_ref()?.join(id).join(name);
                file.is_file().then_some(file)
            };
            let legacy_capsule = art("library_600x900.jpg");
            let capsule = art("library_capsule.jpg").or_else(|| {
                if legacy_capsule.is_none() { fallback("library_capsule.jpg") } else { None }
            });
            let hero = art("library_hero.jpg").or_else(|| fallback("library_hero.jpg"));
            let header = art("header.jpg").or_else(|| art("library_header.jpg"));
            games.insert(
                id.to_owned(),
                Entry {
                    id: id.into(),
                    label,
                    image: capsule
                        .clone()
                        .or_else(|| hero.clone())
                        .or_else(|| legacy_capsule.clone())
                        .or_else(|| header.clone()),
                    hero: hero.or(legacy_capsule).or(header).or(capsule),
                    logo: art("logo.png").or_else(|| fallback("logo.png")),
                    description: None,
                },
            );
        }
    }
    let mut games: Vec<_> = games.into_values().collect();
    sort_catalog(&mut games);
    let mut games = ordered(root, "game_order", games);
    // Read only the Home candidates during catalog loading, never on selection.
    if let Some(account) = hubs::steam_account(&steam) {
        let cache = steam.join(format!("userdata/{account}/config/librarycache"));
        for game in games.iter_mut().take(GAME_LIMIT) {
            game.description = steam_snippet(&cache.join(format!("{}.json", game.id)));
        }
    }
    games
}

fn steam_art(cache: &Path, id: &str, name: &str) -> Option<PathBuf> {
    let game_cache = cache.join(id);
    let direct = game_cache.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    fs::read_dir(&game_cache)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join(name))
        .find(|path| path.is_file())
        .or_else(|| {
            let flat = cache.join(format!("{id}_{name}"));
            flat.is_file().then_some(flat)
        })
}

fn steam_record(path: &Path, key: &str) -> Option<serde_json::Value> {
    if fs::metadata(path).ok()?.len() > 2 * 1024 * 1024 {
        return None;
    }
    let mut records: serde_json::Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let record = records.as_array_mut()?.iter_mut().find(|record| {
        record.get(0).and_then(|v| v.as_str()) == Some(key)
    })?;
    Some(record.get_mut(1)?.get_mut("data")?.take())
}

fn steam_snippet(path: &Path) -> Option<String> {
    let data = steam_record(path, "descriptions")?;
    let description = data.get("strSnippet")?.as_str()?;
    let text = description.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then(|| text.chars().take(600).collect())
}

fn apps() -> Vec<Entry> {
    let mut entries = Vec::new();
    let theme = IconTheme::new();
    let fallback = theme.path("application-x-executable");
    for app in gio::AppInfo::all().into_iter().filter(|app| app.should_show()) {
        let Some(id) = app.id().filter(|id| id.ends_with(".desktop")) else {
            continue;
        };
        let art = app
            .icon()
            .and_then(|icon| {
                if let Some(file) = icon.downcast_ref::<gio::FileIcon>() {
                    return file.file().path();
                }
                if let Some(themed) = icon.downcast_ref::<gio::ThemedIcon>() {
                    return themed.names().iter().find_map(|name| theme.path(name));
                }
                None
            })
            .or_else(|| fallback.clone());
        entries.push(Entry {
            id: id.to_string(),
            label: app.display_name().to_string(),
            image: art,
            hero: None,
            logo: None,
            description: None,
        });
    }
    sort_catalog(&mut entries);
    entries
}
