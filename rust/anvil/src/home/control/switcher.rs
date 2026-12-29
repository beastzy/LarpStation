//! Control Center window carousel. Entries stay in the compositor's stacking
//! order so an action always refers to the same index as switcher_windows.
use super::{
    bounded,
    rail::{frame, HEIGHT, WIDTH},
    Control, Home, HomeAction, Keysym, Layout, Panel, Rect,
};
use crate::game_session::Mode;
use crate::{
    home::{
        image,
        native::{bounded_label, label, short_label, tab_label, Align},
        rounded,
        visual::hub_panel_gradient,
        Entry,
    },
    window::Identity,
};
use cairo::{Context, Error, ImageSurface};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use std::{f64::consts::TAU, path::PathBuf, time::Instant};

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub(in crate::home) enum SwitcherFocus {
    #[default]
    Tiles,
    Resume,
    Close,
    Confirm,
}
use SwitcherFocus::*;

// Separate from the transient panel rows. A closed client leaves its icon
// behind, but never a surface, a live preview, or a private window title.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::home) enum Recent {
    Game(String),
    App(String),
}

#[derive(Debug)]
pub(crate) struct SwitcherEntry {
    name: String,
    title: String,
    status: &'static str,
    game: bool,
    artwork: Option<PathBuf>,
    logo: Option<PathBuf>,
    game_id: Option<String>,
    surface: Option<WlSurface>,
}

impl SwitcherEntry {
    pub(super) fn fallback(title: &str, status: &'static str) -> Self {
        Self {
            name: title.into(),
            title: title.into(),
            status,
            game: false,
            artwork: None,
            logo: None,
            game_id: None,
            surface: None,
        }
    }

    fn from_entry(entry: &Entry, title: &str, game: bool, status: &'static str) -> Self {
        Self {
            name: entry.label.clone(),
            title: if game { entry.label.clone() } else { title.into() },
            status,
            game,
            artwork: entry.image.clone(),
            logo: entry.logo.clone(),
            game_id: game.then(|| entry.id.clone()),
            surface: None,
        }
    }
}

// A parked client can still have its last buffer attached. Sampling that
// buffer requires no resume command, input focus, or audio changes.
fn preview_allowed(mode: Mode) -> bool {
    mode != Mode::Closing
}

const RESUME: Rect = Rect(560., 551., 218., 74.);
const CLOSE: Rect = Rect(796., 551., 198., 74.);
const WHITE: (f64, f64, f64) = (1., 1., 1.);
const MUTED: (f64, f64, f64) = (0.76, 0.79, 0.85);

impl Home {
    fn switcher_game(&self, id: &str) -> Option<&Entry> {
        self.games.iter().chain(&self.library.games).find(|e| e.id == id)
    }

    fn switcher_app(&self, id: &Identity) -> Option<&Entry> {
        self.apps.iter().chain(&self.library.apps).find(|e| {
            let name = e.id.trim_end_matches(".desktop").rsplit('.').next();
            id.matches_desktop(&e.id, name) || id.matches_desktop(&e.id, Some(&e.label))
        })
    }

    fn remember_switcher(&mut self, recent: Recent) {
        if self.recent_switcher.as_ref() != Some(&recent) {
            self.recent_switcher = Some(recent);
            // Preload via the artwork worker so opening the dock does not flash
            // the stock glyph on first use.
            if self.art_requests.is_some() {
                let _ = self.switcher_dock_art();
            }
            self.version = self.version.wrapping_add(1);
        }
    }

    pub(in crate::home) fn remember_switcher_game(&mut self, id: &str) {
        self.remember_switcher(Recent::Game(id.to_owned()));
    }

    pub(crate) fn remember_switcher_app(&mut self, id: String) {
        self.remember_switcher(Recent::App(id));
    }

    pub(crate) fn remember_switcher_window(&mut self, identity: &Identity) {
        if let Some(id) = identity.steam_window_ids().next() {
            self.remember_switcher_game(id);
        } else if let Some(app) = self.switcher_app(identity) {
            self.remember_switcher_app(app.id.clone());
        }
    }

