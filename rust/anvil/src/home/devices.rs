//! On-demand Settings pages. No polling while browsing Home.
mod panel;
pub(super) use panel::Kind;
mod wifi;

use super::{
    channel,
    native::{label, short_label, Align},
    updates::password::{Action, Keyboard, Secret},
    visual::{settings_highlight, Rect},
    AnvilState, Backend, Event, Home, Keysym, Layout, Overlay, Page,
};
use cairo::Context;
use smithay::reexports::calloop::channel::Sender;
use wifi::{Network, Reply, Security, Task};

const BUTTONS: [(Keysym, &str); 15] = [
    (Keysym::Up, "D-pad Up"),
    (Keysym::Down, "D-pad Down"),
    (Keysym::Left, "D-pad Left"),
    (Keysym::Right, "D-pad Right"),
    (Keysym::Menu, "Options"),
    (Keysym::Return, "Cross / A"),
    (Keysym::Escape, "Circle / B"),
    (Keysym::F8, "Square / X"),
    (Keysym::F6, "Triangle / Y"),
    (Keysym::F9, "L3"),
    (Keysym::ISO_Left_Tab, "L1 / LB"),
    (Keysym::Tab, "R1 / RB"),
    (Keysym::F23, "L2 / LT"),
    (Keysym::F24, "R2 / RT"),
    (Keysym::F10, "R3"),
];
const WHITE: (f64, f64, f64) = (1., 1., 1.);
const DIM: (f64, f64, f64) = (0.74, 0.78, 0.84);
const GREEN: (f64, f64, f64) = (0.4, 0.95, 0.78);
const ROWS: usize = 7;

#[derive(Default)]
enum Screen {
    #[default]
    Closed,
    Buttons {
        seen: u16,
        last: Option<usize>,
    },
    Panel(panel::Panel),
    Networks,
    Confirm,
    Password(Keyboard),
}

#[derive(Default)]
pub(super) struct Devices {
    screen: Screen,
    guide: Option<Screen>,
    pub(super) count: usize,
    networks: Vec<Network>,
    index: usize,
    busy: bool,
    message: &'static str,
    replies: Option<Sender<Reply>>,
    panels: Option<Sender<panel::Update>>,
}

impl std::fmt::Debug for Devices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Devices")
            .field("count", &self.count)
            .field("busy", &self.busy)
            .finish_non_exhaustive()
    }
}

pub(super) fn install<B: Backend + 'static>(state: &mut AnvilState<B>) {
    let (send, receive) = channel::<panel::Update>();
    if state.handle.insert_source(receive, |event, _, state| {
        if let Event::Msg(update) = event {
            let devices = &mut state.home.devices;
            let target = match &mut devices.guide {
                Some(Screen::Panel(panel)) if panel.accepts(&update) => panel,
                _ => match &mut devices.screen {
                    Screen::Panel(panel) => panel,
                    _ => return,
                }
            };
            if target.apply(update) { state.home.changed(); }
        }
    }).is_ok() {
        state.home.devices.panels = Some(send);
    }
    let (send, receive) = channel();
    if state
        .handle
        .insert_source(receive, |event, _, state| {
            if let Event::Msg(reply) = event {
                state.home.devices.complete(reply);
                if state.home.devices_open() {
                    state.home.changed();
                }
            }
        })
        .is_ok()
    {
        state.home.devices.replies = Some(send);
    }
}

impl Devices {
    fn start(&mut self, task: Task) {
        if self.busy {
            return;
        }
        self.screen = Screen::Networks;
        self.message = match task {
            Task::Scan => "Searching for networks…",
            Task::Join(..) => "Connecting…",
        };
        if let Some(send) = self.replies.clone() {
            self.busy = std::thread::Builder::new()
                .name("wc-wifi".into())
                .spawn(move || {
                    let _ = send.send(wifi::run(task));
                })
                .is_ok();
        }
        if !self.busy {
            self.message = "Wi-Fi service unavailable.";
        }
    }

