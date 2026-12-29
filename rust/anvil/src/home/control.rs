mod create;
mod dock;
mod live;
mod music;
mod rail;
pub(super) mod sheet;
mod switcher;
pub(super) use rail::{RailMotion, RailKey};
pub(super) use switcher::{Recent, SwitcherEntry, SwitcherFocus};
pub(super) use music::MusicCarousel;
pub(super) use live::LiveCard;

use std::time::Instant;

use cairo::{Context, LinearGradient, RadialGradient};
use smithay::input::keyboard::Keysym;

use super::{
    bounded,
    native::{label, Align},
    services::{Audio, Request},
    visual::{hub_panel_gradient, orbit, paint_hub_panel, Layout, Rect, DESIGN_WIDTH},
    Home, HomeAction,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Home,
    Switcher,
    Notifications,
    GameBase,
    Music,
    Sound,
    Microphone,
    Accessories,
    Profile,
    Power,
}

pub(super) const CONTROL: [Control; 10] = [
    Control::Home,
    Control::Switcher,
    Control::Notifications,
    Control::GameBase,
    Control::Music,
    Control::Sound,
    Control::Microphone,
    Control::Accessories,
    Control::Profile,
    Control::Power,
];

impl Control {
    fn caption(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Switcher => "Switcher",
            Self::Notifications => "Notifications",
            Self::GameBase => "Game Base",
            Self::Music => "Music",
            Self::Sound => "Sound",
            Self::Microphone => "Mic",
            Self::Accessories => "Accessories",
            Self::Profile => "Profile",
            Self::Power => "Power",
        }
    }

    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::Home => "icons/control_center/cc-home.svg",
            Self::Switcher => "icons/control_center/cc-storage.svg",
            Self::Notifications => "icons/control_center/cc-notifications.svg",
            Self::GameBase => "icons/control_center/cc-friends.svg",
            Self::Music => "icons/control_center/cc-music.svg",
            Self::Sound => "icons/control_center/cc-volume.svg",
            Self::Microphone => "icons/control_center/cc-microphone.svg",
            Self::Accessories => "icons/control_center/cc-controller.svg",
            Self::Profile => "icons/control_center/cc-profile.svg",
            Self::Power => "icons/control_center/cc-power.svg",
        }
    }
}

pub(super) const CAPTURE_ICON: &str = "icons/control_center/cc-create.svg";

pub(super) fn parse_order(raw: &str) -> Option<[Control; CONTROL.len()]> {
    const DOWNLOADS: &str = "icons/control_center/cc-downloads.svg";
    let custom = raw.strip_prefix("dock-v2 ");
    let mut names: Vec<_> = custom.unwrap_or(raw).split_whitespace().collect();
    // In saved eleven-icon layouts, Game Base takes Create's slot. Keep
    // the relative order of the other controls, including custom moves.
    if names.len() == CONTROL.len() + 1 {
        let middle = &mut names[1..CONTROL.len()];
        let downloads = middle.iter().position(|&name| name == DOWNLOADS)?;
        let create = middle.iter().position(|&name| name == CAPTURE_ICON)?;
        middle[create] = Control::GameBase.icon();
        names.remove(downloads + 1);
    }
    let mut order = CONTROL;
    if names.len() != order.len() {
        return None;
    }
    for (item, name) in order.iter_mut().zip(names) {
        *item = match name {
            "icons/control_center/cc-profile.png" => Control::Profile,
            _ => CONTROL.into_iter().find(|candidate| candidate.icon() == name)?,
        };
    }
    (order[0] == Control::Home && (custom.is_some() || order.last() == Some(&Control::Power))
        && CONTROL.iter().all(|item| order.contains(item))).then_some(order)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    Audio(Audio),
    Switcher,
    Music,
    Accessories,
    Notifications,
    Profile,
    Create,
    Gallery,
}

// Screen order, independent of the existing action IDs.
const CREATE_ORDER: [usize; 6] = [4, 3, 0, 1, 2, 5];

const ON_WHITE: (f64, f64, f64) = (0.08, 0.11, 0.16);
const ON_PANEL: (f64, f64, f64) = (0.95, 0.96, 1.0);

const POWER_ACTIONS: [&str; 4] = ["Log Out", "Shut Down", "Suspend", "Cancel"];
const CONTROL_CENTER_Y: f64 = 1685.;
// Dock artwork uses a common 100-unit canvas, with 280 units between centers.
const CONTROL_PITCH: f64 = 171.6;
const CONTROL_FOCUS_RADIUS: f64 = 72.;
const CONTROL_SCRIM_HEIGHT: f64 = 244.;

#[derive(Clone, Copy)]
pub(super) enum VignetteEdge {
    Top,
    Left,
    Right,
}

impl VignetteEdge {
    pub(super) const ALL: [Self; 3] = [Self::Top, Self::Left, Self::Right];

    pub(super) fn bounds(self, layout: Layout) -> Rect {
        let side = DESIGN_WIDTH * 0.08;
        match self {
            Self::Top => Rect(0.0, 0.0, DESIGN_WIDTH, layout.height * 0.065),
            Self::Left => Rect(0.0, 0.0, side, layout.height),
            Self::Right => Rect(DESIGN_WIDTH - side, 0.0, side, layout.height),
        }
    }