    pub(super) fn switcher_dock_art(&mut self) -> Option<(ImageSurface, bool)> {
        let recent = self.recent_switcher.as_ref()?;
        let entry = match recent {
            Recent::Game(id) => self.switcher_game(id),
            Recent::App(id) => self.apps.iter().chain(&self.library.apps).find(|e| &e.id == id),
        };
        let cover = matches!(recent, Recent::Game(_));
        if let Some(path) = entry.and_then(|e| e.image.clone()) {
            let art = self.art(&path);
            // Wait for the normal cover before probing six Steam shortcut sizes.
            if art.is_some() || self.queued_art.contains(&path) {
                return art.map(|art| (art, cover));
            }
        }
        let Recent::Game(id) = self.recent_switcher.as_ref()? else { return None };
        let id = id.clone();
        self.steam_icon(&id).map(|image| (image, true))
    }

    pub(crate) fn switcher_entry(
        &self,
        id: &Identity,
        game: Option<(&str, Mode)>,
        surface: &WlSurface,
        status: &'static str,
    ) -> SwitcherEntry {
        let entry = if let Some((app_id, _)) = game {
            self.switcher_game(app_id)
        } else {
            self.switcher_app(id)
        };
        let mut row = if let Some(entry) = entry {
            SwitcherEntry::from_entry(entry, id.label(), game.is_some(), status)
        } else {
            SwitcherEntry {
                game: game.is_some(),
                ..SwitcherEntry::fallback(id.label(), status)
            }
        };
        if let Some((app_id, mode)) = game {
            row.game_id = Some(app_id.into());
            if preview_allowed(mode) {
                row.surface = Some(surface.clone());
            }
        }
        row
    }

    pub(in crate::home) fn switcher_surface(&self, index: usize) -> Option<&WlSurface> {
        if self.control_panel != Some(Panel::Switcher) {
            return None;
        }
        self.control_windows.get(index)?.surface.as_ref()
    }

    pub(crate) fn set_switcher(&mut self, windows: Vec<SwitcherEntry>) {
        self.control_windows = windows;
        self.switcher_changed();
    }

    pub(crate) fn remove_switcher_row(&mut self, index: usize) {
        if index >= self.control_windows.len() {
            return;
        }
        self.control_windows.remove(index);
        if self.control_panel == Some(Panel::Switcher) && index < self.control_row {
            self.control_row -= 1;
        }
        self.switcher_changed();
    }

    fn switcher_changed(&mut self) {
        self.switcher_revision = self.switcher_revision.wrapping_add(1);
        if self.control_panel == Some(Panel::Switcher) {
            self.control_row = self.control_row.min(self.control_windows.len().saturating_sub(1));
            self.switcher_focus = Tiles;
            self.rail_motion = None;
            self.changed();
        }
    }

    pub(super) fn switcher_focused(&self, i: usize) -> bool {
        self.control_row == i && self.switcher_focus == Tiles
    }

    pub(super) fn press_switcher(&mut self, sym: Keysym) -> HomeAction {
        let n = self.control_windows.len();
        let accept = matches!(sym, Keysym::Return | Keysym::KP_Enter | Keysym::space);
        match (self.switcher_focus, sym) {
            (Tiles, Keysym::Escape) => {
                self.control_panel = None;
                self.control_windows.clear();
                self.rail_motion = None;
                self.control_row = 0;
            }
            (_, Keysym::Escape | Keysym::Up) => self.switcher_focus = Tiles,
            _ if n == 0 => return HomeAction::None,
            (Tiles, Keysym::Left | Keysym::Right) => {
                let next = bounded(self.control_row, if sym == Keysym::Left { -1 } else { 1 }, n);
                if self.control_row == next {
                    return HomeAction::None;
                }
                if !self.reduced_motion {
                    self.begin_rail_slide(Instant::now());
                }
                self.control_row = next;
            }
            (Tiles, Keysym::Down) | (Close | Confirm, Keysym::Left) => self.switcher_focus = Resume,
            (Resume, Keysym::Right) | (Tiles, Keysym::Menu) => self.switcher_focus = Close,
            (Tiles | Resume, _) if accept => return HomeAction::ResumeWindow(self.control_row),
            (Close, _) if accept => self.switcher_focus = Confirm,
            (Confirm, _) if accept => {
                self.switcher_focus = Tiles;
                self.changed();
                self.control_windows[self.control_row].surface = None;
                return HomeAction::CloseWindow(self.control_row);
            }
            (Confirm, _) => self.switcher_focus = Close,
            _ => return HomeAction::None,
        }
        self.control_message = None;
        self.changed();
        HomeAction::None
    }

