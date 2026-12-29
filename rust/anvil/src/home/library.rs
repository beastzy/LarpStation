//! The full-screen All Games and All Apps pages.
use cairo::Context;
use smithay::input::keyboard::Keysym;

use super::{
    bounded, image,
    native::{label, wrapped_label, Align},
    rounded, steam_games,
    visual::{paint_hub_panel, Layout, Rect, DESIGN_WIDTH},
    Entry, Home, HomeAction, Overlay, Page, APP_LIMIT, GAME_LIMIT,
};
use std::{collections::HashMap, fs, time::Instant};

pub(super) const LIBRARY_WAVE: &str = "ui/library-wave.png";
const COLUMNS: usize = 5;
const STAGGER: f64 = 0.018;
const APP_FADE: f64 = 0.24;
const GAME_FADE: f64 = 0.20;

const TABS: [&str; 3] = ["Installed", "Favorites", "Collections"];
const SORTS: [&str; 4] = ["Name A–Z", "Name Z–A", "Recently opened", "Most played"];
const SCROLL_SECONDS: f64 = 0.19;

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
enum Focus {
    #[default]
    Grid,
    Sort,
    Collection,
    Tabs,
}

#[derive(Debug, Default)]
struct Browse {
    tab: usize,
    sort: usize,
    // A separate bookmark per tab survives filtering and catalog refreshes.
    selected: [Option<String>; 3],
}

#[derive(Debug, Default)]
pub(super) struct Library {
    pub(super) open: bool,
    pages: [Browse; 2],
    collection: usize,
    focus: Focus,
    scroll: Option<(Instant, f64)>,
    order: Vec<usize>,
    pub(super) view_revision: u64,
    pub(super) selected: usize,
    pub(super) offset: f64,
    pub(super) entered: Option<Instant>,
    pub(super) revision: u64,
    pub(super) games: Vec<Entry>,
    pub(super) apps: Vec<Entry>,
}

impl Library {
    fn browse(&self, page: Page) -> &Browse {
        &self.pages[usize::from(page == Page::Apps)]
    }

    pub(super) fn stop_scroll(&mut self) {
        self.scroll = None;
    }

    pub(super) fn offset_at(&self, now: Instant) -> f64 {
        let Some((start, from)) = self.scroll else {
            return self.offset;
        };
        let t = (now.saturating_duration_since(start).as_secs_f64() / SCROLL_SECONDS).min(1.);
        self.offset + (from - self.offset) * (1. - t).powi(3)
    }

    fn scroll_to(&mut self, target: f64, animate: bool) {
        if !animate {
            self.scroll = None;
        } else if self.offset != target {
            let now = Instant::now();
            self.scroll = Some((now, self.offset_at(now)));
        }
        self.offset = target;
    }

