//! The entered Hub shares the preview's card textures, geometry and data.
//! Only the draft is mutated while editing. The persistent layout is per user.
use super::*;
use std::time::Instant;
mod slideshow;
use WelcomeCard::*;

const IDS: [WelcomeCard; 6] = [Controller, Achievements, Downloads, Captures, Recent, Customize];
const STANDARD: [WelcomeCard; 6] = [Recent, Downloads, Controller, Customize, Achievements, Captures];
const TOOLS: [&str; 4] = ["Edit widgets", "Layouts", "Background", "Customize Hub"];
pub(super) const IDLE: [u64; 4] = [0, 60, 300, 600];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Grid {
    order: [WelcomeCard; 6],
    // Each column has three cells. One widget occupies two, its partner one.
    tall_top: u8,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            order: STANDARD,
            tall_top: 1,
        }
    }
}

impl Grid {
    pub(super) fn parse(order: &str, split: &str) -> Option<Self> {
        let mut grid = Self::default();
        if order.len() != 6 {
            return None;
        }
        let mut seen = 0;
        for (slot, byte) in grid.order.iter_mut().zip(order.bytes()) {
            let id = byte.checked_sub(b'0')?;
            *slot = *IDS.get(id as usize)?;
            seen |= 1_u8 << id;
        }
        grid.tall_top = split.parse().ok()?;
        (seen == 63 && grid.tall_top < 8).then_some(grid)
    }

    pub(super) fn encode(self) -> String {
        let ids: String = self
            .order
            .map(|c| char::from(b'0' + c as u8))
            .into_iter()
            .collect();
        format!("welcome-grid\t{ids}\t{}\n", self.tall_top)
    }

    // Preserve the old automatic placement when loading a previous install
    // with hidden widgets. Start an edit from exactly what is on screen.
    fn reflow(mut self, mask: u8) -> Self {
        if self == Self::default() && mask != 31 {
            let mut visible = 0;
            for i in 0..self.order.len() {
                if self.order[i] != Customize && mask & (1 << self.order[i] as u8) != 0 {
                    self.order[visible..=i].rotate_right(1);
                    visible += 1;
                }
            }
            let i = self.order.iter().position(|&c| c == Customize).unwrap();
            self.order[visible.min(3)..=i].rotate_right(1);
        }
        self
    }

    pub(super) fn cards(self, mask: u8) -> impl Iterator<Item = WelcomeCard> {
        self.order
            .into_iter()
            .filter(move |card| *card == Customize || mask & (1 << *card as u8) != 0)
            .chain((mask == 31).then_some(Library))
    }

    pub(super) fn rect(self, layout: Layout, index: usize, count: usize) -> Rect {
        let col = index % 3;
        let (x, y, h) = if index == LIBRARY_CARD {
            (1782., 528., 504.)
        } else {
            let x = 180. + col as f64 * 536.;
            let top = if self.tall_top & (1 << col) != 0 {
                328.
            } else {
                152.
            };
            if index < 3 {
                (x, 528., if count <= col + 3 { 328. } else { top })
            } else {
                (x, 552. + top, 480. - top)
            }
        };
        Rect(
            x * 1.5,
            layout.height * y / 1080.,
            756.,
            layout.height * h / 1080.,
        )
    }

    fn swap(&mut self, a: WelcomeCard, b: WelcomeCard) {
        let slot = |card| self.order.iter().position(|&c| c == card);
        if let (Some(i), Some(j)) = (slot(a), slot(b)) {
            self.order.swap(i, j);
        }
    }
}

#[derive(Debug)]
struct Edit {
    before: WelcomeCard,
    draft: Grid,
    mask: u8,
    held: bool,
    preset: Option<usize>,
}

#[derive(Debug, Default)]
pub(super) struct Welcome {
    pub(super) grid: Grid,
    pub(super) before_quiet: Option<u8>,
    pub(super) idle: usize,
    last_input: Option<Instant>,
    last_card: Option<WelcomeCard>,
    tool: Option<usize>,
    edit: Option<Edit>,
    entry: Option<(Instant, f64)>,
    showcase: bool,
    slides: slideshow::Slides,
    fade: Option<(Instant, f64)>,
}

impl Welcome {
    pub(super) fn layout(&self, mask: u8) -> Grid {
        self.edit
            .as_ref()
            .map_or_else(|| self.grid.reflow(mask), |e| e.draft)
    }
    pub(super) fn leave(&mut self) -> bool {
        let discarded = self.edit.take().is_some();
        *self = Self {
            grid: self.grid,
            before_quiet: self.before_quiet,
            idle: self.idle,
            last_card: self.last_card,
            ..Self::default()
        };
        discarded
    }
}

// A reversal starts at the actual current value so quick Back and re-entry
// don't snap. The gradient clears after the widgets in Showcase.
fn transition(start: Option<(Instant, f64)>, target: bool, now: Instant, duration: f64) -> f64 {
    let end = f64::from(target);
    let Some((at, from)) = start else { return end };
    let t = (now.saturating_duration_since(at).as_secs_f64() / duration).min(1.);
    from + (end - from) * t * t * (3. - 2. * t)
}

#[derive(Default)]
pub(in crate::home) struct Phase {
    pub entered: f64,
    pub hidden: f64,
    pub clock: f64,
    pub shade: f64,
}

impl Phase {
    pub fn offset(&self, layout: Layout) -> f64 {
        -layout.height * 202. / 1080. * self.entered
    }
}