    pub(super) fn click_switcher(&mut self, layout: Layout, x: f64, y: f64) -> HomeAction {
        let (ox, oy, s) = frame(layout, HEIGHT);
        let (x, y) = ((x - ox) / s, (y - oy) / s);
        if !Rect(-12., 0., WIDTH + 24., HEIGHT).contains(x, y) {
            return self.press_switcher(Keysym::Escape);
        }
        if self.control_windows.is_empty() {
            return HomeAction::None;
        }
        if let Some(i) = self.hit_rail(x, y) {
            self.control_row = i;
            self.switcher_focus = Tiles;
        } else if RESUME.contains(x, y) {
            self.switcher_focus = Resume;
        } else if CLOSE.contains(x, y) {
            if self.switcher_focus != Confirm {
                self.switcher_focus = Close;
            }
        } else {
            return HomeAction::None;
        }
        self.press_switcher(Keysym::Return)
    }

    // Resolve icons through the same asynchronous image cache as the covers.
    // Steam's desktop shortcuts provide square game art, even for Proton games.
    fn steam_icon(&mut self, id: &str) -> Option<ImageSurface> {
        if id.is_empty() || !id.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let root = gio::glib::user_data_dir().join("icons/hicolor");
        [256, 128, 96, 64, 48, 32].into_iter().find_map(|side| {
            self.art(&root.join(format!("{side}x{side}/apps/steam_icon_{id}.png")))
        })
    }

    fn switcher_logo(&mut self, index: usize) -> Option<(ImageSurface, bool)> {
        let row = &self.control_windows[index];
        let icon = row.artwork.clone();
        let logo = row.logo.clone();
        if let Some(image) = row.game_id.clone().and_then(|id| self.steam_icon(&id)) {
            return Some((image, true));
        }
        if let Some(image) = logo.and_then(|p| self.art(&p)) {
            return Some((image, false));
        }
        icon.and_then(|p| self.art(&p))
            .map(|art| (art, self.control_windows[index].game))
    }

    // Render the selected badge in front of the animated focus stroke.
    pub(in crate::home) fn switcher_badge(&self, i: usize, Rect(x, y, w, h): Rect) -> Option<Rect> {
        if self.control_panel != Some(Panel::Switcher) || i != self.control_row {
            return None;
        }
        // Two units of padding on each side leave room for the game outline.
        let side = w * 68. / 294.;
        Some(Rect(x + (w - side) / 2., y + h - side / 2., side, side))
    }

    pub(in crate::home) fn paint_switcher_badge(
        &mut self,
        cr: &Context,
        i: usize,
        side: f64,
    ) -> Result<(), Error> {
        self.paint_switcher_logo(cr, i, side / 2., side / 2., side * 32. / 68.)
    }