    pub(super) fn opacity(&self, now: Instant, index: usize, games: bool) -> f64 {
        let Some(start) = self.entered else {
            return 1.0;
        };
        let elapsed = now.saturating_duration_since(start).as_secs_f64();
        let (delay, duration) = if games {
            (0.0, GAME_FADE)
        } else {
            ((index % COLUMNS) as f64 * STAGGER, APP_FADE)
        };
        let progress = ((elapsed - delay) / duration).clamp(0.0, 1.0);
        1.0 - (1.0 - progress).powi(3)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Grid {
    pub(super) top: f64,
    bottom: f64,
    first: f64,
    size: f64,
    gap: f64,
    font_scale: f64,
    games: bool,
}

impl Grid {
    pub(super) fn new(layout: Layout, page: Page) -> Self {
        let games = page == Page::Games;
        let font_scale = (layout.height / super::visual::DESIGN_HEIGHT).min(1.0);
        Self {
            top: layout.y(438.),
            bottom: layout.height,
            first: layout.y(466.),
            size: 456.,
            gap: 33.,
            font_scale,
            games,
        }
    }

    pub(super) fn size(self) -> f64 {
        self.size
    }

    pub(super) fn app_outline(self, Rect(x, y, side, _): Rect, contrast: bool) -> (Rect, f64) {
        let inset = if contrast { 2.5 } else { super::visual::FOCUS_STROKE / 2. };
        let size = side - 2. * inset;
        (Rect(x + inset, y + inset, size, size), 66. * self.font_scale - inset)
    }

    pub(super) fn cell(self, index: usize, offset: f64) -> Rect {
        let x = 261. + (index % COLUMNS) as f64 * (self.size + self.gap);
        let y = self.first + (index / COLUMNS) as f64 * (self.size + self.gap) - offset;
        Rect(x, y, self.size, self.size)
    }

    pub(super) fn visible(self, count: usize, offset: f64) -> std::ops::Range<usize> {
        let stride = self.size + self.gap;
        let row = |y: f64| ((y + offset - self.first) / stride).floor().max(0.0) as usize;
        let start = row(self.top).saturating_mul(COLUMNS).min(count);
        let end = (row(self.bottom) + 1).saturating_mul(COLUMNS).min(count);
        start..end
    }

    fn tab(self, index: usize) -> Rect {
        let (x, w) = [(237., 236.), (502., 260.), (786., 314.)][index];
        Rect(x, self.bottom * 0.119, w, self.bottom * 0.064)
    }

    pub(super) fn sort(self) -> Rect {
        let d = self.font_scale * 120.;
        Rect(130. - d / 2., self.first + 84. * self.font_scale, d, d)
    }

    fn collection(self) -> Rect {
        Rect(261., self.bottom * 0.185, 640., self.bottom * 0.049)
    }

    fn max_offset(self, count: usize) -> f64 {
        if count == 0 {
            return 0.0;
        }
        let Rect(_, y, _, side) = self.cell(count - 1, 0.0);
        (y + side + self.bottom * 0.05 - self.bottom).max(0.0)
    }
}

impl Home {
    pub(super) fn library_tab(&self) -> Option<usize> {
        self.library.open.then(|| self.library.browse(self.page).tab)
    }

    pub(super) fn open_library(&mut self) {
        self.library.open = true;
        self.library.focus = Focus::Grid;
        self.refresh_library_view();
        self.library.stop_scroll();
        self.library.entered = (!self.reduced_motion).then(Instant::now);
        self.library.revision = self.library.revision.wrapping_add(1);
        self.header_focus = None;
        self.action_focus = 0;
        self.carousel_motion = None;
        self.notice = None;
        if self.page == Page::Games {
            if let Some(request) = &self.game_catalog_requests {
                let _ = request.send(self.library.revision);
            } else {
                self.update_game_library(steam_games(&self.root));
            }
        }
        self.changed();
    }

    pub(super) fn update_game_library(&mut self, mut games: Vec<Entry>) {
        self.favorites.prioritize(Page::Games, &mut games);
        if self.games == games {
            return;
        }
        let mut catalog = games.clone();
        super::sort_catalog(&mut catalog);
        self.library.games = catalog;
        let was_library_tile = self.game == self.games.len().min(GAME_LIMIT) + 1;
        self.games = games;
        self.scan_themes();
        let end = self.games.len().min(GAME_LIMIT) + 1;
        self.game = if was_library_tile { end } else { self.game.min(end) };
        if self.library.open && self.page == Page::Games {
            self.refresh_library_view();
        }
        self.library.revision = self.library.revision.wrapping_add(1);
        self.scene.invalidate_games();
        self.changed();
    }

    fn library_catalog(&self) -> &[Entry] {
        match self.page {
            Page::Games => &self.library.games,
            Page::Apps => &self.library.apps,
            Page::Settings => &[],
        }
    }

    pub(super) fn library_entry(&self, index: usize) -> Option<&Entry> {
        self.library_catalog().get(*self.library.order.get(index)?)
    }

    pub(super) fn library_count(&self) -> usize {
        self.library.order.len()
    }

    pub(super) fn library_focused(&self, index: usize) -> bool {
        self.header_focus.is_none() && self.library.focus == Focus::Grid && index == self.library.selected
    }

    pub(super) fn refresh_library_history(&mut self) {
        if self.page == Page::Games && self.library.browse(self.page).sort >= 2 {
            self.refresh_library_view();
        }
    }

    pub(super) fn refresh_library_collections(&mut self) {
        if self.page == Page::Games && self.library.browse(self.page).tab == 2 {
            self.refresh_library_view();
        }
    }

    // Rebuild only on data/filter changes. The frame path only indexes visible items.
    pub(super) fn refresh_library_view(&mut self) {
        if !self.library.open {
            return;
        }
        self.library.collection = self
            .library
            .collection
            .min(self.hubs.collections.len().saturating_sub(1));
        let page = self.page;
        let browse = self.library.browse(page);
        let catalog = self.library_catalog();
        let group = self.hubs.collections.values().nth(self.library.collection);
        let mut order: Vec<_> = (0..catalog.len())
            .filter(|&i| match browse.tab {
                1 => self.favorites.contains(page, &catalog[i].id),
                2 => group.is_some_and(|ids| ids.contains(&catalog[i].id)),
                _ => true,
            })
            .collect();
        match browse.sort {
            0 | 1 => {
                // Games are already alphabetic. Apps keep a separate last-used order.
                if page == Page::Apps {
                    order.sort_by_cached_key(|&i| gio::glib::casefold(&catalog[i].label));
                }
                if browse.sort == 1 {
                    order.reverse();
                }
            }
            sort if page == Page::Games => {
                let stats: HashMap<_, _> = self
                    .hubs
                    .recent
                    .iter()
                    .enumerate()
                    .map(|(rank, (id, minutes))| (id, (rank, *minutes)))
                    .collect();
                order.sort_by_key(|&i| {
                    let id = &catalog[i].id;
                    let (rank, minutes) = stats.get(id).copied().unwrap_or((usize::MAX, 0));
                    if sort == 3 {
                        u64::MAX - minutes
                    } else if Some(id) == self.favorites.recent_game.as_ref() {
                        0
                    } else {
                        rank.saturating_add(1) as u64
                    }
                });
            }
            _ => {}
        }
        let saved = browse.selected[browse.tab].as_ref();
        let position = saved
            .and_then(|id| order.iter().position(|&i| &catalog[i].id == id))
            .unwrap_or_else(|| {
                if saved.is_some() {
                    self.library.selected.min(order.len().saturating_sub(1))
                } else {
                    0
                }
            });
        self.library.order = order;
        self.library.view_revision = self.library.view_revision.wrapping_add(1);
        let notice = self.notice.take();
        self.select_library(position);
        self.notice = notice;
        self.library.stop_scroll();
    }

    pub(super) fn switch_library_tab(&mut self, delta: isize) {
        let n = if self.page == Page::Games { 3 } else { 2 };
        let browse = &mut self.library.pages[usize::from(self.page == Page::Apps)];
        browse.tab = super::wrap(browse.tab, delta, n);
        self.header_focus = None;
        if self.library.focus != Focus::Tabs {
            self.library.focus = Focus::Grid;
        }
        self.library.entered = (!self.reduced_motion).then(Instant::now);
        self.refresh_library_view();
    }

    fn cycle_library_sort(&mut self) {
        let browse = &mut self.library.pages[usize::from(self.page == Page::Apps)];
        browse.sort = (browse.sort + 1) % if self.page == Page::Games { 4 } else { 3 };
        self.refresh_library_view();
    }

    pub(super) fn choose_library_collection(&mut self, row: usize) {
        if self.library.collection != row {
            self.library.collection = row;
            self.library.pages[0].selected[2] = None;
            self.refresh_library_view();
        }
        self.library.focus = if self.library.order.is_empty() { Focus::Collection } else { Focus::Grid };
        self.changed();
    }

    fn select_library(&mut self, index: usize) {
        let grid = Grid::new(
            Layout {
                height: self.view_height,
            },
            self.page,
        );
        let id = self.library_entry(index).map(|entry| entry.id.clone());
        let browse = &mut self.library.pages[usize::from(self.page == Page::Apps)];
        browse.selected[browse.tab] = id;
        self.library.selected = index;
        let mut offset = 0.;
        if index >= COLUMNS {
            let Rect(_, top, _, size) = grid.cell(index, 0.0);
            let pad = self.view_height * 0.03;
            let min = (top + size + pad - grid.bottom).max(0.0);
            let max = (top - pad - grid.top).max(min);
            offset = self
                .library
                .offset
                .clamp(min, max)
                .min(grid.max_offset(self.library_count()));
        }
        self.library.scroll_to(offset, !self.reduced_motion);
        self.notice = None;
        self.changed();
    }

    pub(crate) fn scroll_library(&mut self, wheel_steps: f64) -> bool {
        if !self.library.open || !self.visible || self.overlay != Overlay::None || self.launch.is_some() {
            return false;
        }
        let grid = Grid::new(
            Layout {
                height: self.view_height,
            },
            self.page,
        );
        let step = (grid.bottom - grid.top).powf(2.0 / 3.0);
        let offset =
            (self.library.offset - wheel_steps * step).clamp(0.0, grid.max_offset(self.library_count()));
        if self.library.offset != offset {
            self.library.scroll_to(offset, !self.reduced_motion);
            self.library.entered = None;
            self.changed();
        }
        true
    }

    pub(super) fn library_animating(&self, now: Instant) -> bool {
        if !self.library.open || !matches!(self.overlay, Overlay::None | Overlay::Control) {
            return false;
        }
        let grid = Grid::new(
            Layout {
                height: self.view_height,
            },
            self.page,
        );
        self.library.offset_at(now) != self.library.offset
            || grid
                .visible(self.library_count(), self.library.offset)
                .any(|index| self.library.opacity(now, index, self.page == Page::Games) < 1.)
    }

    pub(super) fn press_library(&mut self, sym: Keysym) -> HomeAction {
        let selected = self.library.selected;
        if let Some(item) = self.header_focus {
            let action = self.press_header(item, sym);
            if self.library.open
                && self.header_focus.is_none()
                && matches!(sym, Keysym::Down | Keysym::Escape)
            {
                self.select_library(selected);
            }
            return action;
        }
        let in_collections = self.library.browse(self.page).tab == 2;
        let confirm = matches!(sym, Keysym::Return | Keysym::KP_Enter | Keysym::space);
        match (self.library.focus, sym) {
            (_, Keysym::F8) => self.cycle_library_sort(),
            (Focus::Tabs, Keysym::Left) => self.switch_library_tab(-1),
            (Focus::Tabs, Keysym::Right) => self.switch_library_tab(1),
            (Focus::Tabs, Keysym::Up) => self.header_focus = Some(super::HeaderItem::Search),
            (Focus::Tabs, Keysym::Down) => self.library.focus = Focus::Sort,
            (Focus::Sort | Focus::Collection, Keysym::Up) => self.library.focus = Focus::Tabs,
            (Focus::Sort, Keysym::Right) if in_collections => self.library.focus = Focus::Collection,
            (Focus::Collection, Keysym::Left) => self.library.focus = Focus::Sort,
            (Focus::Sort, Keysym::Right) => {
                self.library.focus = Focus::Grid;
                self.select_library(selected);
            }
            (Focus::Grid, Keysym::Left) if selected % COLUMNS == 0 => self.library.focus = Focus::Sort,
            (Focus::Sort, _) if confirm => self.cycle_library_sort(),
            (Focus::Collection, _) if confirm => self.pick_collection(self.library.collection),
            (Focus::Grid, Keysym::Up) if selected < COLUMNS => self.library.focus = Focus::Sort,
            (Focus::Grid, _) | (_, Keysym::F6) => return self.press_library_grid(sym),
            _ if confirm || matches!(sym, Keysym::Down | Keysym::Escape) => {
                self.library.focus = Focus::Grid;
                self.select_library(selected);
            }
            _ => return HomeAction::None,
        }
        self.changed();
        HomeAction::None
    }

    fn press_library_grid(&mut self, sym: Keysym) -> HomeAction {
        let selected = self.library.selected;
        let step = match sym {
            Keysym::Menu if self.library_count() > 0 => {
                self.action_menu();
                return HomeAction::None;
            }
            Keysym::F6 if self.page == Page::Games => {
                self.open_collections();
                return HomeAction::None;
            }
            Keysym::Escape => {
                // Return to the exact tile or Hub card that opened this grid.
                self.library.open = false;
                self.library.entered = None;
                self.notice = None;
                self.changed();
                return HomeAction::None;
            }
            Keysym::Left if selected % COLUMNS == 0 => return HomeAction::None,
            Keysym::Right if selected % COLUMNS == COLUMNS - 1 => return HomeAction::None,
            Keysym::Down if (selected / COLUMNS + 1) * COLUMNS >= self.library_count() => {
                return HomeAction::None
            }
            Keysym::Left => -1,
            Keysym::Right => 1,
            Keysym::Up => -(COLUMNS as isize),
            Keysym::Down => COLUMNS as isize,
            Keysym::Return | Keysym::KP_Enter | Keysym::space => return self.activate_library(),
            _ => return HomeAction::None,
        };
        let index = bounded(selected, step, self.library_count());
        if index != selected {
            self.library.entered = None;
            self.select_library(index);
        }
        HomeAction::None
    }

    pub(super) fn click_library(&mut self, layout: Layout, x: f64, y: f64) -> HomeAction {
        let grid = Grid::new(layout, self.page);
        let tab = self.library.browse(self.page).tab;
        let n = if self.page == Page::Games { 3 } else { 2 };
        if let Some(index) = (0..n).find(|&i| grid.tab(i).contains(x, y)) {
            self.switch_library_tab(index as isize - tab as isize);
            return HomeAction::None;
        }
        if grid.sort().contains(x, y) {
            self.cycle_library_sort();
            return HomeAction::None;
        }
        if tab == 2 && grid.collection().contains(x, y) {
            self.pick_collection(self.library.collection);
            return HomeAction::None;
        }
        if y < grid.top {
            return HomeAction::None;
        }
        let offset = self
            .library
            .offset_at(self.last_frame_time.unwrap_or_else(Instant::now));
        if let Some(index) = grid
            .visible(self.library_count(), offset)
            .find(|index| grid.cell(*index, offset).contains(x, y))
        {
            self.library.focus = Focus::Grid;
            self.select_library(index);
            return self.activate_library();
        }
        HomeAction::None
    }

    pub(super) fn activate_library(&mut self) -> HomeAction {
        let Some(entry) = self.library_entry(self.library.selected).cloned() else {
            return HomeAction::None;
        };
        if self.page == Page::Games {
            HomeAction::LaunchGame {
                id: entry.id,
                title: entry.label,
                art: entry.hero,
            }
        } else {
            HomeAction::LaunchApp(entry.id)
        }
    }

    pub(crate) fn promote_app(&mut self, id: &str) {
        if let Some(index) = self.library.apps.iter().position(|entry| entry.id == id) {
            super::move_to_front(&mut self.library.apps, index);
            self.save_recent_order("app_order", &self.library.apps);
            self.apps = self.library.apps.clone();
            self.favorites.prioritize(Page::Apps, &mut self.apps);
            self.app = self
                .apps
                .iter()
                .take(APP_LIMIT)
                .position(|entry| entry.id == id)
                .unwrap_or(0);
            if self.library.open && self.page == Page::Apps {
                self.refresh_library_view();
            }
            self.scene.invalidate_apps();
            self.changed();
        }
    }

    pub(super) fn save_recent_order(&self, file: &str, entries: &[Entry]) {
        let mut order = String::new();
        // Preserve the existing recency history even when fewer entries fit on Home.
        const RECENT_HISTORY: usize = 14;
        for entry in entries.iter().take(RECENT_HISTORY) {
            order.push_str(&entry.id);
            order.push('\n');
        }
        if let Err(error) = fs::write(self.root.join(file), order) {
            tracing::warn!(%error, file, "Could not save launcher order");
        }
    }

    pub(super) fn refresh_libraries(&mut self) {
        self.update_game_library(steam_games(&self.root));
        let mut apps = super::apps();
        let previous = self.library.apps.iter().map(|entry| entry.id.as_str());
        super::order_entries(&mut apps, previous);
        self.library.apps = apps;
        self.apps = self.library.apps.clone();
        self.favorites.prioritize(Page::Apps, &mut self.apps);
        self.refresh_library_view();
    }

    pub(super) fn paint_library_heading(&self, cr: &Context, grid: Grid) -> Result<(), cairo::Error> {
        let count = self.library_count();
        let browse = self.library.browse(self.page);
        let white = (1., 1., 1.);
        let muted = if self.high_contrast {
            white
        } else {
            (0.75, 0.77, 0.82)
        };
        let scale = grid.font_scale;
        let focused = |focus| self.header_focus.is_none() && self.library.focus == focus;
        let outline = |rect: Rect, radius: f64| {
            self.focus_ring(cr, rect, radius)
        };
        for (i, title) in TABS.iter().take(if grid.games { 3 } else { 2 }).enumerate() {
            let rect @ Rect(x, y, _, h) = grid.tab(i);
            let active = i == browse.tab;
            if active && focused(Focus::Tabs) {
                outline(rect, 6.)?;
            }
            label(cr, title, (x + 24., y + h * 0.68), 50. * scale, 350,
                if active || self.high_contrast { white } else { (0.49, 0.50, 0.54) }, Align::Left);
        }
        let sort @ Rect(x, y, d, _) = grid.sort();
        sort.fill(cr, d / 2., (0.12, 0.13, 0.15, 0.78))?;
        if focused(Focus::Sort) {
            outline(sort, d / 2.)?;
        }
        cr.set_source_rgb(0.87, 0.88, 0.91);
        cr.set_line_width(6. * scale);
        for i in 0..3 {
            let cy = y + d * (0.32 + 0.14 * i as f64);
            cr.move_to(x + d * 0.46, cy);
            cr.line_to(x + d * (0.76 - 0.055 * i as f64), cy);
        }
        cr.move_to(x + d * 0.34, y + d * 0.30);
        cr.line_to(x + d * 0.34, y + d * 0.68);
        cr.move_to(x + d * 0.24, y + d * 0.56);
        cr.line_to(x + d * 0.34, y + d * 0.70);
        cr.line_to(x + d * 0.44, y + d * 0.56);
        cr.stroke()?;
        let baseline = grid.bottom * 0.222;
        if browse.tab == 2 {
            let rect @ Rect(x, _, w, _) = grid.collection();
            if focused(Focus::Collection) {
                outline(rect, 6.)?;
            }
            let name = self.hubs.collections.keys().nth(self.library.collection);
            super::native::short_label(cr, name.map_or("No collections", String::as_str),
                (x + 18., baseline), w - 90., 38. * scale, 400);
            if self.hubs.collections.len() > 1 {
                label(cr, "⌄", (x + w - 36., baseline), 44. * scale, 400, white, Align::Center);
            }
        }
        if focused(Focus::Sort) || browse.sort != 0 {
            let end = grid.cell(COLUMNS - 1, 0.).0 + grid.size;
            label(cr, &format!("Sort by: {}", SORTS[browse.sort]), (end, baseline),
                37. * scale, 350, muted, Align::Right);
        }
        if count == 0 {
            let message = match browse.tab {
                1 => "Pin items to Home from Options to see them here.",
                2 if self.hubs.collections.is_empty() => "Create a collection from a Game Hub.",
                2 => "No installed games in this collection.",
                _ if grid.games => "No installed games found.",
                _ => "No applications found.",
            };
            label(
                cr,
                message,
                (DESIGN_WIDTH / 2., grid.bottom * 0.54),
                43. * scale,
                400,
                muted,
                Align::Center,
            );
        }
        Ok(())
    }

    pub(super) fn paint_library_cell(
        &self,
        cr: &Context,
        grid: Grid,
        Rect(left, top, side, _): Rect,
        entry: &Entry,
        art: Option<&cairo::ImageSurface>,
    ) -> Result<(), cairo::Error> {
        let scale = grid.font_scale;
        let center = left + side / 2.0;
        if grid.games {
            let pad = 6.;
            let tile = side - 2.0 * pad;
            let x = left + pad;
            let y = top + pad;
            cr.save()?;
            rounded(cr, x, y, tile, tile, 3.);
            cr.clip();
            cr.set_source_rgb(0.11, 0.13, 0.16);
            cr.paint()?;
            if let Some(art) = art {
                image(cr, art, (x, y, tile, tile), true)?;
            } else {
                let name: String = entry.label.chars().take(12).collect();
                label(
                    cr,
                    &name,
                    (center, y + tile / 2.0 + 12.0 * scale),
                    42.0 * scale,
                    700,
                    (1.0, 1.0, 1.0),
                    Align::Center,
                );
            }
            cr.restore()?;
        } else {
            paint_hub_panel(cr, Rect(left, top, side, side), 66. * scale)?;
            let icon = (276.0 * scale).min(DESIGN_WIDTH * 0.052);
            let spacing = 30.0 * scale;
            let name_top = wrapped_label(
                cr,
                &entry.label,
                (center, top + side / 2.0 + (icon + spacing) / 2.0),
                side - 60.0 * scale,
                42.0 * scale,
            );
            if let Some(art) = art {
                image(
                    cr,
                    art,
                    (center - icon / 2.0, name_top - spacing - icon, icon, icon),
                    false,
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn paint_library_focus(
        &self,
        cr: &Context,
        grid: Grid,
        rect @ Rect(left, top, side, _): Rect,
    ) -> Result<(), cairo::Error> {
        if !grid.games {
            let (bounds, radius) = grid.app_outline(rect, self.high_contrast);
            return self.focus_ring(cr, bounds, radius);
        }
        let inner = Rect(left + 6., top + 6., side - 12., side - 12.);
        if let Some(entry) = self.library_entry(self.library.selected) {
            let shade = cairo::LinearGradient::new(0., top + side * 0.49, 0., top + side);
            shade.add_color_stop_rgba(0., 0., 0., 0., 0.);
            shade.add_color_stop_rgba(0.53, 0., 0., 0., 0.75);
            shade.add_color_stop_rgba(1., 0., 0., 0., 0.96);
            cr.rectangle(inner.0, top + side * 0.49, inner.2, side * 0.51 - 6.);
            cr.set_source(&shade)?;
            cr.fill()?;
            let badge = Rect(left + 30., top + side - 132., 112., 42.);
            rounded(cr, badge.0, badge.1, badge.2, badge.3, 3.);
            cr.set_line_width(2.);
            cr.set_source_rgba(1., 1., 1., 0.85);
            cr.stroke()?;
            label(cr, "Steam", (left + 86., top + side - 102.), 26., 450, (1., 1., 1.), Align::Center);
            super::native::short_label(cr, &entry.label, (left + 30., top + side - 40.),
                side - 60., 34., 350);
        }
        self.focus_ring(cr, Rect(left + 2., top + 2., side - 4., side - 4.), 6.)
    }

    pub(super) fn library_tile_selected(&self) -> bool {
        matches!(self.page, Page::Games | Page::Apps)
            && self.overlay != Overlay::Search
            && self.selected() == self.carousel_count()
    }

    pub(super) fn uses_library_backdrop(&self) -> bool {
        self.page == Page::Apps || self.library_tile_selected()
            || (self.welcome_selected() && self.welcome_uses_wave())
    }

    pub(super) fn library_background(&mut self) -> Option<cairo::ImageSurface> {
        self.art(&self.asset(LIBRARY_WAVE))
    }

    pub(super) fn paint_library_background(
        cr: &Context,
        layout: Layout,
        wave: Option<&cairo::ImageSurface>,
    ) -> Result<(), cairo::Error> {
        let Some(wave) = wave else {
            cr.set_source_rgb(3. / 255., 4. / 255., 8. / 255.);
            return cr.paint();
        };
        // Keep the crest above the fourth column, even on ultrawide outputs.
        cr.save()?;
        cr.scale(DESIGN_WIDTH / f64::from(wave.width()), layout.height / f64::from(wave.height()));
        cr.set_source_surface(wave, 0., 0.)?;
        cr.source().set_extend(cairo::Extend::Pad);
        cr.paint()?;
        cr.restore()
    }

    pub(super) fn paint_library_page(
        &mut self,
        cr: &Context,
        layout: Layout,
        time: &str,
    ) -> Result<(), cairo::Error> {
        Self::paint_library_background(cr, layout, self.library_background().as_ref())?;
        self.paint_header(cr, layout, time)?;
        let grid = Grid::new(layout, self.page);
        self.paint_library_heading(cr, grid)?;
        cr.save()?;
        cr.rectangle(0.0, grid.top, DESIGN_WIDTH, layout.height - grid.top);
        cr.clip();
        let offset = self.library.offset;
        for index in grid.visible(self.library_count(), offset) {
            let entry = self.library_entry(index).unwrap().clone();
            let art = entry.image.as_deref().and_then(|path| self.art(path));
            let cell = grid.cell(index, offset);
            self.paint_library_cell(cr, grid, cell, &entry, art.as_ref())?;
            if self.library_focused(index) {
                self.paint_library_focus(cr, grid, cell)?;
            }
        }
        cr.restore()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn library(page: Page, size: usize) -> Home {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.page = page;
        home.view_height = 1620.;
        home.reduced_motion = false;
        home.favorites = Default::default();
        home.hubs.collections.clear();
        let entries: Vec<_> = (0..size)
            .map(|n| Entry {
                id: n.to_string(),
                label: format!("Title {n:03}"),
                image: None,
                hero: None,
                logo: None,
                description: None,
            })
            .collect();
        home.library.open = true;
        home.install_catalog(entries.clone(), entries);
        home
    }

    #[test]
    fn library_shortcuts_open_the_full_catalog_and_search_the_current_tab() {
        for page in [Page::Games, Page::Apps] {
            for size in [0, 20] {
                let mut home = library(page, size);
                home.library.open = false;
                home.swap_confirm = false;
                let (requests, _jobs) = std::sync::mpsc::channel();
                home.game_catalog_requests = Some(requests);
                home.set_selected(home.carousel_count());
                home.press_gamepad(Keysym::Down);
                assert_eq!(home.action_focus, 1);
                home.press_gamepad(Keysym::Return);
                assert!(home.library.open);
                home.press_gamepad(Keysym::Escape);
                assert!(!home.library.open);
                home.press_gamepad(Keysym::Down);
                home.press_gamepad(Keysym::Right);
                assert_eq!(home.action_focus, 2);
                home.press_gamepad(Keysym::Escape);
                assert_eq!(home.action_focus, 0);
                home.saved_search = Some("old query".into());
                for key in [Keysym::Down, Keysym::Right, Keysym::Return] {
                    home.press_gamepad(key);
                }
                assert_eq!(home.overlay, Overlay::Search);
                assert_eq!(home.results_page(), page);
                assert!(home.search_field && home.search.is_empty());
                assert_eq!(home.search_indices().len(), size);
                home.press_gamepad(Keysym::Escape);
                assert!(home.library_tile_selected());

                let layout = Layout { height: home.view_height };
                let (open, search) = layout.buttons();
                let click = |home: &mut Home, Rect(x, y, w, h): Rect| {
                    home.click((x + w / 2.) / DESIGN_WIDTH, (y + h / 2.) / layout.height);
                };
                click(&mut home, search);
                assert_eq!(home.overlay, Overlay::Search);
                assert_eq!(home.results_page(), page);
                home.press(Keysym::Escape);
                click(&mut home, open);
                assert!(home.library.open);
            }
        }
    }

    #[test]
    fn library_wave_keeps_the_left_clear_and_the_crest_in_view() {
        let mut home = library(Page::Games, 1);
        home.root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let wave = home.library_background().unwrap();
        for height in [270, 360, 400] {
            let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 640, height).unwrap();
            let cr = Context::new(&surface).unwrap();
            let scale = 640. / DESIGN_WIDTH;
            cr.scale(scale, scale);
            let layout = Layout { height: f64::from(height) / scale };
            Home::paint_library_background(&cr, layout, Some(&wave)).unwrap();
            drop(cr);
            let pixels = surface.data().unwrap();
            let peak = |left: usize, right: usize| {
                pixels.chunks_exact(640 * 4).take(height as usize / 5)
                    .flat_map(|row| row[left * 4..right * 4].chunks_exact(4))
                    .map(|p| (u32::from_ne_bytes(p.try_into().unwrap()) >> 8) & 255)
                    .max().unwrap()
            };
            assert!(peak(0, 300) <= 6);
            assert!((26..80).contains(&peak(414, 490)));
        }
    }

    #[test]
    fn app_library_keeps_the_hub_gradient_under_the_focus_ring() {
        let home = library(Page::Apps, 1);
        let grid = Grid::new(Layout { height: 1620. }, Page::Apps);
        let rect = Rect(0., 0., grid.size, grid.size);
        let render = |paint: &dyn Fn(&Context) -> Result<(), cairo::Error>| {
            let mut surface =
                cairo::ImageSurface::create(cairo::Format::ARgb32, grid.size as i32, grid.size as i32)
                    .unwrap();
            paint(&Context::new(&surface).unwrap()).unwrap();
            let bytes = surface.data().unwrap().to_vec();
            bytes
        };
        let expected = render(&|cr| paint_hub_panel(cr, rect, 66. * grid.font_scale));
        for focused in [false, true] {
            let actual = render(&|cr| {
                home.paint_library_cell(cr, grid, rect, home.library_entry(0).unwrap(), None)?;
                if focused {
                    home.paint_library_focus(cr, grid, rect)?;
                }
                Ok(())
            });
            // Sample both ends and the center of the gradient, away from the label.
            for (x, y) in [(54, 54), (228, 228), (400, 400)] {
                let i = (y * grid.size as usize + x) * 4;
                assert_eq!(actual[i..i + 4], expected[i..i + 4]);
            }
        }
    }

    #[test]
    fn tab_sort_and_collection_changes_keep_correct_launch_targets() {
        let mut home = library(Page::Games, 40);
        home.hubs.recent = [("16".into(), 50), ("38".into(), 850)].into();
        home.hubs.collections.insert("Co-op".into(), ["34".into()].into());
        home.hubs.collections.insert("Racing".into(), ["1".into()].into());
        home.select_library(18);
        for first in ["39", "16", "38", "0"] {
            home.press_inner(Keysym::F8);
            assert_eq!(home.library_entry(0).unwrap().id, first);
            assert!(matches!(home.activate_library(), HomeAction::LaunchGame { id, .. } if id == "18"));
        }
        home.press_inner(Keysym::Tab);
        assert_eq!(home.library_count(), 0);
        assert!(matches!(home.press_inner(Keysym::Return), HomeAction::None));
        home.press_inner(Keysym::Tab);
        assert_eq!(home.library_count(), 1);
        assert_eq!(home.library_entry(0).unwrap().id, "34");
        for key in [Keysym::Up, Keysym::Right, Keysym::Return, Keysym::Down] {
            home.press_inner(key);
        }
        assert_eq!(home.overlay, Overlay::Hubs);
        home.press_inner(Keysym::Escape);
        assert_eq!(home.library_entry(0).unwrap().id, "34");
        for key in [Keysym::Return, Keysym::Down, Keysym::Return] {
            home.press_inner(key);
        }
        assert_eq!(home.overlay, Overlay::None);
        assert!(matches!(home.press_inner(Keysym::Return), HomeAction::LaunchGame { id, .. } if id == "1"));
        home.press_inner(Keysym::Tab);
        assert_eq!(home.library.selected, 18);
        assert_eq!(home.library_count(), 40);
        home.press_inner(Keysym::F2);
        assert_eq!(home.page, Page::Settings);
        home.press_inner(Keysym::Escape);
        assert!(home.library.open);
        assert_eq!(home.library.selected, 18);
        assert_eq!(home.page, Page::Games);
        let mut games = home.games.clone();
        games.remove(3);
        home.update_game_library(games);
        assert_eq!(home.library.selected, 17);
        assert_eq!(home.library_entry(17).unwrap().id, "18");
    }

    #[test]
    fn app_grid_reverses_from_visible_position_and_stays_inside_rows() {
        let mut home = library(Page::Apps, 32);
        home.press_inner(Keysym::Left);
        assert_eq!(home.library.focus, Focus::Sort);
        home.press_inner(Keysym::Right);
        assert_eq!(home.library.focus, Focus::Grid);
        assert_eq!(home.library.selected, 0);
        home.select_library(4);
        home.press_inner(Keysym::Right);
        assert_eq!(home.library.selected, 4);
        home.select_library(27);
        let start = home.library.scroll.unwrap().0;
        let mid = home.library.offset_at(start + Duration::from_millis(60));
        assert!(mid > 0. && mid < home.library.offset);
        assert_eq!(
            home.library.offset_at(start + Duration::from_millis(200)),
            home.library.offset
        );
        home.library.scroll.as_mut().unwrap().0 -= Duration::from_millis(60);
        home.select_library(0);
        let (reverse, from) = home.library.scroll.unwrap();
        assert!(from >= mid);
        assert!(home.library.offset_at(reverse + Duration::from_millis(40)) < from);
        home.reduced_motion = true;
        home.select_library(31);
        assert!(home.library.scroll.is_none());
        home.press_inner(Keysym::Down);
        assert_eq!(home.library.selected, 31);
        home.press_inner(Keysym::Tab);
        assert_eq!(home.library_count(), 0);
        home.press_inner(Keysym::Tab);
        assert!(matches!(home.press_inner(Keysym::Return), HomeAction::LaunchApp(id) if id == "31"));
        let grid = Grid::new(
            Layout {
                height: home.view_height,
            },
            home.page,
        );
        let Rect(x, y, _, _) = grid.cell(30, home.library.offset);
        assert!(
            matches!(home.click_library(Layout { height: home.view_height },x+10.,y+10.),
            HomeAction::LaunchApp(id) if id == "30")
        );
    }

    #[test]
    fn search_keeps_query_and_independent_positions_until_cleared() {
        let mut home = library(Page::Apps, 20);
        home.select_library(12);
        home.open_search();
        home.search = "00 TITLE".into();
        assert_eq!(home.search_indices().len(), 10);
        home.search_selection = 7;
        home.press_inner(Keysym::ISO_Left_Tab);
        home.search_selection = 2;
        home.press_inner(Keysym::Tab);
        assert_eq!(home.search_selection, 7);
        home.press_inner(Keysym::Escape);
        assert!(home.library.open);
        assert_eq!(home.library.selected, 12);
        home.search = "Unrelated collection name".into();
        home.open_search();
        assert_eq!(home.search, "00 TITLE");
        assert!(matches!(home.activate(), HomeAction::LaunchApp(id) if id == "7"));
        home.press_inner(Keysym::ISO_Left_Tab);
        assert_eq!(home.search_selection, 2);
        home.press_inner(Keysym::F8);
        assert_eq!(home.search_selection, 0);
        assert!(home.search.is_empty());
        home.press_inner(Keysym::Tab);
        assert_eq!(home.search_selection, 0);
    }

    #[test]
    fn carousel_shortcuts_have_titles_with_empty_and_full_catalogs() {
        for size in [0, 30] {
            for (page, title) in [(Page::Games, "Game Library"), (Page::Apps, "App Library")] {
                let mut home = library(page, size);
                home.library.open = false;
                if page == Page::Games {
                    assert_eq!(home.carousel_title(0), Some("Welcome Hub"));
                }
                let end = home.carousel_count();
                assert_eq!(home.carousel_title(end), Some(title));
                assert_eq!(home.carousel_title(end + 1), None);
                if size > 0 {
                    assert_eq!(home.carousel_title(usize::from(page == Page::Games)), Some("Title 000"));
                }
            }
        }
    }

    #[test]
    fn full_home_preserves_welcome_recent_and_library() {
        let mut home = library(Page::Games, 30);
        home.library.open = false;
        home.favorites.recent_game = Some("29".into());
        home.favorites.prioritize(home.page, &mut home.games);
        assert_eq!(home.carousel_count(), 7);
        assert!(home.carousel_entry(0).unwrap().id.is_empty());
        assert_eq!(home.carousel_entry(1).unwrap().id, "29");
        assert_eq!(home.entries().iter().filter(|entry| entry.id == "29").count(), 1);
        assert!(home.carousel_entry(7).is_none());
    }

    #[test]
    fn eight_home_tiles_include_library_without_truncating_the_catalog() {
        for page in [Page::Games, Page::Apps] {
            let mut home = library(page, 30);
            // Route refreshes to the test instead of reloading the host Steam library.
            let (requests, _jobs) = std::sync::mpsc::channel();
            home.game_catalog_requests = Some(requests);
            home.library.open = false;
            assert_eq!(home.entries().len(), if page == Page::Games { 6 } else { 7 });
            for _ in 0..12 {
                home.step(1);
            }
            assert_eq!(home.selected(), 7);
            assert!(home.carousel_entry(7).is_none());
            assert!(matches!(home.activate(), HomeAction::None));
            assert!(home.library.open);
            assert_eq!(home.library_count(), 30);
            home.press_inner(Keysym::Escape);
            home.open_search();
            assert_eq!(home.search_indices().len(), 30);
        }
    }
}