impl Home {
    pub(in crate::home) fn welcome_phase(&self, now: Instant) -> Phase {
        if !self.welcome_selected() {
            return Phase::default();
        }
        let hub = &self.hubs.welcome;
        let entered = transition(hub.entry, self.hubs.welcome_focus.is_some(), now, 0.38);
        let fade = transition(
            hub.fade,
            hub.showcase,
            now,
            if hub.showcase { 1.36 } else { 0.34 },
        );
        Phase {
            entered,
            hidden: (fade * 2.4).min(1.),
            clock: ((fade - 0.18) * 2.4).clamp(0., 1.),
            shade: entered * (1. - fade),
        }
    }

    pub(super) fn enter_or_leave(&mut self, next: Option<usize>) {
        let now = Instant::now();
        let from = self.welcome_phase(now).entered;
        let card = next.and_then(|i| self.welcome_cards().nth(i));
        let hub = &mut self.hubs.welcome;
        if next.is_some() != self.hubs.welcome_focus.is_some() {
            hub.entry = (!self.reduced_motion).then_some((now, from));
        }
        hub.tool = None;
        hub.last_input = Some(now);
        if hub.edit.is_none() && card.is_some() {
            hub.last_card = card;
        }
    }

    fn remember_index(&self, card: Option<WelcomeCard>) -> usize {
        self.welcome_cards().position(|c| Some(c) == card).unwrap_or(0)
    }

    pub(super) fn restore_card(&mut self) {
        if self.hubs.welcome_focus.is_some() {
            let index = self.remember_index(self.hubs.welcome.last_card);
            self.focus_welcome(Some(index));
        }
    }

    fn showcase(&mut self, enable: bool) {
        if enable && (self.recording_manual || self.recording_replay) {
            self.record_notification("Showcase is unavailable during recording");
            return;
        }
        let now = Instant::now();
        let hub = &mut self.hubs.welcome;
        let from = transition(
            hub.fade,
            hub.showcase,
            now,
            if hub.showcase { 1.36 } else { 0.34 },
        );
        hub.showcase = enable;
        hub.fade = (!self.reduced_motion).then_some((now, from));
        hub.last_input = Some(now);
        if enable { self.start_slides(); }
        self.changed();
    }

    pub(super) fn welcome_idle(&mut self, now: Instant) {
        let hub = &mut self.hubs.welcome;
        if !self.visible
            || self.overlay != Overlay::None
            || self.page != Page::Games
            || self.library.open
            || self.launch.is_some()
            || self.hubs.welcome_focus.is_none()
            || self.recording_manual
            || self.recording_replay
            || hub.edit.is_some()
        {
            hub.last_input = Some(now);
            if hub.showcase {
                self.showcase(false);
            }
            return;
        }
        if hub.showcase {
            self.advance_slides(now);
            return;
        }
        // Retain slides only through the fade back to Welcome.
        hub.slides = slideshow::Slides::default();
        let delay = IDLE[hub.idle];
        if delay != 0
            && hub
                .last_input
                .is_some_and(|at| now.saturating_duration_since(at).as_secs() >= delay)
        {
            self.showcase(true);
        }
    }

    pub(crate) fn wake_welcome(&mut self) -> bool {
        if self.hubs.welcome_focus.is_none() {
            return false;
        }
        self.hubs.welcome.last_input = Some(Instant::now());
        if !self.hubs.welcome.showcase {
            return false;
        }
        self.showcase(false);
        true
    }

    pub(super) fn welcome_moving(&self, now: Instant) -> bool {
        let hub = &self.hubs.welcome;
        (!self.reduced_motion && hub.slides.fading(now)) || hub.entry
            .is_some_and(|(at, _)| now.saturating_duration_since(at).as_secs_f64() < 0.38)
            || hub.fade.is_some_and(|(at, _)| {
                now.saturating_duration_since(at).as_secs_f64() < if hub.showcase { 1.36 } else { 0.34 }
            })
    }

    pub(super) fn welcome_mask(&self) -> u8 {
        self.hubs.welcome.edit.as_ref().map_or(self.hubs.widgets, |edit| edit.mask)
    }

    fn start_edit(&mut self, preset: bool) {
        let index = self.hubs.welcome_focus.unwrap_or(0);
        let before = self.welcome_cards().nth(index).unwrap_or(Customize);
        self.hubs.welcome.edit = Some(Edit {
            before,
            draft: self.hubs.welcome.layout(self.welcome_mask()),
            mask: self.hubs.widgets,
            held: false,
            preset: None,
        });
        self.focus_welcome(Some(if index == LIBRARY_CARD { 2 } else { index }));
        if preset {
            self.choose_layout(0);
        }
    }

    fn choose_layout(&mut self, index: usize) {
        let Some(edit) = &mut self.hubs.welcome.edit else {
            return;
        };
        edit.preset = Some(index);
        let previous = self.hubs.welcome.before_quiet.unwrap_or(self.hubs.widgets);
        edit.mask = if index == QUIET { QUIET_WIDGETS } else { previous };
        edit.draft = match index {
            1 => Grid {
                order: [Achievements, Recent, Controller, Downloads, Captures, Customize],
                tall_top: 3,
            },
            2 => Grid {
                order: [Captures, Controller, Downloads, Customize, Achievements, Recent],
                tall_top: 1,
            },
            _ => Grid::default().reflow(edit.mask),
        };
        let before = edit.before;
        self.scene.invalidate_welcome_cards();
        self.focus_welcome(Some(self.remember_index(Some(before)).min(LIBRARY_CARD - 1)));
    }