    pub(super) fn paint(self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let Rect(x, y, width, height) = self.bounds(layout);
        let (gradient, opacity) = match self {
            Self::Top => (LinearGradient::new(0.0, 0.0, 0.0, height), 0.29),
            Self::Left => (LinearGradient::new(0.0, 0.0, width, 0.0), 0.40),
            Self::Right => (LinearGradient::new(x + width, 0.0, x, 0.0), 0.40),
        };
        gradient.add_color_stop_rgba(0.0, 0.0, 0.0, 0.0, opacity);
        gradient.add_color_stop_rgba(0.32, 0.0, 0.0, 0.0, opacity * 0.65);
        gradient.add_color_stop_rgba(0.70, 0.0, 0.0, 0.0, opacity * 0.13);
        gradient.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 0.0);
        cr.set_source(&gradient)?;
        cr.rectangle(x, y, width, height);
        cr.fill()?;

        let corner_x = match self {
            Self::Top => return Ok(()),
            Self::Left => 0.0,
            Self::Right => DESIGN_WIDTH,
        };
        let corner = RadialGradient::new(0.0, 0.0, 0.0, 0.0, 0.0, 1.0);
        corner.add_color_stop_rgba(0.0, 0.0, 0.0, 0.0, 0.35);
        corner.add_color_stop_rgba(0.45, 0.0, 0.0, 0.0, 0.23);
        corner.add_color_stop_rgba(0.8, 0.0, 0.0, 0.0, 0.04);
        corner.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 0.0);
        for corner_y in [0.0, layout.height] {
            cr.save()?;
            cr.translate(corner_x, corner_y);
            cr.scale(width, layout.height * 0.15);
            cr.set_source(&corner)?;
            cr.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
            cr.fill()?;
            cr.restore()?;
        }
        Ok(())
    }
}

impl Layout {
    fn control_unit(self) -> f64 {
        (CONTROL_PITCH / 280.).min(self.y(0.68))
    }

    fn control_center(self, index: usize, count: usize) -> (f64, f64) {
        let offset = index as f64 - (count - 1) as f64 / 2.0;
        (DESIGN_WIDTH / 2.0 - 1.0 + offset * CONTROL_PITCH, self.y(CONTROL_CENTER_Y))
    }

    fn control_cell(self, index: usize, count: usize) -> Rect {
        let (x, _) = self.control_center(index, count);
        let top = self.control_top();
        Rect(x - CONTROL_PITCH / 2., top, CONTROL_PITCH, self.height - top)
    }

    pub(super) fn control_top(self) -> f64 {
        self.y(CONTROL_CENTER_Y - 51.) - self.control_unit() * CONTROL_FOCUS_RADIUS
    }

    pub(super) fn control_scrim_top(self) -> f64 {
        self.height - self.y(CONTROL_SCRIM_HEIGHT)
    }
}

impl Home {
    pub(super) fn cancel_dock_edit(&mut self) {
        if let Some((order, index)) = self.editing_dock.take() {
            self.hidden_cursor = None;
            self.dock = order;
            self.control = index;
        }
    }

    pub(super) fn click_control(&mut self, layout: Layout, x: f64, y: f64) -> HomeAction {
        if self.editing_dock.is_some() {
            self.click_dock_editor(layout, x, y);
            return HomeAction::None;
        }
        if self.control_panel.is_some() {
            return self.click_panel(layout, x, y);
        }
        if self.control_power.is_some() {
            let (x, y) = sheet::local(layout, self.sheet_height(), x, y);
            if let Some(index) =
                (0..POWER_ACTIONS.len()).find(|&i| sheet::power_rect(i).contains(x, y))
            {
                return self.activate_power(index);
            }
            self.control_power = None;
            self.changed();
            return HomeAction::None;
        }
        if let Some(index) = (0..self.dock_count()).find(|&i| layout.control_cell(i, self.dock_count()).contains(x, y)) {
            self.control = index;
            self.select_live(None);
            self.changed();
            return self.activate_control();
        }
        if let Some(action) = self.click_live(layout, x, y) { return action; }
        HomeAction::ToggleControl
    }

