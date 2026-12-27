//! Device and storage lists share bounded navigation, confirmation and worker lifetime.
mod bluetooth;
mod guide;
mod storage;

use super::{
    connect, label, row, settings_highlight, short_label, Align, Context, Keysym, Layout, Sender, DIM, GREEN,
    ROWS, WHITE,
};
use crate::home::services::{self, Audio};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::home) enum Kind {
    Bluetooth,
    Sound(Audio),
    Storage,
}

#[derive(Clone)]
enum Item {
    Accessory(bluetooth::Accessory),
    Sound(String),
    Library(Vec<Row>),
    Info,
}

#[derive(Clone)]
struct Row {
    name: String,
    detail: String,
    item: Item,
    active: bool,
    bar: Option<f64>,
}

impl Row {
    fn new(name: &str, detail: &str, item: Item) -> Self {
        Self {
            name: clean(name),
            detail: detail.into(),
            item,
            active: false,
            bar: None,
        }
    }
}

fn clean(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(180)
        .collect()
}

type Report = Result<(Vec<Row>, String), &'static str>;
enum Message {
    Done(Report),
    Nearby(Vec<Row>),
    Status(String),
    Compare(String, mpsc::Sender<bool>),
}

pub(super) struct Update(Arc<AtomicBool>, Message);
struct Job {
    stop: Arc<AtomicBool>,
    send: Sender<Update>,
}

impl Job {
    fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn post(&self, msg: Message) {
        if !self.cancelled() {
            let _ = self.send.send(Update(self.stop.clone(), msg));
        }
    }
}

enum Prompt {
    Device(bluetooth::Action),
    Compare(String, mpsc::Sender<bool>),
}