    fn finish_edit(&mut self, save: bool) {
        let Some(edit) = self.hubs.welcome.edit.take() else {
            return;
        };
        if save {
            let old = std::mem::replace(&mut self.hubs.welcome.grid, edit.draft);
            let previous = (self.hubs.widgets, self.hubs.welcome.before_quiet);
            if let Some(preset) = edit.preset {
                self.hubs.welcome.before_quiet = (preset == QUIET).then_some(previous.1.unwrap_or(previous.0));
                self.hubs.widgets = edit.mask;
            }
            if !self.save_hubs() {
                (self.hubs.widgets, self.hubs.welcome.before_quiet) = previous;
                self.hubs.welcome.grid = old;
                self.hubs.welcome.edit = Some(edit);
                return;
            }
        }
        let index = if save {
            self.hubs.welcome_focus.unwrap_or(0)
        } else {
            self.remember_index(Some(edit.before))
        };
        self.scene.invalidate_welcome_cards();
        self.focus_welcome(Some(index));
    }

    fn edit_move(&mut self, index: usize, next: usize) {
        let pair = self
            .welcome_cards()
            .nth(index)
            .zip(self.welcome_cards().nth(next));
        let Some(edit) = &mut self.hubs.welcome.edit else {
            return;
        };
        if edit.held {
            if let Some((a, b)) = pair {
                edit.draft.swap(a, b);
                self.scene.invalidate_welcome_cards();
            }
        }
        self.focus_welcome(Some(next));
    }

    fn edit_key(&mut self, index: usize, key: Keysym, confirm: bool) {
        let count = self.welcome_cards().count().min(LIBRARY_CARD);
        let Some(edit) = &mut self.hubs.welcome.edit else {
            return;
        };
        if key == Keysym::Escape {
            self.finish_edit(false);
        } else if key == Keysym::Menu || key == Keysym::F10 || (confirm && edit.preset.is_some()) {
            self.finish_edit(true);
        } else if let Some(preset) = edit.preset {
            match key {
                Keysym::Right | Keysym::Tab => self.choose_layout(super::super::wrap(preset, 1, PRESETS.len())),
                Keysym::Left | Keysym::ISO_Left_Tab => self.choose_layout(super::super::wrap(preset, -1, PRESETS.len())),
                _ => (),
            }
        } else if confirm || key == Keysym::F8 {
            edit.held = !edit.held;
            self.changed();
        } else if matches!(key, Keysym::Tab | Keysym::ISO_Left_Tab) {
            let col = index % 3;
            if col + 3 < count {
                let large = (key == Keysym::Tab) == (index < 3);
                let mask = 1 << col;
                let old = edit.draft.tall_top;
                edit.draft.tall_top = if large { old | mask } else { old & !mask };
                if old != edit.draft.tall_top {
                    self.scene.invalidate_welcome_cards();
                    self.changed();
                }
            }
        } else if let Some(next) = neighbor(index, key, count) {
            self.edit_move(index, next);
        }
    }

    fn activate_tool(&mut self, tool: usize) {
        match tool {
            0 | 1 => self.start_edit(tool == 1),
            2 => {
                self.customize_welcome();
                self.hubs.row = WIDGETS.len();
            }
            _ => self.customize_welcome(),
        }
    }

    pub(super) fn press_entered(&mut self, key: Keysym) -> Option<HomeAction> {
        let confirm = matches!(key, Keysym::Return | Keysym::KP_Enter | Keysym::space);
        if self.hubs.welcome_focus.is_none() {
            if !confirm
                && !matches!(
                    key,
                    Keysym::Down | Keysym::Menu | Keysym::F10 | Keysym::F9 | Keysym::F6
                )
            {
                return None;
            }
            let index = self.remember_index(self.hubs.welcome.last_card);
            self.focus_welcome(Some(index));
            if confirm || key == Keysym::Down {
                return Some(HomeAction::None);
            }
        }
        let index = self.hubs.welcome_focus?;
        let count = self.welcome_cards().count();
        if self.hubs.welcome.edit.is_some() {
            self.edit_key(index, key, confirm);
        } else if matches!(key, Keysym::Menu | Keysym::F10) {
            self.start_edit(false);
        } else if key == Keysym::F9 {
            self.showcase(true);
        } else if let Some(tool) = self.hubs.welcome.tool {
            match key {
                Keysym::Left => self.hubs.welcome.tool = Some(tool.saturating_sub(1)),
                Keysym::Right => self.hubs.welcome.tool = Some((tool + 1).min(3)),
                Keysym::Up => self.focus_welcome(None),
                Keysym::Down | Keysym::Escape | Keysym::F6 => self.hubs.welcome.tool = None,
                _ if confirm => self.activate_tool(tool),
                _ => return Some(HomeAction::None),
            }
            self.changed();
        } else if confirm {
            return Some(self.activate_welcome_card(index));
        } else if key == Keysym::Escape || (key == Keysym::Up && (index < 3 || index == LIBRARY_CARD)) {
            self.focus_welcome(None);
        } else if key == Keysym::F6 {
            self.hubs.welcome.tool = Some(0);
            self.changed();
        } else if index == LIBRARY_CARD && key == Keysym::Left {
            self.focus_welcome(Some(self.hubs.library_origin));
        } else if let Some(next) = neighbor(index, key, count) {
            self.focus_welcome(Some(next));
        } else if !matches!(key, Keysym::Up | Keysym::Down | Keysym::Left | Keysym::Right) {
            return None;
        }
        Some(HomeAction::None)
    }
}