    pub(super) fn press_control(&mut self, sym: Keysym) -> HomeAction {
        if sym == Keysym::F1 {
            return HomeAction::ToggleControl;
        }
        if self.editing_dock.is_some() {
            self.edit_dock(sym);
            return HomeAction::None;
        }
        if self.control_panel.is_some() {
            return self.press_panel(sym);
        }
        if self.live_card.is_some() && self.live_focus().is_none() {
            self.select_live(None);
            self.changed();
            if matches!(sym, Keysym::Return | Keysym::KP_Enter | Keysym::space) {
                return HomeAction::None;
            }
        }
        if let Some(index) = self.control_power {
            match sym {
                Keysym::Escape => self.control_power = None,
                Keysym::Up | Keysym::Left => {
                    self.control_power = Some(bounded(index, -1, POWER_ACTIONS.len()))
                }
                Keysym::Down | Keysym::Right => {
                    self.control_power = Some(bounded(index, 1, POWER_ACTIONS.len()))
                }
                Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                    return self.activate_power(index)
                }
                _ => return HomeAction::None,
            }
        } else {
            match sym {
                Keysym::Escape => {
                    if self.live_focus().is_none() {
                        return HomeAction::ToggleControl;
                    }
                    self.select_live(None);
                }
                Keysym::Menu if self.live_focus().is_none() => {
                    let previous = (self.dock, self.control);
                    self.control = self.control.clamp(1, self.dock_count().saturating_sub(2).max(1));
                    if self.dock_count() == 2 { self.hidden_cursor = Some(2); }
                    self.editing_dock = Some(previous);
                    self.panel_opened = Some(Instant::now());
                }
                Keysym::Up => self.focus_nearest(),
                Keysym::Down => self.select_live(None),
                Keysym::Left | Keysym::Right if self.live_focus().is_some() => {
                    self.step_live(sym == Keysym::Left);
                }
                Keysym::Left | Keysym::Right => {
                    let delta = if sym == Keysym::Left { -1 } else { 1 };
                    self.control = bounded(self.control, delta, self.dock_count());
                    self.notice = None;
                }
                Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                    if let Some(card) = self.live_focus() {
                        return self.activate_live(card);
                    }
                    return self.activate_control();
                }
                _ => return HomeAction::None,
            }
        }
        self.changed();
        HomeAction::None
    }

    fn activate_control(&mut self) -> HomeAction {
        let item = self.dock[self.control];
        match item {
            Control::Home => return HomeAction::ShowHome,
            Control::Switcher => {
                self.open_panel(Panel::Switcher);
                return HomeAction::RefreshSwitcher;
            }
            Control::Notifications => self.open_panel(Panel::Notifications),
            Control::Music => self.open_panel(Panel::Music),
            Control::Sound => self.open_panel(Panel::Audio(Audio::Output)),
            Control::Microphone => self.open_panel(Panel::Audio(Audio::Input)),
            Control::Accessories => self.open_panel(Panel::Accessories),
            Control::Power => { self.panel_opened = Some(Instant::now()); self.control_power = Some(0); },
            Control::GameBase => return HomeAction::SteamPage("steam://open/friends".into()),
            Control::Profile => self.open_panel(Panel::Profile),
        }
        self.changed();
        HomeAction::None
    }

    fn activate_power(&mut self, index: usize) -> HomeAction {
        if index == 0 { self.cue(super::Cue::Logout); }
        self.control_power = None;
        self.changed();
        match index {
            0 => HomeAction::Quit,
            1 => HomeAction::run("systemctl", &["poweroff"]),
            2 => HomeAction::Suspend,
            _ => HomeAction::None,
        }
    }

    pub(super) fn paint_control_scrim(
        &self,
        cr: &Context,
        layout: Layout,
    ) -> Result<(), cairo::Error> {
        let top = layout.control_scrim_top();
        let height = layout.height - top;
        let dock = layout.y(76.) / height;
        let gradient = LinearGradient::new(0.0, top, 0.0, layout.height);
        gradient.add_color_stop_rgba(0.0, 0.0, 0.0, 0.0, 0.0);
        gradient.add_color_stop_rgba(dock * 0.22, 0.0, 0.0, 0.0, 0.12);
        gradient.add_color_stop_rgba(dock * 0.78, 0.0, 0.0, 0.0, 0.84);
        gradient.add_color_stop_rgba(dock, 0.0, 0.0, 0.0, 0.96);
        gradient.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, 1.0);
        cr.set_source(&gradient)?;
        cr.rectangle(0.0, top, DESIGN_WIDTH, height);
        cr.fill()
    }

    fn paint_control_icon(
        &mut self,
        cr: &Context,
        item: Control,
        selected: bool,
    ) -> Result<(), cairo::Error> {
        // Switcher keeps the original artwork and grows in place, even when
        // its fallback glyph is the only image available.
        if item == Control::Switcher {
            if selected {
                cr.scale(1.25, 1.25);
            }
            if let Some((art, cover)) = self.switcher_dock_art() {
                // Give cover art more room than a monochrome symbol. Scale
                // about the existing center, leaving the hit target unchanged.
                cr.scale(1.4, 1.4);
                if cover {
                    super::rounded(cr, -50., -50., 100., 100., 14.);
                    cr.clip();
                }
                return super::image(cr, &art, (-50., -50., 100., 100.), cover);
            }
        }
        let selected = selected && item != Control::Switcher;
        let fallback = self.asset(item.icon());
        if item == Control::Profile && self.profile != fallback {
            if let Some(photo) = self.art(&self.profile.clone()) {
                cr.arc(0., 0., 60., 0., std::f64::consts::TAU);
                cr.clip();
                return super::image(cr, &photo, (-60., -60., 120., 120.), true);
            }
        }

        let Some(art) = self.art(&fallback) else { return Ok(()) };
        let connected = item == Control::Accessories && self.devices.count > 0;
        let ink = if selected { 0. } else { 1. };
        // The same alpha mask preserves cutouts in both focus states.
        cr.save()?;
        cr.translate(-50., if connected { -36. } else { -50. });
        cr.scale(100. / f64::from(art.width()), 100. / f64::from(art.height()));
        cr.set_source_rgba(ink, ink, ink, if selected { 1. } else { 0.9 });
        cr.mask_surface(&art, 0., 0.)?;
        cr.restore()?;

        if connected {
            super::native::tab_label(cr, &self.devices.count.to_string(), (0., -30.), 30.,
                700, (ink, ink, ink));
            if let Some(percent) = self.status.battery {
                // The battery sits just outside the focus disk on the dark scrim.
                if selected {
                    cr.translate(25., 0.);
                }
                cr.set_source_rgb(1., 1., 1.);
                super::rounded(cr, 66., 34., 56., 36., 2.);
                cr.set_line_width(4.);
                cr.stroke()?;
                super::rounded(cr, 56., 44., 10., 16., 2.);
                for bar in 0..(u16::from(percent.min(100)) * 3).div_ceil(100) {
                    cr.rectangle(106. - 16. * f64::from(bar), 41., 11., 22.);
                }
                cr.fill()?;
            }
        } else if item == Control::Notifications && self.notifications_unread {
            let offset = if selected { 74. } else { 52. };
            cr.arc(offset, -offset, 12.5, 0., std::f64::consts::TAU);
            cr.set_source_rgb(0.17, 0.65, 1.);
            cr.fill()?;
        }
        Ok(())
    }

    pub(super) fn paint_control(
        &mut self,
        cr: &Context,
        layout: Layout,
    ) -> Result<(), cairo::Error> {
        if self.capture_panel_open() {
            return Ok(());
        }
        let unit = layout.control_unit();
        let radius = unit * CONTROL_FOCUS_RADIUS;
        for (index, item) in self.dock.into_iter().take(self.dock_count()).enumerate() {
            let (x, y) = layout.control_center(index, self.dock_count());
            let selected = index == self.control && self.live_focus().is_none() && self.hidden_cursor.is_none();
            if selected {
                if self.control_power.is_none() && self.control_panel.is_none() && self.editing_dock.is_none() {
                    label(cr, item.caption(), (x, y - radius - layout.y(19.)), layout.y(36.),
                        400, ON_PANEL, Align::Center);
                }
                if item != Control::Switcher {
                    cr.arc(x, y, radius, 0.0, std::f64::consts::TAU);
                    cr.set_source_rgba(0.91, 0.93, 0.97, 0.98);
                    cr.fill()?;
                    if !self.panel_hides_details() || self.editing_dock.is_some() {
                        let r = radius + 10. * unit;
                        orbit(cr, Rect(x - r, y - r, 2. * r, 2. * r), r)?;
                    }
                }
            }
            cr.save()?;
            cr.translate(x, y);
            cr.scale(unit, unit);
            self.paint_control_icon(cr, item, selected)?;
            cr.restore()?;
        }
        Ok(())
    }
}