pub(super) struct Panel {
    kind: Kind,
    root: PathBuf,
    send: Option<Sender<Update>>,
    pending: Option<Arc<AtomicBool>>,
    scanning: bool,
    prompt: Option<Prompt>,
    note: String,
    list: Vec<Row>,
    index: usize,
    parent: Option<(Vec<Row>, usize, String)>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Panel {
    fn new(kind: Kind, root: PathBuf, send: Option<Sender<Update>>) -> Self {
        Self {
            kind,
            root,
            send,
            pending: None,
            scanning: false,
            prompt: None,
            note: String::new(),
            list: vec![],
            index: 0,
            parent: None,
        }
    }

    pub(super) fn open(kind: Kind, root: PathBuf, send: Option<Sender<Update>>) -> Self {
        let mut panel = Self::new(kind, root, send);
        panel.refresh(false);
        panel
    }

    fn cancel(&mut self) {
        self.scanning = false;
        if let Some(stop) = self.pending.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.prompt = None;
    }

    fn run(&mut self, note: &str, work: impl FnOnce(&Job) -> Report + Send + 'static) {
        self.cancel();
        self.note = "Device service unavailable.".into();
        let Some(send) = self.send.clone() else { return };
        let stop = Arc::new(AtomicBool::new(false));
        let job = Job {
            stop: stop.clone(),
            send,
        };
        if std::thread::Builder::new()
            .name("wc-settings".into())
            .spawn(move || {
                if !job.cancelled() {
                    job.post(Message::Done(work(&job)));
                }
            })
            .is_ok()
        {
            self.pending = Some(stop);
            self.note = note.into();
        }
    }

    fn refresh(&mut self, discover: bool) {
        match self.kind {
            Kind::Storage => {
                let root = self.root.clone();
                self.run("Reading disk usage…", move |job| storage::scan(&root, job));
            }
            Kind::Sound(kind) => self.run("Checking audio devices…", move |_| sound(kind, None)),
            Kind::Bluetooth => {
                let note = if discover {
                    "Searching for 10 seconds… Put your accessory in pairing mode."
                } else {
                    "Checking saved accessories…"
                };
                self.run(note, move |job| bluetooth::run(job, None, discover));
                self.scanning = discover && self.pending.is_some();
            }
        }
    }

    // Nearby names and signal strengths may change. Keep the selection on the
    // same BlueZ object even as new accessories appear earlier in the list.
    fn replace_list(&mut self, list: Vec<Row>) {
        self.index = match self.kind {
            Kind::Sound(_) => list.iter().position(|r| r.active).map_or(0, |i| i + 1),
            Kind::Bluetooth => match self.selected().map(|r| &r.item) {
                Some(Item::Accessory(selected)) => list
                    .iter()
                    .position(|r| matches!(&r.item,Item::Accessory(d) if selected.path == d.path))
                    .map_or(0, |i| i + 1),
                _ => 0,
            },
            Kind::Storage => self.index.min(list.len()),
        };
        self.list = list;
    }

    fn locked(&self) -> bool {
        self.pending.is_some() && !self.scanning
    }

    pub(super) fn accepts(&self, update: &Update) -> bool {
        self.pending.as_ref().is_some_and(|current| Arc::ptr_eq(current, &update.0))
    }

    pub(super) fn apply(&mut self, Update(id, msg): Update) -> bool {
        if !self
            .pending
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &id))
        {
            return false;
        }
        match msg {
            Message::Compare(code, tx) => self.prompt = Some(Prompt::Compare(code, tx)),
            Message::Status(note) => self.note = note,
            Message::Nearby(list) => self.replace_list(list),
            Message::Done(result) => {
                self.scanning = false;
                self.pending = None;
                self.prompt = None;
                match result {
                    Ok((list, note)) => {
                        self.note = note;
                        self.replace_list(list);
                    }
                    Err(error) => {
                        self.note = error.into();
                        self.index = 0;
                        self.list.clear();
                    }
                }
            }
        }
        true
    }

    pub(super) fn title(&self) -> &str {
        if self.parent.is_some() {
            return "Steam Library";
        }
        match self.kind {
            Kind::Bluetooth => "Bluetooth Accessories",
            Kind::Sound(Audio::Output) => "Output Device",
            Kind::Sound(Audio::Input) => "Microphone",
            Kind::Storage => "Storage",
        }
    }

    fn first(&self) -> usize {
        self.index.saturating_sub(ROWS - 1)
    }
    fn selected(&self) -> Option<&Row> {
        self.list.get(self.index.checked_sub(1)?)
    }

    fn select(&mut self, forget: bool) {
        if let Some(prompt) = self.prompt.take() {
            match prompt {
                Prompt::Compare(_, tx) => {
                    let _ = tx.send(true);
                    self.note = "Completing pairing…".into();
                }
                Prompt::Device(action) => {
                    if let Some(Row {
                        item: Item::Accessory(device),
                        ..
                    }) = self.selected()
                    {
                        let device = device.clone();
                        self.run(action.status(), move |job| {
                            bluetooth::run(job, Some((device, action)), false)
                        });
                    }
                }
            }
            return;
        }
        if self.scanning && self.index != 0 {
            self.cancel();
            self.note = "Select an accessory or search again.".into();
        }
        if self.pending.is_some() {
            return;
        }
        if self.index == 0 {
            if self.parent.is_some() {
                self.up();
            } else {
                self.refresh(true);
            }
            return;
        }
        let Some(row) = self.selected() else { return };
        match &row.item {
            Item::Accessory(device) => {
                if let Some(action) = device.action(forget) {
                    self.prompt = Some(Prompt::Device(action));
                }
            }
            Item::Sound(id) if !row.active => {
                let id = id.clone();
                if let Kind::Sound(kind) = self.kind {
                    self.run("Switching device…", move |_| sound(kind, Some(id)));
                }
            }
            Item::Library(_) => {
                let mut parent = std::mem::take(&mut self.list);
                if let Item::Library(rows) = &mut parent[self.index - 1].item {
                    self.list = std::mem::take(rows);
                }
                self.parent = Some((parent, self.index, std::mem::take(&mut self.note)));
                self.note = "Installed titles by size reported by Steam".into();
                self.index = 0;
            }
            _ => {}
        }
    }

    fn up(&mut self) {
        if let Some((mut parent, index, note)) = self.parent.take() {
            parent[index - 1].item = Item::Library(std::mem::take(&mut self.list));
            self.list = parent;
            self.index = index;
            self.note = note;
        }
    }

    pub(super) fn press(&mut self, sym: Keysym) -> bool {
        match sym {
            Keysym::Escape if self.prompt.is_some() => {
                if matches!(self.prompt.take(), Some(Prompt::Compare(..))) {
                    self.cancel();
                    self.note = "Pairing cancelled.".into();
                }
            }
            Keysym::Escape if self.parent.is_some() => self.up(),
            Keysym::Escape => return true,
            Keysym::Return | Keysym::KP_Enter | Keysym::space => self.select(false),
            _ if self.locked() || self.prompt.is_some() => {}
            Keysym::Up => self.index = self.index.saturating_sub(1),
            Keysym::Down => self.index = (self.index + 1).min(self.list.len()),
            Keysym::Menu | Keysym::F10 if self.can_forget() => self.select(true),
            _ => {}
        }
        false
    }

    fn can_forget(&self) -> bool {
        matches!(self.selected().map(|r| &r.item), Some(Item::Accessory(d)) if d.action(true).is_some())
    }

    pub(super) fn click(&mut self, layout: Layout, x: f64, y: f64) {
        if self.prompt.is_some() {
            if connect(layout).contains(x, y) {
                self.select(false);
            }
        } else if !self.locked() {
            if self.can_forget() && forget_rect(layout).contains(x, y) {
                self.select(true);
                return;
            }
            if let Some(i) =
                (0..ROWS).find(|&i| row(layout, i).contains(x, y) && self.first() + i <= self.list.len())
            {
                self.index = self.first() + i;
                self.select(false);
            }
        }
    }

    pub(super) fn paint(&self, cr: &Context, layout: Layout, contrast: bool) -> Result<(), cairo::Error> {
        let text = |s: &str, x, y, size, color, align| {
            label(cr, s, (x, layout.y(y)), layout.font(size), 400, color, align)
        };
        if let Some(prompt) = &self.prompt {
            let (msg, button) = match prompt {
                Prompt::Device(action) => (action.question().to_owned(), action.button()),
                Prompt::Compare(code, _) => (
                    format!("Does this code match your accessory?     {code}"),
                    "Matches",
                ),
            };
            if let Some(r) = self.selected() {
                short_label(cr, &r.name, (470., layout.y(344.)), 1940., layout.font(40.), 500);
            }
            text(&msg, 1440., 820., 42., WHITE, Align::Center);
            settings_highlight(cr, connect(layout), contrast)?;
            text(button, 1440., 1076., 45., WHITE, Align::Center);
            return Ok(());
        }
        short_label(
            cr,
            &self.note,
            (470., layout.y(344.)),
            1940.,
            layout.font(38.),
            400,
        );
        let start = self.first();
        for i in start..(start + ROWS).min(self.list.len() + 1) {
            let rect = row(layout, i - start);
            if !self.locked() && self.index == i {
                settings_highlight(cr, rect, contrast)?;
            }
            let y = 500. + (i - start) as f64 * 145.;
            if i == 0 {
                let name = if self.parent.is_some() {
                    "‹   Storage"
                } else if self.kind == Kind::Bluetooth {
                    "Find Nearby Accessories"
                } else {
                    "Refresh"
                };
                text(name, 520., y, 43., WHITE, Align::Left);
                continue;
            }
            let r = &self.list[i - 1];
            let baseline = if r.bar.is_some() { y - 12. } else { y };
            short_label(
                cr,
                &r.name,
                (520., layout.y(baseline)),
                1100.,
                layout.font(43.),
                500,
            );
            text(
                &r.detail,
                2350.,
                baseline,
                37.,
                if r.active { GREEN } else { DIM },
                Align::Right,
            );
            if let Some(amount) = r.bar {
                let bar = super::Rect(520., layout.y(y + 15.), 1830., layout.y(7.));
                bar.fill(cr, 3., (1., 1., 1., 0.15))?;
                if amount > 0. {
                    super::Rect(bar.0, bar.1, bar.2 * amount.min(1.), bar.3).fill(
                        cr,
                        3.,
                        (0.42, 0.89, 0.84, 1.),
                    )?;
                }
            }
        }
        if self.can_forget() && !self.locked() {
            forget_rect(layout).fill(cr, layout.y(52.), (1., 1., 1., 0.10))?;
            text("Options   ·   Forget", 1160., 1568., 36., WHITE, Align::Center);
        }
        if !self.list.is_empty() {
            text(
                &format!("{} / {}", self.index + 1, self.list.len() + 1),
                2410.,
                1568.,
                36.,
                DIM,
                Align::Right,
            );
        }
        Ok(())
    }
}