fn neighbor(i: usize, key: Keysym, count: usize) -> Option<usize> {
    match key {
        Keysym::Right if matches!(i, 2 | 5) && count > LIBRARY_CARD => Some(LIBRARY_CARD),
        Keysym::Right if i % 3 < 2 && i + 1 < count => Some(i + 1),
        Keysym::Left if i % 3 > 0 => Some(i - 1),
        Keysym::Down if i < 3 && i + 3 < count => Some(i + 3),
        Keysym::Up if (3..6).contains(&i) => Some(i - 3),
        _ => None,
    }
}

const PRESETS: [&str; 4] = ["Standard", "Play", "Media", "Quiet"];
const QUIET: usize = 3;
pub(super) const QUIET_WIDGETS: u8 = (1 << Recent as u8) | (1 << Achievements as u8);
const HINTS: [&str; 3] = ["Utilities", "Showcase", "Edit widgets"];
const EDIT_HINTS: [&str; 3] = ["Smaller", "Larger", "Save layout"];

fn tool_rect(layout: Layout, i: usize) -> Rect {
    let d = 67. * (layout.height / 1080.).min(1.5);
    Rect(
        (1398. + 94. * i as f64) * 1.5 - d / 2.,
        layout.height * 0.22 - d / 2.,
        d,
        d,
    )
}

fn hint_rect(layout: Layout, i: usize) -> Rect {
    Rect(
        (1045. + 238. * i as f64) * 1.5,
        layout.height * 0.87,
        350.,
        layout.height * 0.086,
    )
}

impl Home {
    pub(super) fn welcome_toolbar_active(&self) -> bool {
        self.hubs.welcome.tool.is_some()
    }

    pub(in crate::home) fn welcome_footer_mode(&self) -> u64 {
        let mode = match &self.hubs.welcome.edit {
            None => 0,
            Some(edit) if edit.preset.is_some() => 1,
            Some(_) => 2,
        };
        mode | ((self.prompt_style as u64) << 2)
    }

    pub(in crate::home) fn welcome_lifted(&self) -> bool {
        self.hubs.welcome.edit.as_ref().is_some_and(|edit| edit.held)
    }

    pub(super) fn welcome_pointer(&mut self, layout: Layout, x: f64, y: f64) -> Option<HomeAction> {
        let now = Instant::now();
        let count = self.welcome_cards().count();
        let active = self.hubs.welcome_focus;
        let edit = self.hubs.welcome.edit.as_ref();
        let presets = edit.is_some_and(|e| e.preset.is_some());
        if active.is_some() {
            if edit.is_none() {
                if let Some(tool) = (0..4).find(|&i| tool_rect(layout, i).contains(x, y)) {
                    self.activate_tool(tool);
                    return Some(HomeAction::None);
                }
            }
            if let Some(i) = (0..3).find(|&i| hint_rect(layout, i).contains(x, y)) {
                let key = if presets {
                    [Keysym::Left, Keysym::Right, Keysym::Return][i]
                } else if edit.is_some() {
                    [Keysym::ISO_Left_Tab, Keysym::Tab, Keysym::Menu][i]
                } else {
                    [Keysym::F6, Keysym::F9, Keysym::F10][i]
                };
                return self.press_entered(key);
            }
            if x < 900. && y > layout.height * 0.87 {
                return self.press_entered(Keysym::Escape);
            }
            if presets {
                return Some(HomeAction::None);
            }
        }
        let at = x + self.welcome_offset(now);
        let row = y - self.welcome_phase(now).offset(layout);
        let grid = self.hubs.welcome.layout(self.welcome_mask());
        let target = (0..count).find(|&i| grid.rect(layout, i, count).contains(at, row));
        if let Some(next) = target {
            if let Some(edit) = edit {
                if next < LIBRARY_CARD {
                    let place = edit.held;
                    self.edit_move(active.unwrap_or(0), next);
                    if place || active == Some(next) {
                        self.edit_key(next, Keysym::Return, true);
                    }
                }
            } else {
                self.focus_welcome(Some(next));
                if active.is_some() {
                    return Some(self.activate_welcome_card(next));
                }
            }
            return Some(HomeAction::None);
        }
        active.map(|_| HomeAction::None)
    }

    pub(in crate::home) fn paint_welcome_shade(
        &self,
        cr: &Context,
        layout: Layout,
    ) -> Result<(), cairo::Error> {
        let shade = cairo::LinearGradient::new(0., 0., 0., layout.height);
        for (stop, alpha) in [(0., 0.21), (0.28, 0.07), (0.64, 0.26), (1., 0.78)] {
            shade.add_color_stop_rgba(stop, 0.005, 0.009, 0.025, alpha);
        }
        cr.set_source(shade)?;
        cr.paint()
    }

    pub(in crate::home) fn paint_showcase(
        &self,
        cr: &Context,
        layout: Layout,
        time: &str,
    ) -> Result<(), cairo::Error> {
        let u = (layout.height / 1080.).min(1.5);
        label(
            cr,
            time,
            (2670., layout.height * 0.13),
            78. * u,
            300,
            WHITE,
            Align::Right,
        );
        Ok(())
    }