impl Home {
    pub(crate) fn control_open(&self) -> bool {
        self.overlay == super::Overlay::Control
    }

    pub(super) fn control_progress(&self, now: Instant) -> f64 {
        if self.reduced_motion {
            return 1.0;
        }
        self.control_opened.map_or(1.0, |start| {
            let progress =
                (now.saturating_duration_since(start).as_secs_f64() / 0.27).clamp(0.0, 1.0);
            1.0 - (1.0 - progress).powi(3)
        })
    }

    pub(super) fn panel_progress(&self, now: Instant) -> f64 {
        if self.reduced_motion || !self.panel_hides_details() {
            return 1.;
        }
        self.panel_opened.map_or(1., |start| {
            let t = (now.saturating_duration_since(start).as_secs_f64() / 0.22).min(1.);
            1. - (1. - t).powi(3)
        })
    }

    pub(super) fn watch_services(&self, active: bool) {
        if let Some(worker) = &self.service_requests {
            let _ = worker.send(Request::Watch(active));
        }
    }

    pub(super) fn preview_controller_panel(&mut self) {
        self.control = self.dock.iter().position(|&c| c == Control::Accessories).unwrap_or_default();
        self.open_panel(Panel::Accessories);
    }

    fn open_panel(&mut self, panel: Panel) {
        self.cancel_dock_edit();
        self.panel_opened = Some(Instant::now());
        self.rail_motion = None;
        self.switcher_focus = SwitcherFocus::Tiles;
        if panel == Panel::Notifications {
            self.notifications_unread = false;
        }
        if panel == Panel::Music { self.spotify_library.preview_playlists(); }
        self.control_panel = Some(panel);
        self.control_parent = None;
        self.control_row = if panel == Panel::Music { self.enter_music() } else { 0 };
        self.control_message = None;
        self.changed();
    }

    pub(super) fn panel_hides_details(&self) -> bool {
        self.control_panel.is_some() || self.control_power.is_some() || self.editing_dock.is_some()
    }

    fn capture_panel_open(&self) -> bool {
        matches!(self.control_panel, Some(Panel::Create | Panel::Gallery))
    }

    pub(crate) fn open_create(&mut self) {
        if self.control_panel != Some(Panel::Create) && self.control_opened.is_some_and(|t|
            t.elapsed() > std::time::Duration::from_millis(250)) {
            self.cue(super::Cue::Select);
        }
        self.close_guide_device();
        self.control_power = None;
        self.select_live(None);
        self.share_draft = None;
        self.cancel_share();
        self.open_panel(Panel::Create);
    }

    pub(super) fn notify(&mut self, message: &str, cue: super::Cue) {
        self.record_notification(message);
        if self.do_not_disturb || !self.audio_active {
            return;
        }
        self.cue(cue);
        self.changed();
        self.banner = Some((message.to_owned(), Instant::now(), self.version));
    }