    fn complete(&mut self, reply: Reply) {
        self.busy = false;
        match reply {
            Reply::Networks(rows) => {
                self.networks = rows;
                self.index = usize::from(!self.networks.is_empty());
                self.message = if self.index == 0 {
                    "No nearby networks found."
                } else {
                    "Select a network to connect."
                };
            }
            Reply::Connected(ap, message) => {
                for network in &mut self.networks {
                    network.active = network.ap == ap;
                }
                self.message = message;
            }
            Reply::Error(message) => self.message = message,
        }
    }

    fn select(&mut self) {
        if self.busy {
            return;
        }
        if self.index == 0 {
            self.start(Task::Scan);
            return;
        }
        let network = &self.networks[self.index - 1];
        if network.active {
            self.message = "Already connected.";
        } else if network.saved() || network.security == Security::Open {
            self.screen = Screen::Confirm;
        } else if matches!(network.security, Security::Personal(_)) {
            self.screen = Screen::Password(Keyboard::default());
        } else {
            self.message = "This security type requires setup outside LarpStation.";
        }
    }

    fn password(&mut self, action: Action) {
        match action {
            Action::Unlock => {
                if let Screen::Password(keys) = std::mem::replace(&mut self.screen, Screen::Networks) {
                    self.start(Task::Join(
                        self.networks[self.index - 1].clone(),
                        Some(keys.into_secret()),
                    ));
                }
            }
            Action::Cancel => self.screen = Screen::Networks,
            _ => {}
        }
    }

    fn first(&self) -> usize {
        self.index.saturating_sub(ROWS - 1)
    }
}

fn row(layout: Layout, index: usize) -> Rect {
    Rect(470., layout.y(416. + index as f64 * 145.), 1940., layout.y(138.))
}

fn back(layout: Layout) -> Rect {
    Rect(470., layout.y(1500.), 335., layout.y(105.))
}

fn connect(layout: Layout) -> Rect {
    Rect(1220., layout.y(994.), 440., layout.y(129.))
}

impl Home {
    // Guide can open over a game or a partially completed Settings task.
    // Keep that task and the game's return target intact.
    pub(super) fn guide_device_open(&self) -> bool {
        self.control_open() && self.devices.guide.is_some()
    }

    pub(super) fn open_guide_bluetooth(&mut self) {
        self.devices.guide = Some(Screen::Panel(panel::Panel::open(
            Kind::Bluetooth, self.root.clone(), self.devices.panels.clone(),
        )));
    }

    pub(super) fn close_guide_device(&mut self) {
        self.devices.guide = None;
    }

    fn device_input(&self) -> bool {
        self.guide_device_open() || (self.devices_open() && self.overlay == Overlay::None)
    }

    fn leave_device(&mut self) {
        if self.guide_device_open() { self.close_guide_device(); } else { self.close_devices(); }
    }

    pub(super) fn devices_open(&self) -> bool {
        self.page == Page::Settings && !matches!(self.devices.screen, Screen::Closed)
    }

    pub(super) fn close_devices(&mut self) {
        self.devices.screen = Screen::Closed;
    }

    pub(super) fn open_controller_test(&mut self) {
        self.devices.screen = Screen::Buttons { seen: 0, last: None };
    }

    pub(super) fn open_device_panel(&mut self, kind: Kind) {
        self.devices.screen = Screen::Panel(panel::Panel::open(
            kind, self.root.clone(), self.devices.panels.clone(),
        ));
    }

    pub(super) fn open_wifi(&mut self) {
        let devices = &mut self.devices;
        devices.screen = Screen::Networks;
        if !devices.busy {
            devices.networks.clear();
            devices.index = 0;
            devices.start(Task::Scan);
        }
    }

    pub(super) fn update_device_count(&mut self, count: usize, battery: Option<u8>) {
        let changed = self.devices.count != count;
        if changed || self.status.battery != battery {
            self.devices.count = count;
            if self.control_open() {
                self.changed();
            }
            if self.page == Page::Settings && self.category == 8 {
                if changed && matches!(self.devices.screen, Screen::Buttons { .. }) {
                    self.open_controller_test();
                }
                self.changed();
            }
        }
    }

    pub(super) fn controller_summary(&self) -> String {
        let count = self.devices.count;
        match (count, self.status.battery) {
            (0, _) => "No controller connected".into(),
            (1, Some(n)) => format!("Connected   ·   Battery {n}%"),
            (1, None) => "Connected".into(),
            _ => format!("{count} controllers connected"),
        }
    }

