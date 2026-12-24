//! Control Center window carousel. Entries stay in the compositor's stacking
//! order so an action always refers to the same index as switcher_windows.
use super::{
    bounded,
    rail::{frame, HEIGHT, WIDTH},
    Control, Home, HomeAction, Keysym, Layout, Panel, Rect,
};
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
use cairo::{Context, Error};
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

#[derive(Debug)]
pub(crate) struct SwitcherEntry {
    name: String,
    title: String,
    status: &'static str,
    game: bool,
    artwork: Option<PathBuf>,
}

impl SwitcherEntry {
    pub(super) fn fallback(title: &str, status: &'static str) -> Self {
        Self {
            name: title.into(),
            title: title.into(),
            status,
            game: false,
            artwork: None,
        }
    }

    fn from_entry(entry: &Entry, title: &str, game: bool, status: &'static str) -> Self {
        Self {
            name: entry.label.clone(),
            title: if game { entry.label.clone() } else { title.into() },
            status,
            game,
            artwork: entry.image.clone(),
        }
    }
}

const RESUME: Rect = Rect(560., 551., 218., 74.);
const CLOSE: Rect = Rect(796., 551., 198., 74.);
const WHITE: (f64, f64, f64) = (1., 1., 1.);
const MUTED: (f64, f64, f64) = (0.76, 0.79, 0.85);

impl Home {
    pub(crate) fn switcher_entry(
        &self,
        id: &Identity,
        game: Option<&str>,
        status: &'static str,
    ) -> SwitcherEntry {
        let entry = if let Some(app_id) = game {
            self.games
                .iter()
                .chain(&self.library.games)
                .find(|e| e.id == app_id)
        } else {
            self.apps.iter().chain(&self.library.apps).find(|e| {
                let name = e.id.trim_end_matches(".desktop").rsplit('.').next();
                id.matches_desktop(&e.id, name) || id.matches_desktop(&e.id, Some(&e.label))
            })
        };
        if let Some(entry) = entry {
            SwitcherEntry::from_entry(entry, id.label(), game.is_some(), status)
        } else {
            SwitcherEntry {
                game: game.is_some(),
                ..SwitcherEntry::fallback(id.label(), status)
            }
        }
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

    pub(super) fn paint_switcher_tile(&mut self, cr: &Context, i: usize) -> Result<(), Error> {
        let focus = self.switcher_focused(i);
        let game = self.control_windows[i].game;
        let art = self.control_windows[i].artwork.clone().and_then(|p| self.art(&p));
        let entry = &self.control_windows[i];
        cr.save()?;
        rounded(cr, 0., 0., 294., 294., 16.);
        cr.clip();
        hub_panel_gradient(cr, Rect(0., 0., 294., 294.))?;
        cr.paint()?;
        if let Some(art) = art {
            let inset = if game { 0. } else { 61. };
            image(
                cr,
                &art,
                (inset, inset, 294. - 2. * inset, 294. - 2. * inset),
                game,
            )?;
        } else {
            let letter = entry.name.chars().find(|c| c.is_alphanumeric()).unwrap_or('•');
            tab_label(
                cr,
                &letter.to_uppercase().to_string(),
                (147., 147.),
                128.,
                680,
                WHITE,
            );
        }
        if !focus {
            cr.set_source_rgba(0.03, 0.05, 0.1, 0.17);
            cr.paint()?;
        }
        cr.restore()?;
        if focus {
            self.focus_ring(cr, Rect(-7., -7., 308., 308.), 22.)?;
            cr.set_source_rgb(0.96, 0.97, 1.);
            cr.arc(250., 250., 27., 0., TAU);
            cr.fill()?;
            cr.set_source_rgb(0.035, 0.04, 0.07);
            cr.move_to(243., 238.);
            cr.line_to(263., 250.);
            cr.line_to(243., 262.);
            cr.close_path();
            cr.fill()?;
        }
        if i == self.control_row {
            let color = match entry.status {
                "Current" => (0.50, 0.97, 0.77),
                "Running" => (0.70, 0.84, 1.),
                _ => MUTED,
            };
            tab_label(cr, entry.status, (147., 331.), 25., 550, color);
        } else {
            bounded_label(cr, &entry.name, (147., 331.), 284., 29., 1);
        }
        Ok(())
    }

    pub(super) fn paint_switcher(&mut self, cr: &Context, layout: Layout) -> Result<(), Error> {
        let (x, y, s) = frame(layout, HEIGHT);
        cr.save()?;
        cr.translate(x, y);
        cr.scale(s, s);
        self.icon(cr, Control::Switcher.icon(), (-3., 20., 58., 58.))?;
        label(cr, "Switcher", (64., 60.), 33., 720, WHITE, Align::Left);
        cr.set_source_rgba(1., 1., 1., 0.4);
        cr.rectangle(228., 33., 1.5, 32.);
        cr.fill()?;
        label(cr, "Games and apps", (250., 59.), 30., 460, WHITE, Align::Left);
        let Some(entry) = self.control_windows.get(self.control_row) else {
            self.icon(cr, Control::Switcher.icon(), (438., 197., 120., 120.))?;
            tab_label(cr, "No open games or apps", (WIDTH / 2., 368.), 33., 550, WHITE);
            return cr.restore();
        };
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
        short_label(cr, &entry.title, (2., 583.), 518., 29., 680);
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
            let subtitle = if entry.game {
                "Steam game"
            } else if entry.name == entry.title {
                "App"
            } else {
                &entry.name
            };
            crate::home::native::ellipsized(cr, subtitle, (2., 619.), 518., 22., 470, 0.8);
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
        if view == "switcher-close" {
            self.switcher_focus = Confirm;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