    pub(super) fn banner_alpha(&self, now: Instant) -> Option<f64> {
        let (_, start, _) = self.banner.as_ref()?;
        let t = now.saturating_duration_since(*start).as_secs_f64();
        if self.do_not_disturb || t >= 3.6 {
            return None;
        }
        Some(if self.reduced_motion { 1. } else { (t / 0.18).min((3.6 - t) / 0.25).min(1.) })
    }

    pub(super) fn paint_banner(&self, cr: &Context, rect: Rect, message: &str) -> Result<(), cairo::Error> {
        let Rect(x, y, w, h) = rect;
        paint_hub_panel(cr, rect, 24.)?;
        card_line(cr, message, Rect(x + 32., y + h * 0.62, w - 64., h), 33., ON_PANEL, Align::Left)
    }

    pub(super) fn record_notification(&mut self, message: &str) {
        self.push_notice(message, None);
    }

    pub(super) fn record_capture(&mut self, message: &str, path: std::path::PathBuf) {
        self.push_notice(message, Some(path));
    }

    fn push_notice(&mut self, message: &str, capture: Option<std::path::PathBuf>) {
        if self.notifications.front().is_some_and(|last| last.text == message && last.capture == capture) {
            return;
        }
        let reading = self.control_panel == Some(Panel::Notifications);
        self.notifications_unread = !reading;
        if reading && self.control_row > 0 {
            self.control_row = if self.control_row == 20 { 0 } else { self.control_row + 1 };
        }
        if self.control_parent == Some(Panel::Notifications) && self.notification_return > 0 {
            self.notification_return = if self.notification_return == 20 { 0 } else { self.notification_return + 1 };
        }
        self.notifications.push_front(super::notifications::Notice { text: message.into(), capture });
        self.notifications.truncate(20);
        self.changed();
    }

    pub(super) fn control_error(&mut self, error: &str) {
        self.cue(super::Cue::Error);
        self.record_notification(error);
        if self.control_open() {
            self.control_message = Some(error.to_owned());
            self.changed();
        }
    }

    fn panel_rows(&self, panel: Panel) -> usize {
        match panel {
            Panel::Audio(kind) => self.services.devices(kind).len(),
            Panel::Switcher => self.control_windows.len(),
            Panel::Music => 0, // Music handles its own controls.
            Panel::Profile => 2,
            Panel::Accessories => 1,
            Panel::Notifications => self.notifications.len() + 1,
            Panel::Create => CREATE_ORDER.len(),
            Panel::Gallery => self.hubs.media.len(),
        }
    }

    fn panel_start(&self, count: usize) -> usize {
        self.control_row
            .min(count.saturating_sub(1))
            .saturating_sub(sheet::ROWS - 1)
    }

    fn click_panel(&mut self, layout: Layout, x: f64, y: f64) -> HomeAction {
        let panel = self.control_panel.expect("open panel");
        if panel == Panel::Switcher { return self.click_switcher(layout, x, y); }
        if panel == Panel::Music { return self.click_music(layout, x, y); }
        let height = self.sheet_height();
        let (x, y) = sheet::local(layout, height, x, y);
        if panel == Panel::Create {
            if self.share_draft.is_some() { return self.click_shortcuts(x, y); }
            for (slot, action) in CREATE_ORDER.into_iter().enumerate() {
                if sheet::create_rect(slot).contains(x, y) {
                    self.control_row = action;
                    self.changed();
                    return self.press_panel(Keysym::Return);
                }
            }
            return self.press_panel(Keysym::Escape);
        }
        if panel == Panel::Gallery {
            let (left, width) = (0., rail::WIDTH);
            if !Rect(left, 0., width, height).contains(x, y) {
                return self.press_panel(Keysym::Escape);
            }
            return self.press_panel(if x < left + width * 0.20 {
                Keysym::Left
            } else if x > left + width * 0.80 {
                Keysym::Right
            } else {
                Keysym::Return
            });
        }
        let count = self.panel_rows(panel);
        let start = self.panel_start(count);
        if let Some(slot) = (0..count.saturating_sub(start).min(sheet::ROWS))
            .find(|&slot| sheet::row(slot).contains(x, y))
        {
            self.control_row = start + slot;
            self.changed();
            let rect = sheet::row(slot);
            if let Panel::Audio(kind) = panel {
                if let Some(target) = sheet::volume_at(x, rect) {
                    let device = &self.services.devices(kind)[self.control_row];
                    let delta = i32::from(target) - i32::from(device.volume);
                    if delta != 0 {
                        self.cue(super::Cue::Slider);
                        self.send_service(Request::Volume(kind, device.id.clone(), delta.max(-127) as i8));
                    }
                    return HomeAction::None;
                }
                return self.press_panel(sheet::levels(x, y, rect));
            }
            return self.press_panel(Keysym::Return);
        }
        if !Rect(0., 0., rail::WIDTH, height).contains(x, y) {
            return self.press_panel(Keysym::Escape);
        }
        HomeAction::None
    }