    pub(crate) fn testing_controller(&self) -> bool {
        self.device_input()
            && matches!(self.devices.guide.as_ref().unwrap_or(&self.devices.screen), Screen::Buttons { .. })
    }

    // Record physical mappings before the accessibility Confirm/Back swap.
    pub(super) fn test_button(&mut self, key: Keysym) -> bool {
        if !self.testing_controller() {
            return false;
        }
        let Some(i) = BUTTONS.iter().position(|(k, _)| *k == key) else {
            return true;
        };
        if let Screen::Buttons { seen, last } = self.devices.guide.as_mut().unwrap_or(&mut self.devices.screen) {
            let cancel = if self.swap_confirm {
                Keysym::Return
            } else {
                Keysym::Escape
            };
            if key == cancel && *last == Some(i) {
                self.leave_device();
            } else {
                *seen |= 1 << i;
                *last = Some(i);
            }
            self.changed();
        }
        true
    }

    pub(super) fn wifi_password_open(&self) -> bool {
        self.device_input() && matches!(self.devices.screen, Screen::Password(_))
    }

    fn wifi_password_action(&mut self, action: Action) {
        match action {
            Action::Typed => self.cue(super::Cue::Typing),
            Action::Deleted => self.cue(super::Cue::Backspace),
            _ => self.devices.password(action),
        }
    }

    pub(super) fn press_devices(&mut self, sym: Keysym, controller: bool) -> bool {
        if !self.device_input() {
            return false;
        }
        let d = &mut self.devices;
        match d.guide.as_mut().unwrap_or(&mut d.screen) {
            Screen::Panel(_) if controller => {
                // Route non-text pages through the same feedback path as keyboard navigation.
                return false;
            }
            Screen::Panel(panel) => {
                if panel.press(sym) {
                    self.leave_device();
                }
            }
            Screen::Password(keys) => {
                let action = keys.press(
                    sym,
                    controller,
                    Layout {
                        height: self.view_height,
                    },
                );
                self.wifi_password_action(action);
            }
            Screen::Confirm => match sym {
                Keysym::Escape => d.screen = Screen::Networks,
                Keysym::Return | Keysym::KP_Enter => {
                    d.start(Task::Join(d.networks[d.index - 1].clone(), None))
                }
                _ => return true,
            },
            _ if sym == Keysym::Escape => self.leave_device(),
            Screen::Networks if !d.busy => match sym {
                Keysym::Up => d.index = d.index.saturating_sub(1),
                Keysym::Down => d.index = (d.index + 1).min(d.networks.len()),
                Keysym::Return | Keysym::KP_Enter => d.select(),
                _ => return true,
            },
            _ => return true,
        }
        self.changed();
        true
    }

    pub(super) fn click_devices(&mut self, x: f64, y: f64) -> bool {
        if !self.device_input() {
            return false;
        }
        let layout = Layout {
            height: self.view_height,
        };
        let (x, y) = (x * super::DESIGN_WIDTH, y * layout.height);
        if let Some(Screen::Panel(panel)) = &mut self.devices.guide {
            let (u, v) = super::control::sheet::local(layout, super::control::sheet::BLUETOOTH, x, y);
            if panel.click_guide(u, v) { self.close_guide_device(); }
            self.changed();
            return true;
        }
        if back(layout).contains(x, y) {
            return self.press_devices(Keysym::Escape, false);
        }
        let d = &mut self.devices;
        match d.guide.as_mut().unwrap_or(&mut d.screen) {
            Screen::Panel(panel) => panel.click(layout, x, y),
            Screen::Password(keys) => {
                let action = keys.click(layout, x, y);
                self.wifi_password_action(action);
            }
            Screen::Confirm if connect(layout).contains(x, y) => {
                return self.press_devices(Keysym::Return, false)
            }
            Screen::Networks if !d.busy => {
                if let Some(i) =
                    (0..ROWS).find(|&i| row(layout, i).contains(x, y) && d.first() + i <= d.networks.len())
                {
                    d.index = d.first() + i;
                    d.select();
                }
            }
            _ => return true,
        }
        self.changed();
        true
    }