    pub(in crate::home) fn paint_welcome_header(
        &self,
        cr: &Context,
        layout: Layout,
        time: &str,
    ) -> Result<(), cairo::Error> {
        let u = (layout.height / 1080.).min(1.5);
        let hub = &self.hubs.welcome;
        let y = layout.height * 0.096;
        let size = 65. * u;
        self.paint_welcome_tile(cr, Rect(270., y - size * 0.5, size, size))?;
        let title = match &hub.edit {
            Some(edit) if edit.preset.is_some() => "Choose a layout",
            Some(_) => "Edit widgets",
            None => "Welcome",
        };
        label(
            cr,
            title,
            (270. + 86. * u, y + 14. * u),
            42. * u,
            450,
            WHITE,
            Align::Left,
        );
        label(cr, time, (2610., y + 12. * u), 36. * u, 350, WHITE, Align::Right);
        let baseline = layout.height * 0.22 + 9. * u;
        if let Some(edit) = &hub.edit {
            if let Some(p) = edit.preset {
                label(
                    cr,
                    &format!("‹    {}    ›", PRESETS[p]),
                    (270., baseline),
                    32. * u,
                    500,
                    WHITE,
                    Align::Left,
                );
                label(
                    cr,
                    if p == QUIET { "Recently Played and Achievements" } else { "Preview layout" },
                    (2610., baseline),
                    23. * u,
                    400,
                    GREY,
                    Align::Right,
                );
            } else {
                let i = self.hubs.welcome_focus.unwrap_or(0);
                let count = self.welcome_cards().count();
                let paired = count > i % 3 + 3;
                let tall = edit.draft.tall_top & (1 << (i % 3)) != 0;
                let size = if !paired {
                    "Single column"
                } else if tall == (i < 3) {
                    "Large"
                } else {
                    "Small"
                };
                let action = if edit.held {
                    "Move with the arrows, then select to place"
                } else {
                    "Select a widget to pick it up"
                };
                label(cr, action, (270., baseline), 27. * u, 400, WHITE, Align::Left);
                label(cr, size, (2610., baseline), 24. * u, 450, WHITE, Align::Right);
            }
        } else {
            let selected = self.hubs.welcome_focus.and_then(|i| self.welcome_cards().nth(i));
            let action = match selected {
                Some(Achievements) => "Next game",
                Some(Recent) => "View game",
                Some(Downloads) => "Open downloads",
                Some(Captures) => "Open Media Gallery",
                Some(Customize) => "Choose widgets and themes",
                Some(Library) => "Open Game Library",
                _ => "Controller status",
            };
            if let Some(i) = hub.tool {
                label(cr, TOOLS[i], (1960., baseline), 25. * u, 500, WHITE, Align::Right);
            } else if selected.is_some() && selected != Some(Controller) {
                key_hint(
                    cr,
                    self.prompts().confirm,
                    action,
                    270.,
                    baseline,
                    u,
                )?;
            } else {
                label(cr, action, (270., baseline), 24. * u, 400, WHITE, Align::Left);
            }
            for i in 0..4 {
                let rect = tool_rect(layout, i);
                let Rect(x, y, d, _) = rect;
                let focused = hub.tool == Some(i);
                cr.arc(x + d * 0.5, y + d * 0.5, d * 0.5, 0., std::f64::consts::TAU);
                if focused {
                    cr.set_source_rgb(0.95, 0.96, 1.);
                } else {
                    cr.set_source_rgba(0.08, 0.09, 0.12, 0.78);
                }
                cr.fill()?;
                if focused {
                    self.focus_ring(cr, Rect(x - 6., y - 6., d + 12., d + 12.), d / 2. + 6.)?;
                }
                paint_tool(cr, i, rect, focused)?;
            }
        }
        Ok(())
    }

    pub(in crate::home) fn paint_welcome_footer(
        &self,
        cr: &Context,
        layout: Layout,
    ) -> Result<(), cairo::Error> {
        let u = (layout.height / 1080.).min(1.5);
        let edit = self.hubs.welcome.edit.as_ref();
        let pad = self.prompts();
        let (keys, tips) = match edit {
            Some(e) if e.preset.is_some() => (["‹", "›", pad.confirm], ["Previous", "Next", "Apply"]),
            Some(_) => ([pad.left, pad.right, pad.edit], EDIT_HINTS),
            None => ([pad.north, pad.showcase, pad.edit], HINTS),
        };
        let baseline = layout.height * 0.913 + 8. * u;
        key_hint(
            cr,
            self.prompts().back,
            if edit.is_some() { "Cancel" } else { "Back" },
            270.,
            baseline,
            u,
        )?;
        for (i, key) in keys.iter().enumerate() {
            let Rect(x, _, _, _) = hint_rect(layout, i);
            key_hint(cr, key, tips[i], x, baseline, u)?;
        }
        Ok(())
    }
}

fn key_hint(
    cr: &Context,
    key: &str,
    text: &str,
    left: f64,
    baseline: f64,
    u: f64,
) -> Result<(), cairo::Error> {
    let width = (key.chars().count() as f64 * 9. + 14.).max(32.) * u;
    let center = (left + width * 0.5, baseline - 8. * u);
    super::super::rounded(cr, left, center.1 - 16. * u, width, 32. * u, 16. * u);
    cr.set_source_rgb(0.94, 0.95, 0.98);
    cr.fill()?;
    let small = key.chars().count() > 1;
    label(
        cr,
        key,
        (center.0, center.1 + if small { 5. } else { 7. } * u),
        if small { 15. } else { 23. } * u,
        650,
        (0.06, 0.07, 0.09),
        Align::Center,
    );
    label(
        cr,
        text,
        (left + width + 12. * u, baseline),
        22. * u,
        450,
        WHITE,
        Align::Left,
    );
    Ok(())
}