    fn press_panel(&mut self, sym: Keysym) -> HomeAction {
        let panel = self.control_panel.expect("open panel");
        if panel == Panel::Switcher { return self.press_switcher(sym); }
        if panel == Panel::Create && self.share_draft.is_some() { return self.edit_shortcuts(sym); }
        if panel == Panel::Music && (sym != Keysym::Escape || self.spotify_library.open()) {
            return self.press_music(sym);
        }
        let count = self.panel_rows(panel);
        self.control_row = self.control_row.min(count.saturating_sub(1));
        let index = self.control_row;
        let confirm = matches!(sym, Keysym::Return | Keysym::KP_Enter | Keysym::space);
        match sym {
            Keysym::Escape => {
                self.control_panel = self.control_parent.take();
                self.control_row = match self.control_panel {
                    Some(Panel::Create) => 4,
                    Some(Panel::Notifications) => self.notification_return.min(self.notifications.len()),
                    _ => 0,
                };
            }
            Keysym::Left | Keysym::Right | Keysym::Up | Keysym::Down if panel == Panel::Create => {
                let slot = CREATE_ORDER.iter().position(|&action| action == index).unwrap_or(2);
                let delta = if matches!(sym, Keysym::Left | Keysym::Up) { -1 } else { 1 };
                self.control_row = CREATE_ORDER[bounded(slot, delta, CREATE_ORDER.len())];
            }
            Keysym::Left | Keysym::Right if panel == Panel::Gallery => {
                self.control_row = bounded(index, if sym == Keysym::Left { -1 } else { 1 }, count);
            }
            Keysym::Up | Keysym::Down => {
                let delta = if sym == Keysym::Up { -1 } else { 1 };
                self.control_row = bounded(index, delta, count);
            }
            _ => match panel {
                Panel::Audio(kind) => {
                    if let Some(device) = self.services.devices(kind).get(index) {
                        let id = device.id.clone();
                        let request = match sym {
                            Keysym::Left if device.volume != 0 => {
                                Some(Request::Volume(kind, id, -5))
                            }
                            Keysym::Right if device.volume < 100 => Some(Request::Volume(
                                kind,
                                id,
                                (100 - device.volume).min(5) as i8,
                            )),
                            Keysym::Menu => Some(Request::Mute(kind, id)),
                            _ if confirm => Some(Request::Select(kind, id)),
                            _ => None,
                        };
                        if let Some(request) = request {
                            if matches!(request, Request::Volume(..)) {
                                self.cue(super::Cue::Slider);
                            } else if matches!(request, Request::Mute(..)) {
                                self.cue(super::Cue::switch(!device.muted));
                            }
                            self.send_service(request);
                        }
                    }
                }
                Panel::Create if confirm => {
                    use crate::recording::RecordingAction;
                    match index {
                        0 => return HomeAction::Capture,
                        1 => return HomeAction::Recording(RecordingAction::Manual),
                        2 => return HomeAction::Recording(RecordingAction::Replay),
                        3 => return HomeAction::Recording(RecordingAction::SaveRecent),
                        5 => {
                            self.cancel_share();
                            self.share_draft = Some(self.share_console);
                        }
                        _ => {
                            self.open_panel(Panel::Gallery);
                            self.control_parent = Some(Panel::Create);
                        }
                    }
                }
                Panel::Gallery if confirm => {
                    if let Some(item) = self.hubs.media.get(index).filter(|item| item.video) {
                        return HomeAction::PlayCapture(item.path.clone());
                    }
                }
                Panel::Notifications if confirm && index == 0 => {
                    self.do_not_disturb = !self.do_not_disturb;
                    self.banner = None;
                    self.persist_toggle("do_not_disturb", self.do_not_disturb);
                }
                Panel::Notifications if confirm && index > 0 => {
                    let Some(path) = &self.notifications[index - 1].capture else { return HomeAction::None };
                    let Some(row) = self.hubs.media.iter().position(|m| &m.path == path) else {
                        self.control_message = Some("Capture unavailable in Media Gallery".into());
                        self.changed();
                        return HomeAction::None;
                    };
                    self.notification_return = index;
                    self.open_panel(Panel::Gallery);
                    self.control_row = row;
                    self.control_parent = Some(Panel::Notifications);
                }
                Panel::Notifications if sym == Keysym::Menu && index > 0 => {
                    self.notifications.remove(index - 1);
                    self.control_row = index.min(self.notifications.len());
                }
                Panel::Accessories if confirm => self.open_guide_bluetooth(),
                Panel::Profile if confirm => match index {
                    0 => return HomeAction::SteamPage("steam://openurl/https://steamcommunity.com/my/".into()),
                    _ => {
                        self.control_panel = None;
                        self.control = self.dock_count() - 1;
                        self.control_power = Some(0);
                    }
                },
                _ => return HomeAction::None,
            },
        }
        self.control_message = None;
        self.changed();
        HomeAction::None
    }

    pub(crate) fn pause_red(&self) {
        self.send_service(Request::PauseRed);
    }

    fn send_service(&self, request: Request) {
        if let Some(worker) = &self.service_requests {
            let _ = worker.send(request);
        }
    }

    pub(super) fn has_control_panel(&self) -> bool {
        self.panel_hides_details() || self.showing_live_cards()
    }

    pub(super) fn panel_top(&self, layout: Layout) -> f64 {
        match self.control_panel {
            Some(Panel::Music) => self.music_top(layout),
            Some(Panel::Switcher) => rail::frame(layout, rail::HEIGHT).1 - 3.,
            _ if self.panel_hides_details() => rail::frame(layout, self.sheet_height()).1 - 4.,
            _ => self.live_top(layout),
        }
    }