    pub(super) fn paint_guide_devices(&self, cr: &Context) -> Result<(), cairo::Error> {
        if let Some(Screen::Panel(panel)) = &self.devices.guide { panel.paint_guide(cr, self)?; }
        Ok(())
    }

    pub(super) fn preview_bluetooth_guide(&mut self) {
        self.devices.guide = panel::preview("bluetooth").map(Screen::Panel);
    }

    pub(super) fn preview_devices(&mut self, view: &str) {
        self.select_category(8);
        self.settings_options = true;
        if let Some(panel) = panel::preview(view) {
            self.devices.screen = Screen::Panel(panel);
        } else if view == "controller-test" {
            self.devices.count = 1;
            self.open_controller_test();
            for key in [Keysym::Up, Keysym::Right, Keysym::Return, Keysym::F23] {
                self.test_button(key);
            }
        } else {
            self.setting = 1;
            self.devices.screen = Screen::Networks;
            self.devices.complete(Reply::Networks(vec![
                Network::preview("Home", 95, true),
                Network::preview("Studio", 80, false),
                Network::preview("Guest", 54, false),
            ]));
        }
    }

    pub(super) fn paint_devices(&self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let d = &self.devices;
        let text = |s: &str, x: f64, y: f64, size: f64, weight: i32, color, align| {
            label(cr, s, (x, layout.y(y)), layout.font(size), weight, color, align)
        };
        let center = |s: &str, y: f64, size: f64, color| text(s, 1440., y, size, 400, color, Align::Center);
        let title = match d.guide.as_ref().unwrap_or(&d.screen) {
            Screen::Buttons { .. } => "Test Controller Buttons",
            Screen::Panel(panel) => panel.title(),
            _ => "Wi-Fi",
        };
        text(title, 470., 240., 64., 500, WHITE, Align::Left);
        let b = back(layout);
        b.fill(cr, b.3 / 2., (1., 1., 1., 0.10))?;
        text("‹   Back", b.0 + b.2 / 2., 1568., 38., 500, WHITE, Align::Center);
        match d.guide.as_ref().unwrap_or(&d.screen) {
            Screen::Panel(panel) => panel.paint(cr, layout, self.high_contrast)?,
            Screen::Buttons { seen, last } => {
                text(&self.controller_summary(), 470., 344., 39., 400, DIM, Align::Left);
                text(
                    &format!("{} / {} tested", seen.count_ones(), BUTTONS.len()),
                    2410.,
                    344.,
                    39.,
                    400,
                    GREEN,
                    Align::Right,
                );
                for (i, (_, name)) in BUTTONS.iter().enumerate() {
                    let x = 470. + (i % 5) as f64 * 392.;
                    let y = 484. + (i / 5) as f64 * 235.;
                    let cell = Rect(x, layout.y(y), 370., layout.y(212.));
                    let done = seen & (1 << i) != 0;
                    cell.fill(
                        cr,
                        20.,
                        if done {
                            (0.13, 0.72, 0.54, 0.24)
                        } else {
                            (1., 1., 1., 0.07)
                        },
                    )?;
                    if *last == Some(i) {
                        super::visual::orbit(cr, cell, 20.)?;
                    }
                    text(
                        name,
                        x + 185.,
                        y + 122.,
                        41.,
                        500,
                        if done { GREEN } else { WHITE },
                        Align::Center,
                    );
                }
                center(
                    if self.swap_confirm {
                        "Press Cross / A twice to go back."
                    } else {
                        "Press Circle / B twice to go back."
                    },
                    1325.,
                    40.,
                    DIM,
                );
                center("Guide and Capture keep their usual functions.", 1402., 34., DIM);
            }
            Screen::Networks => {
                text(d.message, 470., 344., 39., 400, DIM, Align::Left);
                let start = d.first();
                for i in start..(start + ROWS).min(d.networks.len() + 1) {
                    let rect = row(layout, i - start);
                    if !d.busy && i == d.index {
                        settings_highlight(cr, rect, self.high_contrast)?;
                    }
                    let y = 416. + (i - start) as f64 * 145. + 84.;
                    if i == 0 {
                        text("Refresh", 520., y, 43., 500, WHITE, Align::Left);
                        continue;
                    }
                    let n = &d.networks[i - 1];
                    short_label(cr, &n.name(), (520., layout.y(y)), 1060., layout.font(43.), 500);
                    let mode = if n.active {
                        "Connected"
                    } else if n.saved() {
                        "Saved"
                    } else {
                        match n.security {
                            Security::Open => "Open",
                            Security::Personal(_) => "Secured",
                            Security::Unsupported => "Other security",
                        }
                    };
                    text(
                        mode,
                        2050.,
                        y,
                        38.,
                        400,
                        if n.active { GREEN } else { DIM },
                        Align::Right,
                    );
                    text(&format!("{}%", n.strength), 2350., y, 38., 400, DIM, Align::Right);
                }
                if !d.networks.is_empty() {
                    text(
                        &format!("{} / {}", d.index, d.networks.len()),
                        2410.,
                        1568.,
                        36.,
                        400,
                        DIM,
                        Align::Right,
                    );
                }
            }
            Screen::Confirm => {
                center(&d.networks[d.index - 1].name(), 750., 56., WHITE);
                center(
                    if d.networks[d.index - 1].saved() {
                        "Use this saved network?"
                    } else {
                        "This network is open. Traffic may be visible to others."
                    },
                    862.,
                    41.,
                    DIM,
                );
                settings_highlight(cr, connect(layout), self.high_contrast)?;
                center("Connect", 1076., 45., WHITE);
            }
            Screen::Password(keys) => keys.paint(cr, layout, Some(&d.networks[d.index - 1].name()))?,
            Screen::Closed => (),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Home {
        let mut h = Home::new_before_catalog();
        h.intro.done = true;
        h.intro.notices = false;
        h.open_page(Page::Settings);
        h.select_category(8);
        h.press_inner(Keysym::Return);
        h
    }

    #[test]
    fn button_check_observes_physical_inputs_and_preserves_settings_focus() {
        for swap in [false, true] {
            let mut h = settings();
            h.swap_confirm = swap;
            h.update_controller(1, Some(92));
            h.press_inner(Keysym::Return);
            assert!(h.testing_controller());
            for (key, _) in BUTTONS {
                h.press_gamepad(key);
            }
            h.update_controller(1, Some(91));
            assert!(matches!(
                h.devices.screen,
                Screen::Buttons {
                    seen: 0x7fff,
                    last: Some(14)
                }
            ));
            let back = if swap { Keysym::Return } else { Keysym::Escape };
            h.press_gamepad(back);
            assert!(h.testing_controller());
            h.press_gamepad(back);
            assert!(!h.testing_controller());
            assert!(h.settings_options && h.category == 8 && h.setting == 0);
        }
    }

    #[test]
    fn wifi_cancel_drops_password_and_does_not_change_search() {
        let mut h = settings();
        h.search = "Game".into();
        h.preview_devices("wifi");
        h.press_gamepad(Keysym::Down);
        h.press_gamepad(Keysym::Return);
        h.press_gamepad(Keysym::Return);
        h.press_inner(Keysym::a);
        assert!(matches!(h.devices.screen, Screen::Password(_)));
        h.press_gamepad(Keysym::Escape);
        assert!(matches!(h.devices.screen, Screen::Networks));
        assert_eq!(h.devices.index, 2);
        assert_eq!(h.search, "Game");
        assert!(!h.devices.busy);
        h.press_inner(Keysym::Escape);
        assert!(!h.devices_open() && h.settings_options && h.setting == 1);
    }

    #[test]
    fn networks_scroll_and_confirm_open_networks_before_connecting() {
        let mut h = settings();
        h.preview_devices("wifi");
        let mut open = Network::preview("An open network", 20, false);
        open.security = Security::Open;
        h.devices.complete(Reply::Networks(vec![open; 14]));
        for _ in 0..20 {
            h.press_inner(Keysym::Down);
        }
        assert_eq!(h.devices.first() + ROWS - 1, 14);
        h.press_inner(Keysym::Return);
        assert!(matches!(h.devices.screen, Screen::Confirm));
        assert!(!h.devices.busy);
        h.press_inner(Keysym::Escape);
        h.devices.busy = true;
        h.press_inner(Keysym::Escape);
        h.devices.complete(Reply::Error("Offline"));
        assert!(!h.devices_open() && !h.devices.busy);
    }
}