fn forget_rect(layout: Layout) -> super::Rect {
    super::Rect(890., layout.y(1500.), 540., layout.y(105.))
}

fn sound(kind: Audio, select: Option<String>) -> Report {
    if let Some(id) = select.as_ref() {
        services::select_device(kind, id)
            .ok_or(())
            .map_err(|_| "Could not select that device. Refresh and check the audio service.")?;
    }
    let devices = services::audio_devices(kind);
    if devices.is_empty() {
        return Err("No devices found. Check the audio service and pactl, then refresh.");
    }
    let mut note = "Select your system default. Some apps keep their own device.".to_owned();
    if let Some(id) = select {
        note = if devices.iter().any(|d| d.default && d.id == id) {
            "Default device updated.".into()
        } else {
            "Could not verify the new default. Refresh to check.".into()
        };
    }
    let rows = devices
        .into_iter()
        .map(|d| {
            let state = if d.muted {
                "Muted".into()
            } else {
                format!("{}%", d.volume)
            };
            let status = if d.default {
                format!("Default   ·   {state}")
            } else {
                state
            };
            let mut row = Row::new(&d.name, &status, Item::Sound(d.id));
            row.active = d.default;
            row
        })
        .collect();
    Ok((rows, note))
}

pub(super) fn preview(view: &str) -> Option<Panel> {
    let kind = match view {
        "audio-output" => Kind::Sound(Audio::Output),
        "bluetooth" => Kind::Bluetooth,
        "storage" => Kind::Storage,
        _ => return None,
    };
    let mut panel = Panel::new(kind, PathBuf::new(), None);
    panel.index = 1;
    panel.list = match kind {
        Kind::Bluetooth => {
            panel.note = "Select a saved accessory to reconnect or search nearby.".into();
            bluetooth::preview()
        }
        Kind::Storage => {
            panel.note = "Disk usage   ·   Select a Steam library to browse installed titles.".into();
            storage::preview()
        }
        _ => {
            panel.note = "Select your system default. Some apps keep their own device.".into();
            let mut row = Row::new("Headset", "Default   ·   65%", Item::Info);
            row.active = true;
            vec![row, Row::new("Built-in Speakers", "80%", Item::Info)]
        }
    };
    Some(panel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::{Home, Page};

    #[test]
    fn settings_routes_and_back_preserve_selection() {
        let mut home = Home::new_before_catalog();
        home.page = Page::Settings;
        for (category, setting, title) in [
            (8, 2, "Bluetooth Accessories"),
            (6, 3, "Output Device"),
            (6, 4, "Microphone"),
            (1, 5, "Storage"),
        ] {
            home.select_category(category);
            home.settings_options = true;
            home.setting = setting;
            home.press_settings(Keysym::Return);
            let super::super::Screen::Panel(panel) = &home.devices.screen else {
                panic!("not a device panel")
            };
            assert_eq!(panel.title(), title);
            home.intro.done = true;
            home.press_gamepad(Keysym::Escape);
            assert!(!home.devices_open());
            assert_eq!((home.category, home.setting), (category, setting));
        }
    }

    #[test]
    fn bluetooth_navigation_and_forget_require_confirmation() {
        let mut p = preview("bluetooth").unwrap();
        p.press(Keysym::Menu);
        assert!(matches!(
            p.prompt,
            Some(Prompt::Device(bluetooth::Action::Forget))
        ));
        assert!(!p.press(Keysym::Escape));
        assert!(p.prompt.is_none());
        p.press(Keysym::Down);
        p.press(Keysym::Down);
        assert_eq!(p.index, 2);
        p.press(Keysym::Return);
        assert!(matches!(
            p.prompt,
            Some(Prompt::Device(bluetooth::Action::Connect))
        ));
        p.press(Keysym::Escape);
        p.press(Keysym::Up);
        p.press(Keysym::Up);
        p.press(Keysym::Up);
        p.press(Keysym::Menu);
        assert_eq!(p.index, 0);
        assert!(p.prompt.is_none());
        assert!(p.press(Keysym::Escape));
    }

    #[test]
    fn stale_results_and_cancelled_code_cannot_affect_another_page() {
        let mut p = preview("bluetooth").unwrap();
        let old = Arc::new(AtomicBool::new(false));
        p.pending = Some(old.clone());
        let (tx, rx) = mpsc::channel();
        p.apply(Update(old.clone(), Message::Compare("123456".into(), tx)));
        assert!(!p.press(Keysym::Escape));
        assert!(old.load(Ordering::Relaxed));
        assert!(rx.recv().is_err());
        p.pending = Some(Arc::new(AtomicBool::new(false)));
        assert!(!p.apply(Update(old, Message::Done(Err("old result")))));
        assert_eq!(p.list.len(), 2);
    }

    #[test]
    fn removed_bluetooth_target_does_not_select_a_neighbor() {
        let mut panel = preview("bluetooth").unwrap();
        let mut list = bluetooth::preview();
        list.remove(panel.index - 1);
        panel.replace_list(list);
        assert_eq!(panel.index, 0);
        assert!(panel.selected().is_none());
        assert!(panel.prompt.is_none());
    }

    #[test]
    fn discoveries_keep_the_selected_device_and_reject_late_results() {
        let mut p = preview("bluetooth").unwrap();
        let id = Arc::new(AtomicBool::new(false));
        p.pending = Some(id.clone());
        p.scanning = true;
        let mut list = bluetooth::preview();
        list.reverse();
        p.apply(Update(id.clone(), Message::Nearby(list)));
        assert_eq!(p.index, 2);
        p.press(Keysym::Up);
        p.press(Keysym::Return);
        assert!(id.load(Ordering::Relaxed));
        assert!(!p.apply(Update(id, Message::Done(Err("stale")))));
        assert!(matches!(
            p.prompt,
            Some(Prompt::Device(bluetooth::Action::Connect))
        ));
    }

    #[test]
    fn library_back_restores_the_right_row() {
        let mut p = preview("storage").unwrap();
        p.list[1].item = Item::Library(vec![Row::new("Game", "1 GiB", Item::Info)]);
        for _ in 0..2 {
            let layout = Layout { height: 1620. };
            let r = row(layout, 2);
            p.click(layout, r.0 + 10., r.1 + 10.);
            assert_eq!(p.list[0].name, "Game");
            assert!(!p.press(Keysym::Escape));
            assert_eq!(p.index, 2);
        }
    }

    #[test]
    #[ignore = "requires tests/accessories.py"]
    fn simulated_sound_devices() {
        assert_eq!(std::env::var("PS5_WC_TEST_SOUND").as_deref(), Ok("private"));
        for kind in [Audio::Output, Audio::Input] {
            let (list, _) = sound(kind, None).unwrap();
            assert_eq!(list.len(), 2);
            assert!(list.iter().any(|r| r.name == "Speakers" && r.active));
            let (list, note) = sound(kind, Some("headset".into())).unwrap();
            assert_eq!(note, "Default device updated.");
            assert!(list
                .iter()
                .any(|r| r.name == "Headset" && r.active && r.detail.contains("Muted")));
        }
    }
}