    fn paint_switcher_logo(
        &mut self,
        cr: &Context,
        index: usize,
        x: f64,
        y: f64,
        r: f64,
    ) -> Result<(), Error> {
        let game = self.control_windows[index].game;
        let art = self.switcher_logo(index);
        cr.save()?;
        cr.translate(x, y);
        if game {
            cr.arc(0., 0., r, 0., TAU);
            cr.set_source_rgb(0.065, 0.075, 0.11);
            cr.fill_preserve()?;
            cr.clip();
        }
        if let Some((icon, cover)) = art {
            let side = if cover || !game { r } else { r * 0.79 };
            image(cr, &icon, (-side, -side, side * 2., side * 2.), cover)?;
        } else {
            let letter = self.control_windows[index]
                .name
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('•');
            tab_label(cr, &letter.to_uppercase().to_string(), (0., 0.), r, 650, WHITE);
        }
        cr.restore()?;
        if !game {
            return Ok(());
        }
        cr.set_source_rgba(1., 1., 1., 0.85);
        cr.set_line_width(2.);
        cr.arc(x, y, r, 0., TAU);
        cr.stroke()
    }

    pub(super) fn paint_switcher_tile(&mut self, cr: &Context, i: usize, live: bool) -> Result<(), Error> {
        let focus = self.switcher_focused(i);
        let game = self.control_windows[i].game;
        let art = self.control_windows[i]
            .artwork
            .clone()
            .filter(|_| !live)
            .and_then(|p| self.art(&p));
        cr.save()?;
        rounded(cr, 0., 0., 294., 294., 16.);
        cr.clip();
        hub_panel_gradient(cr, Rect(0., 0., 294., 294.))?;
        cr.paint()?;
        if live {
            cr.set_source_rgb(0.012, 0.018, 0.032);
            cr.paint()?;
        } else if let Some(art) = art {
            let inset = if game { 0. } else { 61. };
            image(
                cr,
                &art,
                (inset, inset, 294. - 2. * inset, 294. - 2. * inset),
                game,
            )?;
        } else {
            let letter = self.control_windows[i]
                .name
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('•');
            tab_label(
                cr,
                &letter.to_uppercase().to_string(),
                (147., 147.),
                128.,
                680,
                WHITE,
            );
        }
        if !live && !focus {
            cr.set_source_rgba(0.03, 0.05, 0.1, 0.17);
            cr.paint()?;
        }
        cr.restore()?;
        if focus {
            self.focus_ring(cr, Rect(-7., -7., 308., 308.), 22.)?;
        }
        if i != self.control_row {
            if game {
                self.paint_switcher_logo(cr, i, 147., 294., 32.)?;
            }
            bounded_label(cr, &self.control_windows[i].name, (147., 352.), 284., 29., 1);
        }
        Ok(())
    }

    pub(super) fn paint_switcher(&mut self, cr: &Context, layout: Layout) -> Result<(), Error> {
        let (x, y, s) = frame(layout, HEIGHT);
        cr.save()?;
        cr.translate(x, y);
        cr.scale(s, s);
        if self.control_windows.is_empty() {
            self.icon(cr, Control::Switcher.icon(), (438., 197., 120., 120.))?;
            tab_label(cr, "No open games or apps", (WIDTH / 2., 368.), 33., 550, WHITE);
            return cr.restore();
        }
        self.paint_switcher_logo(cr, self.control_row, 40., 49., 39.)?;
        let entry = &self.control_windows[self.control_row];
        short_label(cr, &entry.name, (102., 61.), 745., 35., 680);
        label(
            cr,
            &format!("{}  /  {}", self.control_row + 1, self.control_windows.len()),
            (988., 57.),
            22.,
            490,
            MUTED,
            Align::Right,
        );
        cr.set_source_rgba(1., 1., 1., 0.27);
        cr.rectangle(0., 515., WIDTH, 1.3);
        cr.fill()?;
        let detail = if entry.game {
            "Steam game"
        } else if entry.name == entry.title {
            "App"
        } else {
            &entry.title
        };
        short_label(cr, detail, (2., 583.), 518., 29., 680);
        let confirming = self.switcher_focus == Confirm;
        if confirming {
            label(
                cr,
                "Close this window?  ·  Back to cancel",
                (2., 619.),
                22.,
                470,
                (1., 0.7, 0.67),
                Align::Left,
            );
        } else {
            crate::home::native::ellipsized(cr, entry.status, (2., 619.), 518., 22., 470, 0.8);
        }
        for (rect, caption, active) in [
            (RESUME, "Resume", self.switcher_focus == Resume),
            (
                CLOSE,
                if confirming { "Confirm" } else { "Close" },
                matches!(self.switcher_focus, Close | Confirm),
            ),
        ] {
            let Rect(x, y, w, h) = rect;
            rounded(cr, x, y, w, h, h / 2.);
            if active {
                if confirming {
                    cr.set_source_rgb(1., 0.71, 0.69);
                } else {
                    cr.set_source_rgb(1., 1., 1.);
                }
            } else {
                cr.set_source_rgba(1., 1., 1., 0.13);
            }
            cr.fill()?;
            if active {
                self.focus_ring(cr, Rect(x - 5., y - 5., w + 10., h + 10.), h / 2. + 5.)?;
            }
            tab_label(
                cr,
                caption,
                (x + w / 2., y + h / 2.),
                26.,
                620,
                if active { (0.035, 0.04, 0.07) } else { WHITE },
            );
        }
        cr.restore()
    }