fn paint_tool(cr: &Context, i: usize, Rect(x, y, d, _): Rect, focused: bool) -> Result<(), cairo::Error> {
    use std::f64::consts::TAU;
    cr.save()?;
    cr.translate(x + d / 2., y + d / 2.);
    cr.scale(d / 64., d / 64.);
    if focused {
        cr.set_source_rgb(0.06, 0.07, 0.1);
    } else {
        cr.set_source_rgb(1., 1., 1.);
    }
    cr.set_line_width(2.7);
    cr.set_line_join(cairo::LineJoin::Round);
    match i {
        0 => {
            cr.rotate(0.79);
            cr.move_to(-4., -16.);
            cr.line_to(4., -16.);
            cr.line_to(4., 10.);
            cr.line_to(0., 16.);
            cr.line_to(-4., 10.);
            cr.close_path();
            cr.move_to(-4., -9.);
            cr.line_to(4., -9.);
            cr.stroke()?;
        }
        1 => {
            for (a, b, h) in [(-13., -13., 15.), (-13., 6., 7.), (2., -13., 7.), (2., -2., 15.)] {
                super::super::rounded(cr, a, b, 11., h, 1.5);
                cr.fill()?;
            }
        }
        2 => {
            super::super::rounded(cr, -14., -11., 28., 22., 2.);
            cr.stroke()?;
            cr.arc(6., -5., 2., 0., TAU);
            cr.fill()?;
            cr.move_to(-13., 7.);
            cr.line_to(-5., -2.);
            cr.line_to(2., 5.);
            cr.line_to(6., 2.);
            cr.line_to(13., 8.);
            cr.stroke()?;
        }
        _ => {
            cr.arc(0., 0., 10., 0., TAU);
            cr.set_line_width(5.);
            cr.stroke()?;
            for _ in 0..8 {
                cr.rectangle(-2.5, -15., 5., 5.);
                cr.fill()?;
                cr.rotate(TAU / 8.);
            }
        }
    }
    cr.restore()
}

impl Home {
    pub(super) fn recent_entry(&self) -> Option<&Entry> {
        let (id, _) = self.hubs.recent.first()?;
        self.library.games.iter().find(|game| game.id == *id)
    }

    // Keep the carousel preview cached. Crossfade only this one card when
    // the expanded view has real artwork or game progress to show.
    pub(in crate::home) fn recent_detail_rect(&self, layout: Layout) -> Option<Rect> {
        let game = self.recent_entry()?;
        if game.hero.is_none() && game.image.is_none() {
            return None;
        }
        let i = self.welcome_cards().position(|card| card == Recent)?;
        let rect = self
            .hubs
            .welcome
            .layout(self.welcome_mask())
            .rect(layout, i, self.welcome_cards().count());
        (rect.3 > layout.height * 0.2).then_some(rect)
    }