    pub(super) fn paint_control_panel(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        match self.control_panel {
            Some(Panel::Switcher) => self.paint_switcher(cr, layout),
            Some(Panel::Music) => self.paint_music(cr, layout),
            _ if self.panel_hides_details() => self.paint_sheet(cr, layout),
            _ => self.paint_live(cr, layout),
        }
    }

    fn paint_card(&self, cr: &Context, x: f64, y: f64, w: f64, h: f64) -> Result<(), cairo::Error> {
        super::rounded(cr, x, y, w, h, 30.0);
        if self.high_contrast {
            cr.set_source_rgb(0.017, 0.020, 0.026);
        } else {
            hub_panel_gradient(cr, Rect(x, y, w, h))?;
        }
        cr.fill_preserve()?;
        cr.set_source_rgba(0.65, 0.72, 0.84, 0.26);
        cr.set_line_width(2.0);
        cr.stroke()
    }
}

fn card_line(
    cr: &Context,
    message: &str,
    Rect(x, baseline, width, height): Rect,
    size: f64,
    color: (f64, f64, f64),
    alignment: Align,
) -> Result<(), cairo::Error> {
    cr.save()?;
    cr.rectangle(x, baseline - height, width, height + size * 0.30);
    cr.clip();
    label(cr, message, (x, baseline), size, 500, color, alignment);
    cr.restore()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_symbols_invert_without_losing_their_cutouts() {
        let mut home = Home::new_before_catalog();
        home.root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        home.profile = home.asset(Control::Profile.icon());
        for item in CONTROL {
            let mut draw = |selected| {
                let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 100, 100).unwrap();
                let cr = Context::new(&surface).unwrap();
                cr.translate(50., 50.);
                home.paint_control_icon(&cr, item, selected).unwrap();
                drop(cr);
                let bytes = surface.data().unwrap();
                bytes.chunks_exact(4).map(|p| u32::from_ne_bytes(p.try_into().unwrap())).collect::<Vec<_>>()
            };
            let normal = draw(false);
            let focused = draw(true);
            assert!(normal.iter().any(|&p| p & 0xff > 200), "missing {item:?}");
            if item == Control::Switcher {
                // The fallback glyph has the same scale-only focus as a real icon.
                let area = |pixels: &[u32]| pixels.iter().filter(|&&p| p & 0xff > 128).count();
                assert!(area(&focused) > area(&normal));
                continue;
            }
            for (a, b) in normal.iter().zip(&focused) {
                assert_eq!(b & 0x00ff_ffff, 0, "{item:?} must invert to black");
                assert!((i64::from(a >> 24) * 10 - i64::from(b >> 24) * 9).abs() <= 16);
            }
            if matches!(item, Control::Power | Control::Accessories) {
                let y = if item == Control::Power { 57 } else { 43 };
                assert_eq!(focused[y * 100 + 50], 0, "{item:?} gap");
            }
        }
    }

    #[test]
    fn only_local_capture_notices_open_the_gallery_and_keep_selection() {
        let root = std::env::temp_dir().join(format!("larp-notice-{}", std::process::id()));
        let file = root.join("state/screenshots/Desktop/a.png");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, []).unwrap();
        let mut home = Home::new_before_catalog();
        home.update_media(crate::capture::media_library(&root));
        home.toggle_control();
        home.open_panel(Panel::Notifications);
        home.record_capture("Screenshot saved", file.clone());
        home.control_row = 1;
        home.record_notification("Screenshot saved");
        assert_eq!(home.control_row, 2);
        home.control_row = 1;
        home.press_control(Keysym::Return);
        assert_eq!(home.control_panel, Some(Panel::Notifications));
        home.control_row = 2;
        home.press_control(Keysym::Return);
        assert_eq!(home.control_panel, Some(Panel::Gallery));
        assert_eq!(home.hubs.media[home.control_row].path, file);
        home.record_notification("Another notice");
        home.press_control(Keysym::Escape);
        assert_eq!(home.control_panel, Some(Panel::Notifications));
        assert_eq!(home.control_row, 3);
        home.update_media(Vec::new());
        home.press_control(Keysym::Return);
        assert_eq!(home.control_panel, Some(Panel::Notifications));
        assert!(home.control_message.as_deref().unwrap().contains("unavailable"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn dock_indicators_follow_device_changes_and_read_status() {
        let mut home = Home::new_before_catalog();
        home.toggle_control();
        home.record_notification("New message");
        assert!(home.notifications_unread);
        home.open_panel(Panel::Notifications);
        assert!(!home.notifications_unread);
        home.record_notification("Already visible");
        assert!(!home.notifications_unread);
        home.press_control(Keysym::Escape);
        home.update_controller(1, Some(50));
        let version = home.version;
        home.update_controller(1, Some(50));
        assert_eq!(home.version, version);
        home.update_controller(1, Some(88));
        assert_ne!(home.version, version);
    }

    #[test]
    fn accessories_return_to_guide_and_preserve_the_game() {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.hide();
        home.control_game = Some("42".into());
        home.toggle_control();
        home.preview_controller_panel();
        home.press(Keysym::Return);
        assert!(!home.testing_controller());
        assert!(home.guide_device_open());
        home.press(Keysym::Escape);
        assert!(!home.guide_device_open());
        assert_eq!(home.control_row, 0);
        assert_eq!(home.control_game.as_deref(), Some("42"));
        assert!(matches!(home.toggle_control(), HomeAction::ResumeControl));
    }

    #[test]
    fn create_follows_screen_order_and_returns_to_gallery_button() {
        let mut home = Home::new_before_catalog();
        home.toggle_control();
        home.control = CONTROL.len() - 1;
        home.press_control(Keysym::Return);
        home.open_create();
        assert!(home.control_power.is_none());
        assert_eq!(home.dock[home.control], Control::Power);
        home.press_control(Keysym::Left);
        assert_eq!(home.control_row, 3);
        home.press_control(Keysym::Left);
        home.press_control(Keysym::Return);
        assert!(home.control_panel == Some(Panel::Gallery));
        home.press_control(Keysym::Escape);
        assert!(home.control_panel == Some(Panel::Create));
        assert_eq!(home.control_row, 4);
        home.press_control(Keysym::Right);
        home.press_control(Keysym::Right);
        assert!(matches!(home.press_control(Keysym::Return), HomeAction::Capture));
    }

    #[test]
    fn stock_dock_has_ten_controls_and_routes_game_base_to_friends() {
        assert_eq!(CONTROL.map(Control::caption), [
            "Home", "Switcher", "Notifications", "Game Base", "Music",
            "Sound", "Mic", "Accessories", "Profile", "Power",
        ]);
        let mut home = Home::new_before_catalog();
        home.dock = CONTROL;
        home.toggle_control();
        let layout = Layout { height: 1800. };
        let (x, y) = layout.control_center(3, CONTROL.len());
        assert!(matches!(home.click_control(layout, x, y),
            HomeAction::SteamPage(uri) if uri == "steam://open/friends"));
        assert_eq!(home.control, 3);
        for _ in 0..CONTROL.len() {
            home.press_control(Keysym::Right);
        }
        assert_eq!(home.dock[home.control], Control::Power);
    }

    #[test]
    fn legacy_layout_keeps_custom_positions_without_extra_controls() {
        let mut icons = CONTROL.map(Control::icon).to_vec();
        icons[3] = CAPTURE_ICON;
        icons[8] = "icons/control_center/cc-profile.png";
        icons.insert(5, "icons/control_center/cc-downloads.svg");
        assert_eq!(parse_order(&icons.join(" ")), Some(CONTROL));
        icons.swap(3, 7);
        icons.swap(2, 5);
        let mut expected = CONTROL;
        expected.swap(3, 6);
        expected[2..5].rotate_left(1);
        assert_eq!(parse_order(&icons.join(" ")), Some(expected));
        icons.swap(0, 2);
        assert_eq!(parse_order(&icons.join(" ")), None);
        icons.swap(0, 2);
        icons[7] = Control::GameBase.icon();
        assert_eq!(parse_order(&icons.join(" ")), None);
    }

    #[test]
    fn dock_rejects_duplicate_missing_or_moved_anchors() {
        let mut icons = CONTROL.map(Control::icon);
        icons.swap(2, 4);
        assert_eq!(parse_order(&icons.join(" ")).unwrap()[2], Control::Music);
        assert!(parse_order(&icons[1..].join(" ")).is_none());
        icons.swap(0, 1);
        assert!(parse_order(&icons.join(" ")).is_none());
        icons.swap(0, 1);
        icons[1] = icons[2];
        assert!(parse_order(&icons.join(" ")).is_none());
    }

    #[test]
    fn dock_back_cancels_and_close_targets_cannot_drift() {
        let mut home = Home::new();
        home.toggle_control();
        home.control = 2;
        let dock = home.dock;
        home.press_control(Keysym::Menu);
        home.press_control(Keysym::Right);
        assert_ne!(home.dock, dock);
        home.press_control(Keysym::Escape);
        assert_eq!(home.dock, dock);
        assert_eq!(home.control, 2);
        home.open_panel(Panel::Switcher);
        home.set_switcher(vec![SwitcherEntry::fallback("Game", "Parked"), SwitcherEntry::fallback("App", "Running")]);
        home.press_control(Keysym::Down);
        home.press_control(Keysym::Right);
        assert!(matches!(home.press_control(Keysym::Return), HomeAction::None));
        assert_eq!(home.switcher_focus, SwitcherFocus::Confirm);
        home.remove_switcher_row(0);
        assert_eq!(home.switcher_focus, SwitcherFocus::Tiles);
        home.press_control(Keysym::Down);
        home.press_control(Keysym::Right);
        home.press_control(Keysym::Return);
        assert!(matches!(home.press_control(Keysym::Return), HomeAction::CloseWindow(0)));
    }

    #[test]
    fn quiet_notifications_keep_history_without_a_banner() {
        let mut home = Home::new();
        home.audio_active = true;
        home.do_not_disturb = true;
        home.notify("Quiet", super::super::Cue::Notification);
        assert!(home.banner.is_none());
        assert_eq!(home.notifications.front().unwrap().text, "Quiet");
        home.do_not_disturb = false;
        home.notify("Ready", super::super::Cue::Notification);
        let start = home.banner.as_ref().unwrap().1;
        assert_eq!(home.banner_alpha(start + std::time::Duration::from_secs(1)), Some(1.));
        assert_eq!(home.banner_alpha(start + std::time::Duration::from_secs(4)), None);
    }
}