    pub(in crate::home) fn preview_switcher(&mut self, view: &str) {
        self.game = usize::from(!self.games.is_empty());
        self.control = self
            .dock
            .iter()
            .position(|c| *c == Control::Switcher)
            .unwrap_or(1);
        self.open_panel(Panel::Switcher);
        let mut rows = Vec::new();
        if view != "switcher-empty" {
            self.recent_switcher = if view == "switcher-app" {
                self.apps.iter().find(|app| app.image.is_some()).map(|app| Recent::App(app.id.clone()))
            } else {
                self.games.first().map(|game| Recent::Game(game.id.clone()))
            };
            for game in self.games.iter().take(2) {
                rows.push(SwitcherEntry::from_entry(
                    game,
                    &game.label,
                    true,
                    if rows.is_empty() { "Current" } else { "Parked" },
                ));
            }
            for app in self.apps.iter().filter(|app| app.image.is_some()).take(3) {
                rows.push(SwitcherEntry::from_entry(app, &app.label, false, "Running"));
            }
            if rows.is_empty() {
                rows.push(SwitcherEntry::fallback("Browser", "Running"));
            }
        }
        self.set_switcher(rows);
        if view == "switcher-app" {
            self.control_row = self.control_windows.iter().position(|row| !row.game).unwrap_or(0);
        }
        if view == "switcher-close" {
            self.switcher_focus = Confirm;
        }
    }
}