    pub(in crate::home) fn paint_recent_detail(
        &mut self,
        cr: &Context,
        layout: Layout,
        rect @ Rect(x, y, w, h): Rect,
    ) -> Result<(), cairo::Error> {
        let Some(game) = self.recent_entry() else {
            return Ok(());
        };
        let name = game.label.clone();
        let progress = self.achievement_progress(game);
        let paths = [game.hero.clone(), game.image.clone()];
        let Some(art) = paths.iter().flatten().find_map(|path| self.art(path)) else {
            return Ok(());
        };
        let Some((_, minutes)) = self.hubs.recent.first() else {
            return Ok(());
        };
        cr.save()?;
        super::super::rounded(cr, x, y, w, h, 24.);
        cr.clip();
        image(cr, &art, (x, y, w, h), true)?;
        let shade = cairo::LinearGradient::new(x, y, x, y + h);
        for (t, a) in [(0., 0.81), (0.34, 0.12), (0.68, 0.70), (1., 0.97)] {
            shade.add_color_stop_rgba(t, 0.01, 0.015, 0.03, a);
        }
        cr.set_source(shade)?;
        cr.paint()?;
        let u = (layout.height / 1080.).min(1.5);
        let left = x + 22. * u;
        cr.set_source_rgb(1., 1., 1.);
        paint_card_icon(cr, Recent, x + 19. * u, y + 18. * u, 34. * u)?;
        label(
            cr,
            Recent.title(),
            (x + 58. * u, y + 45. * u),
            21. * u,
            650,
            WHITE,
            Align::Left,
        );
        let base = y + h - 42. * u;
        super::super::native::short_label(cr, &name, (left, base - 48. * u), w - 44. * u, 29. * u, 600);
        label(
            cr,
            &format!("{} h {} min", minutes / 60, minutes % 60),
            (left, base),
            21. * u,
            400,
            WHITE,
            Align::Left,
        );
        if let Some((done, total)) = progress.unlocked.zip(progress.total).filter(|&(_, t)| t > 0) {
            let ratio = (done as f64 / total as f64).min(1.);
            let green = (0.39, 0.93, 0.63);
            label(
                cr,
                &format!("{done}/{total} earned   ·   {:.0}%", (ratio * 100.).round()),
                (x + w - 22. * u, base),
                21. * u,
                500,
                WHITE,
                Align::Right,
            );
            paint_card_progress(cr, layout, rect, Some(ratio), green)?;
        }
        cr.restore()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn home() -> Home {
        let mut home = Home::new_before_catalog();
        home.reduced_motion = true;
        home.intro.done = true;
        home.hubs = Hubs {
            widgets: 31,
            ..Default::default()
        };
        home
    }

    #[test]
    fn all_widget_masks_and_splits_have_disjoint_reachable_targets() {
        for mask in 0..32 {
            for split in 0..8 {
                let mut grid = Grid::default().reflow(mask);
                grid.tall_top = split;
                let cells: Vec<_> = grid.cards(mask).collect();
                let n = cells.len();
                for (i, card) in cells.iter().enumerate() {
                    assert!(!cells[..i].contains(card));
                    assert!(
                        i == 0
                            || i == LIBRARY_CARD
                            || [Keysym::Up, Keysym::Left]
                                .into_iter()
                                .any(|k| neighbor(i, k, n).is_some())
                    );
                    for height in [1215., 1620., 1800., 2160.] {
                        let layout = Layout { height };
                        let Rect(x, y, w, h) = grid.rect(layout, i, n);
                        assert!(y + h < height);
                        assert!(
                            y + Phase {
                                entered: 1.,
                                ..Default::default()
                            }
                            .offset(layout)
                                > height * 0.28
                        );
                        for j in 0..i {
                            let Rect(a, b, c, d) = grid.rect(layout, j, n);
                            assert!(a + c <= x || x + w <= a || b + d <= y || y + h <= b);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn showcase_cycles_only_opted_in_photos_and_preserves_the_selected_wallpaper() {
        let mut home = home();
        home.root = super::super::tests::root();
        let base = home.root.join("state/screenshots/Local");
        fs::create_dir_all(&base).unwrap();
        for name in ["first.png", "second.png", "not-favorite.png"] {
            ::image::RgbImage::new(6, 4).save(base.join(name)).unwrap();
        }
        home.hubs = Hubs::load(&home.root);
        let background = home.welcome_wallpaper_path();
        home.update_media(crate::capture::media_library(&home.root));
        home.hubs.album.favorites = [base.join("first.png"), base.join("second.png")].into();
        home.focus_welcome(Some(1));
        home.showcase(true);
        let now = Instant::now();
        home.welcome_idle(now);
        assert_eq!(home.showcase_slides(now).count(), 0);
        home.wake_welcome();
        home.customize_welcome();
        home.activate_hub(View::Customize, WIDGETS.len() + 2);
        home.hub_back();
        assert!(Hubs::load(&home.root).album.slideshow);
        home.reduced_motion = false;
        home.showcase(true);
        let mut renderer = smithay::backend::renderer::pixman::PixmanRenderer::new().unwrap();
        let mut scene = crate::home::Scene::default();
        home.intro.notices = false;
        for n in 1..=4 {
            let at = now + Duration::from_secs(n * 5);
            home.welcome_idle(at);
            assert!(home.welcome_moving(at));
            assert_eq!(home.showcase_slides(at).count(), if n == 1 { 1 } else { 2 });
            let settled = at + Duration::from_secs(2);
            let frames: Vec<_> = home.showcase_slides(settled).collect();
            assert_eq!(frames.len(), 1);
            assert_eq!(frames[0].0, (n % 2) as usize);
            assert_eq!(frames[0].3, 1.);
            assert_eq!(home.welcome_wallpaper_path(), background);
            let middle = at + Duration::from_millis(550);
            let fade = scene.render(&mut home, &mut renderer, (1280, 800), 1., middle, "12:00", 0);
            let steady = scene.render(&mut home, &mut renderer, (1280, 800), 1., settled, "12:00", 0);
            assert_eq!(steady.len(), 3, "clock, photo, original wallpaper");
            assert_eq!(fade.len(), steady.len() + usize::from(n > 1));
        }
        assert!(!home.art.contains_key(&base.join("not-favorite.png")));
        assert!(home.wake_welcome());
        assert_eq!(home.hubs.welcome_focus, Some(1));
        home.welcome_idle(now + Duration::from_secs(25));
        assert_eq!(home.showcase_slides(now).count(), 0);
        fs::remove_dir_all(home.root).unwrap();
    }

    #[test]
    fn incoming_download_does_not_change_the_highlight_or_a_layout_draft() {
        let mut home = home();
        home.focus_welcome(Some(4));
        for n in 1..=2 {
            if n == 2 {
                home.start_edit(true);
                home.press_inner(Keysym::Left);
            }
            let cards = home.welcome_cards().collect::<Vec<_>>();
            let focus = home.hubs.welcome_focus;
            assert!(home.apply_welcome_snapshot(WelcomeSnapshot {
                account: None,
                achievements: BTreeMap::new(),
                details: Details::default(),
                downloads: Some(SteamDownloads { count: n, received: 0, bytes: 2048 }),
                recent: SteamHistory::default(),
            }));
            assert_eq!(home.welcome_cards().collect::<Vec<_>>(), cards);
            assert_eq!(home.hubs.welcome_focus, focus);
        }
    }

    #[test]
    fn quiet_is_a_cancelable_preview_and_preserves_hidden_widgets_on_restart() {
        let mut home = home();
        home.root = super::super::tests::root();
        home.hubs.widgets = 27;
        home.focus_welcome(Some(4));
        for save in [false, true] {
            home.start_edit(true);
            home.press_inner(Keysym::Left);
            assert_eq!(home.welcome_cards().collect::<Vec<_>>(), [Recent, Achievements, Customize]);
            assert!(home.hubs.welcome_focus.unwrap() < 3);
            assert_eq!(home.hubs.widgets, 27);
            home.press_inner(if save { Keysym::Return } else { Keysym::Escape });
            if !save {
                assert_eq!(home.hubs.welcome_focus, Some(4));
                assert_eq!(home.hubs.widgets, 27);
            }
        }
        home.hubs = Hubs::load(&home.root);
        assert_eq!(home.hubs.widgets, QUIET_WIDGETS);
        home.focus_welcome(Some(0));
        home.start_edit(true);
        home.press_inner(Keysym::Return);
        assert_eq!(Hubs::load(&home.root).widgets, 27);
        fs::remove_dir_all(home.root).unwrap();
    }

    #[test]
    fn edit_cancel_then_commit_and_restart() {
        let mut home = home();
        let root = std::env::temp_dir().join(format!(
            "wc-widget-test-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir_all(root.join("state")).unwrap();
        home.root = root.clone();
        home.press_inner(Keysym::Down);
        for save in [false, true] {
            for key in [
                Keysym::F10,
                Keysym::Return,
                Keysym::Right,
                Keysym::Tab,
                Keysym::Return,
            ] {
                home.press_inner(key);
            }
            assert_eq!(home.welcome_cards().nth(1), Some(Recent));
            assert_eq!(home.hubs.welcome.grid, Grid::default());
            assert_eq!(home.page, Page::Games);
            assert!(!root.join("state/hubs.conf").exists());
            home.press_inner(if save { Keysym::Menu } else { Keysym::Escape });
            assert_eq!(home.hubs.welcome_focus, Some(usize::from(save)));
        }
        let loaded = Hubs::load(&root);
        assert_eq!(loaded.welcome.grid.tall_top, 3);
        assert_eq!(loaded.welcome.grid.order[1], Recent);
        assert_eq!(loaded.welcome.grid, home.hubs.welcome.grid);
        fs::remove_dir_all(root).unwrap();
        assert!(Grid::parse("012344", "1").is_none());
        assert!(Grid::parse("012345", "8").is_none());
    }

    #[test]
    fn up_returns_to_carousel_from_top_cards_toolbar_and_library() {
        let mut home = home();
        for top in 0..3 {
            home.focus_welcome(Some(top + 3));
            home.press_inner(Keysym::Up);
            assert_eq!(home.hubs.welcome_focus, Some(top));
            home.press_inner(Keysym::Up);
            assert!(home.carousel_focused());
        }
        home.focus_welcome(Some(LIBRARY_CARD));
        home.press_inner(Keysym::Up);
        assert!(home.carousel_focused());
        home.press_inner(Keysym::F6);
        assert!(home.welcome_toolbar_active());
        home.press_inner(Keysym::Up);
        assert!(home.carousel_focused());
    }

    #[test]
    fn back_from_library_restores_the_panned_hub() {
        let mut home = home();
        home.focus_welcome(Some(5));
        home.press_inner(Keysym::Right);
        assert_eq!(home.hubs.welcome_focus, Some(LIBRARY_CARD));
        home.library.open = true;
        home.press_inner(Keysym::F6);
        assert_eq!(home.overlay, Overlay::Hubs);
        home.press_inner(Keysym::Escape);
        assert!(home.library.open);
        home.press_inner(Keysym::Escape);
        assert_eq!(home.hubs.welcome_focus, Some(LIBRARY_CARD));
        home.press_inner(Keysym::Left);
        assert_eq!(home.hubs.welcome_focus, Some(5));
    }

    #[test]
    fn showcase_wakes_without_activating_downloads_and_restores_focus() {
        let mut home = home();
        for key in [Keysym::Down, Keysym::Right, Keysym::F9] {
            home.press_inner(key);
        }
        assert_eq!(home.welcome_phase(Instant::now()).clock, 1.);
        assert!(matches!(home.press_inner(Keysym::Return), HomeAction::None));
        assert_eq!(home.hubs.welcome_focus, Some(1));
        assert_eq!(home.welcome_phase(Instant::now()).hidden, 0.);
        assert!(matches!(
            home.press_inner(Keysym::Return),
            HomeAction::SteamPage(_)
        ));
        home.press_inner(Keysym::Up);
        assert!(home.carousel_focused());
        home.press_inner(Keysym::Down);
        assert_eq!(home.hubs.welcome_focus, Some(1));
    }

    #[test]
    fn showcase_retains_gradient_after_cards_and_respects_recording_and_editing() {
        let mut home = home();
        home.reduced_motion = false;
        home.press_inner(Keysym::Down);
        home.hubs.welcome.idle = 1;
        let future = Instant::now() + Duration::from_secs(65);
        home.recording_manual = true;
        home.welcome_idle(future);
        assert!(!home.hubs.welcome.showcase);
        home.recording_manual = false;
        home.press_inner(Keysym::Menu);
        home.welcome_idle(future);
        assert!(!home.hubs.welcome.showcase);
        home.press_inner(Keysym::Escape);
        home.welcome_idle(future);
        assert!(home.hubs.welcome.showcase);
        let start = home.hubs.welcome.fade.unwrap().0;
        let phase = home.welcome_phase(start + Duration::from_millis(630));
        assert_eq!(phase.hidden, 1.);
        assert!(phase.shade > 0.4 && phase.clock > 0.);
        let end = home.welcome_phase(start + Duration::from_millis(1400));
        assert_eq!((end.hidden, end.shade, end.clock), (1., 0., 1.));
        assert!(matches!(home.click_inner(0.5, 0.6, start), HomeAction::None));
        assert!(!home.hubs.welcome.showcase);
    }
}