#[cfg(all(test, feature = "udev"))]
mod preview_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_last_buffer_for_parked_games_but_never_preview_a_closing_game() {
        assert!(preview_allowed(Mode::Playing));
        assert!(preview_allowed(Mode::Muted));
        assert!(preview_allowed(Mode::Parked));
        assert!(!preview_allowed(Mode::Closing));
    }

    fn open(count: usize) -> Home {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.swap_confirm = false;
        home.toggle_control();
        home.open_panel(Panel::Switcher);
        home.set_switcher(
            (0..count)
                .map(|i| SwitcherEntry::fallback(&format!("Window {i}"), "Running"))
                .collect(),
        );
        home
    }

    fn fixture(id: &str, path: &str) -> Entry {
        Entry {
            id: id.into(),
            label: id.into(),
            image: Some(path.into()),
            logo: None,
            hero: None,
            description: None,
        }
    }

    #[test]
    fn dock_tracks_successful_opens_and_resumes_independently_of_panel_selection() {
        let mut home = open(2);
        assert!(home.switcher_dock_art().is_none());
        home.games = vec![fixture("42", "cover.png")];
        home.apps = vec![fixture("music.desktop", "app.png")];
        for (path, w) in [("cover.png", 32), ("app.png", 64)] {
            home.art.insert(path.into(), Some(ImageSurface::create(cairo::Format::ARgb32, w, 64).unwrap()));
        }
        // Already at the front of Games, so no disk writes or carousel reorder.
        home.favorites.recent_game = Some("42".into());
        home.promote_recent_game("42");
        let (art, cover) = home.switcher_dock_art().unwrap();
        assert!(cover && art.width() == 32);
        home.remember_switcher_app("music.desktop".into());
        home.press_switcher(Keysym::Right);
        home.press_switcher(Keysym::Escape);
        assert!(home.control_windows.is_empty());
        let (art, cover) = home.switcher_dock_art().unwrap();
        assert!(!cover && art.width() == 64);
        home.promote_recent_game("42");
        assert!(home.switcher_dock_art().unwrap().1);
        home.remember_switcher_app("missing.desktop".into());
        assert!(home.switcher_dock_art().is_none());
    }

    #[test]
    fn dock_focus_only_grows_the_icon_without_filling_its_transparency() {
        let mut home = open(1);
        home.dock = super::super::CONTROL;
        home.apps = vec![fixture("music.desktop", "app.png")];
        home.remember_switcher_app("music.desktop".into());
        let icon = ImageSurface::create(cairo::Format::ARgb32, 64, 64).unwrap();
        let paint = Context::new(&icon).unwrap();
        paint.set_source_rgb(0., 1., 0.);
        paint.rectangle(0., 0., 64., 32.);
        paint.fill().unwrap();
        home.art.insert("app.png".into(), Some(icon));
        let layout = Layout { height: 1800. };
        let (x, y) = layout.control_center(1, home.dock_count());
        for (control, selected) in [(0, false), (1, true)] {
            home.control = control;
            let mut target = ImageSurface::create(cairo::Format::ARgb32, 120, 120).unwrap();
            let cr = Context::new(&target).unwrap();
            cr.translate(60. - x, 60. - y);
            home.paint_control(&cr, layout).unwrap();
            drop(cr);
            let pixels = target.data().unwrap();
            let at = |x: usize, y: usize| {
                let pos: usize = (120 * y + x) * 4;
                u32::from_ne_bytes(pixels[pos..pos + 4].try_into().unwrap())
            };
            assert_eq!(at(60, 44), 0xff00ff00);
            assert_eq!(at(60, 76), 0);
            // On this output, normal symbols extend 31 pixels from center.
            // Recent artwork extends 43 pixels at rest and 54 on focus.
            assert_eq!(at(60, 20), 0xff00ff00);
            assert_eq!(at(60, 11), if selected { 0xff00ff00 } else { 0 });
            assert_eq!(at(60, 3), 0);
        }
    }

    #[test]
    fn badge_straddles_the_bottom_edge_and_accepts_clicks_below_it() {
        let mut home = open(2);
        for game in [false, true] {
            home.control_windows[0].game = game;
            for height in [1200., 1620., 1800.] {
                let layout = Layout { height };
                let tile = home.rail_tiles(layout, None)[0].1;
                let Rect(x, y, w, h) = tile;
                let Rect(a, b, size, _) = home.switcher_badge(0, tile).unwrap();
                assert!((a + size / 2. - (x + w / 2.)).abs() < 1e-6);
                assert!((b + size / 2. - (y + h)).abs() < 1e-6);
                assert!(matches!(
                    home.click_control(layout, a + size / 2., b + size * 0.75),
                    HomeAction::ResumeWindow(0)
                ));
            }
        }
    }

    #[test]
    fn app_badge_preserves_icon_corners_and_transparency() {
        let mut home = open(1);
        let icon = ImageSurface::create(cairo::Format::ARgb32, 64, 64).unwrap();
        let path = PathBuf::from("square-app.png");
        let cr = Context::new(&icon).unwrap();
        cr.set_source_rgb(1., 1., 1.);
        cr.rectangle(0., 0., 64., 32.);
        cr.fill().unwrap();
        home.art.insert(path.clone(), Some(icon));
        home.control_windows[0].artwork = Some(path);
        let mut target = ImageSurface::create(cairo::Format::ARgb32, 68, 68).unwrap();
        home.paint_switcher_badge(&Context::new(&target).unwrap(), 0, 68.)
            .unwrap();
        let pixels = target.data().unwrap();
        let pixel = |x: usize, y: usize| &pixels[(68 * y + x) * 4..(68 * y + x + 1) * 4];
        assert_eq!(pixel(4, 4), &[255; 4]);
        assert_eq!(pixel(34, 54), &[0; 4]);
        assert_eq!(pixel(34, 66), &[0; 4]);
    }

    #[test]
    fn gamepad_scrolls_without_wrapping_and_targets_the_right_window() {
        let mut home = open(7);
        home.reduced_motion = false;
        home.press_gamepad(Keysym::Left);
        assert_eq!(home.control_row, 0);
        for _ in 0..9 {
            home.press_gamepad(Keysym::Right);
        }
        assert!(home.rail_moving(Instant::now()));
        assert_eq!(home.rail_offset(), 3);
        assert!(matches!(
            home.press_gamepad(Keysym::Return),
            HomeAction::ResumeWindow(6)
        ));
        home.press_gamepad(Keysym::Down);
        home.press_gamepad(Keysym::Right);
        home.press_gamepad(Keysym::Return);
        assert_eq!(home.switcher_focus, Confirm);
        home.press_gamepad(Keysym::Escape);
        assert_eq!(home.switcher_focus, Tiles);
        assert_eq!(home.control_panel, Some(Panel::Switcher));
        home.press_gamepad(Keysym::Menu);
        home.press_gamepad(Keysym::Return);
        home.remove_switcher_row(2);
        assert_eq!(home.control_row, 5);
        assert_eq!(home.switcher_focus, Tiles);
        assert!(!home.rail_moving(Instant::now()));
        home.press_gamepad(Keysym::Escape);
        assert_eq!(home.control_panel, None);
    }

    #[test]
    fn short_rows_center_and_click_targets_follow_scale() {
        for count in 1..=4 {
            let mut home = open(count);
            let tiles = home.rail_rects(None);
            let Rect(x, _, _, _) = tiles.first().unwrap().1;
            let Rect(end, _, w, _) = tiles.last().unwrap().1;
            assert!((x - (WIDTH - end - w)).abs() <= 1.);
            for height in [1200., 1620., 1800.] {
                let layout = Layout { height };
                let (ox, oy, s) = frame(layout, HEIGHT);
                let click = |h: &mut Home, Rect(x, y, w, height): Rect| {
                    h.click_control(layout, ox + s * (x + w / 2.), oy + s * (y + height / 2.))
                };
                assert!(
                    matches!(click(&mut home, tiles.last().unwrap().1), HomeAction::ResumeWindow(i) if i==count-1)
                );
                assert!(matches!(click(&mut home,RESUME),HomeAction::ResumeWindow(i) if i==count-1));
                assert!(matches!(click(&mut home, CLOSE), HomeAction::None));
                assert!(matches!(click(&mut home,CLOSE),HomeAction::CloseWindow(i) if i==count-1));
            }
        }
    }

    #[test]
    fn empty_switcher_is_safe_and_closed_windows_do_not_move_music_focus() {
        let mut home = open(1);
        home.remove_switcher_row(0);
        for sym in [Keysym::Right, Keysym::Down, Keysym::Menu, Keysym::Return] {
            assert!(matches!(home.press_control(sym), HomeAction::None));
        }
        assert!(home.rail_rects(None).is_empty());
        home.set_switcher(vec![SwitcherEntry::fallback("App", "Running")]);
        home.preview_music(false);
        home.press_control(Keysym::Right);
        let row = home.control_row;
        home.remove_switcher_row(0);
        assert_eq!(home.control_row, row);
    }
}
