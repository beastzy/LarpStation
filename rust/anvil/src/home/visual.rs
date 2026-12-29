use std::{
    f64::consts::{PI, TAU},
    path::PathBuf,
    time::{Duration, Instant},
};

use cairo::{Context, Extend, FontSlant, FontWeight, LinearGradient, RadialGradient};
use rand::{rngs::StdRng, Rng, SeedableRng};

use super::{
    image,
    native::{carousel_title, label, Align},
    rounded, Entry, HeaderItem, Home, Page, HOME_SLOTS, SCALES, SETTINGS,
};

pub(super) const DESIGN_WIDTH: f64 = 2880.0;
pub(super) const DESIGN_HEIGHT: f64 = 1800.0;
pub(super) const WARM_GRADIENT: &str = "ui/settings_startup_gradient.png";
pub(super) const WELCOME_DURATION: f64 = 6.0;
pub(super) const ENTRANCE_DURATION: f64 = 2.66;
const TRAVEL_END: f64 = 1.70;
const EXPAND_START: f64 = 1.16;
const WHITE: (f64, f64, f64) = (1.0, 1.0, 1.0);
const GREY: (f64, f64, f64) = (0.60, 0.60, 0.60);
const TAB_GREY: (f64, f64, f64) = (0.55, 0.58, 0.61);
// All Home geometry is in 2880-wide design units (1.5 per 1080p pixel).
const TILE_SCALE: f64 = 1.15;
pub(super) const TILE: f64 = 159. * TILE_SCALE;
pub(super) const SELECTED: f64 = 252. * TILE_SCALE;
const GAP: f64 = 12.;
const FOCUS_GAP: f64 = 24.;
const FIRST: f64 = 258.;
const TOP: f64 = 210.;
const SLOTS: usize = HOME_SLOTS;
pub(super) const CAROUSEL_TITLE_WIDTH: f64 = 1240.0;
pub(super) const CAROUSEL_TITLE_HEIGHT: f64 = 66.0;
const CAROUSEL_TITLE_BASELINE: f64 = 51.0;

pub(super) fn carousel_title_position(Rect(x, y, size, _): Rect, growth: f64) -> (f64, f64, f64) {
    let top = y + TILE + (SELECTED - TILE) / 2. + 14.5 - CAROUSEL_TITLE_BASELINE;
    (x + size + FOCUS_GAP, top, ((growth - 0.78) / 0.22).clamp(0.0, 1.0))
}

pub(super) fn paint_carousel_title(
    cr: &Context, title: &str, (x, y): (f64, f64), alpha: f64,
) {
    carousel_title(cr, title, (x, y + CAROUSEL_TITLE_BASELINE), CAROUSEL_TITLE_WIDTH, alpha);
}
const ORBIT_NS: u64 = 9_000_000_000;
pub(super) const FOCUS_STROKE: f64 = 3.2;

#[derive(Clone, Copy, Debug)]
pub(super) struct CarouselPose {
    offset: f64,
    grow: [f64; SLOTS],
    // Kept in the pose so input can interrupt the entrance without a snap.
    travel: [f64; SLOTS],
    depth: [f64; SLOTS],
}

impl CarouselPose {
    fn resting(selected: usize) -> Self {
        let offset = selected as f64 * (TILE + GAP)
            + if selected > 0 { FOCUS_GAP - GAP } else { 0. };
        let mut grow = [0.; SLOTS];
        grow[selected] = 1.;
        Self { offset, grow, travel: [0.; SLOTS], depth: [1.; SLOTS] }
    }

    pub(super) fn entering(mut self, elapsed: f64) -> Self {
        let t = ((elapsed - EXPAND_START) / (ENTRANCE_DURATION - EXPAND_START)).clamp(0., 1.);
        let growth = t * t * (3. - 2. * t);
        for i in 0..SLOTS {
            self.grow[i] *= growth;
            // Stagger the row from the right, then settle all tiles together.
            let lag = i as f64 * 0.075;
            let time = ((elapsed - lag) / (TRAVEL_END - lag)).clamp(0., 1.);
            // Limit the initial velocity without extending the entrance. The
            // same curve drives scale and position all the way to rest.
            let remaining = ((1. - time).powi(4) * (1. + 3. * time)).min(1.);
            self.travel[i] = (DESIGN_WIDTH - FIRST) * remaining;
            self.depth[i] = 1. - 0.84 * remaining;
        }
        self
    }
}

const RAPID_SELECTION_INTERVAL: Duration = Duration::from_millis(155);
const BACKDROP_FADE: Duration = Duration::from_millis(450);
const BACKDROP_SETTLE_DELAY: Duration = Duration::from_millis(250);

#[derive(Debug)]
pub(super) struct CarouselMotion {
    from: CarouselPose,
    to: CarouselPose,
    start: Instant,
    duration: Duration,
    rapid: bool,
    offset_tangent: f64,
    reduced_motion: bool,
}

impl CarouselMotion {
    pub(super) fn new(
        from: CarouselPose,
        selected: usize,
        start: Instant,
        previous: Option<&Self>,
        reduced_motion: bool,
    ) -> Self {
        let to = CarouselPose::resting(selected);
        let duration = Duration::from_millis(340);
        let rapid = previous.is_some_and(|previous| {
            start.saturating_duration_since(previous.start) < RAPID_SELECTION_INTERVAL
        });
        let distance = to.offset - from.offset;
        let offset_tangent = previous.filter(|_| !reduced_motion && rapid && distance.abs() > 1.0).map_or(0.0, |motion| {
            let sample = Duration::from_millis(1);
            let velocity = (motion.pose(start + sample).offset - motion.pose(start - sample).offset)
                / (2.0 * sample.as_secs_f64());
            // Preserve direction across retargets, with only a small amount
            // of follow-through when input reverses.
            let tangent = velocity * duration.as_secs_f64();
            (tangent / distance).clamp(-0.45, 3.0) * distance
        });
        Self { from, to, start, duration, rapid, offset_tangent, reduced_motion }
    }

    pub(super) fn active(&self, now: Instant) -> bool {
        self.travelling(now) || self.backdrop_progress(now) < 1.0
    }

    pub(super) fn travelling(&self, now: Instant) -> bool {
        !self.reduced_motion && now.saturating_duration_since(self.start) < self.duration
    }

    pub(super) fn backdrop_progress(&self, now: Instant) -> f64 {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed < BACKDROP_SETTLE_DELAY {
            return 0.0;
        }
        if self.reduced_motion {
            return 1.0;
        }
        let fraction = ((elapsed - BACKDROP_SETTLE_DELAY).as_secs_f64() / BACKDROP_FADE.as_secs_f64()).min(1.0);
        fraction * fraction * (3.0 - 2.0 * fraction)
    }

    fn pose(&self, now: Instant) -> CarouselPose {
        if self.reduced_motion {
            return self.to;
        }
        let fraction = now.saturating_duration_since(self.start).as_secs_f64()
            / self.duration.as_secs_f64();
        if fraction >= 1.0 {
            return self.to;
        }
        let t = carousel_easing(fraction);
        let lerp = |from, to| from + (to - from) * t;
        let offset = if self.rapid {
            // Cubic Hermite interpolation with the prior entry speed and a
            // stationary destination.
            let remaining = 1.0 - fraction;
            let settle = fraction * fraction * (3.0 - 2.0 * fraction);
            self.from.offset + (self.to.offset - self.from.offset) * settle
                + self.offset_tangent * fraction * remaining * remaining
        } else {
            lerp(self.from.offset, self.to.offset)
        };
        CarouselPose {
            offset,
            grow: std::array::from_fn(|index| lerp(self.from.grow[index], self.to.grow[index])),
            travel: self.from.travel.map(|x| x * (1. - t)),
            depth: self.from.depth.map(|z| lerp(z, 1.)),
        }
    }
}

// CSS cubic-bezier(0.16, 1, 0.3, 1), matching the original carousel clock.
pub(super) fn carousel_easing(progress: f64) -> f64 {
    if progress <= 0.0 || progress >= 1.0 {
        return progress.clamp(0.0, 1.0);
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..16 {
        let t = (low + high) / 2.0;
        let remaining = 1.0 - t;
        let x = 3.0 * remaining * remaining * t * 0.16 + 3.0 * remaining * t * t * 0.3 + t * t * t;
        if x < progress {
            low = t;
        } else {
            high = t;
        }
    }
    let remaining: f64 = 1.0 - (low + high) / 2.0;
    1.0 - remaining.powi(3)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Rect(pub f64, pub f64, pub f64, pub f64);

impl Rect {
    pub(super) fn contains(self, x: f64, y: f64) -> bool {
        let Self(left, top, width, height) = self;
        (left..left + width).contains(&x) && (top..top + height).contains(&y)
    }

    pub(super) fn fill(self, cr: &Context, radius: f64, (r, g, b, a): (f64, f64, f64, f64)) -> Result<(), cairo::Error> {
        let Self(x, y, width, height) = self;
        rounded(cr, x, y, width, height, radius);
        cr.set_source_rgba(r, g, b, a);
        cr.fill()
    }
}

// Apply alpha to the gradient stops so foreground art and text stay crisp.
pub(super) const HUB_PANEL_ALPHA: f64 = 0.88;

pub(super) fn hub_panel_gradient(cr: &Context, Rect(x, y, w, h): Rect) -> Result<(), cairo::Error> {
    let gradient = LinearGradient::new(x, y, x + w, y + h);
    gradient.add_color_stop_rgba(0., 0.215, 0.221, 0.225, HUB_PANEL_ALPHA);
    gradient.add_color_stop_rgba(1., 0.079, 0.099, 0.117, HUB_PANEL_ALPHA);
    cr.set_source(gradient)
}

pub(super) fn paint_hub_panel(cr: &Context, rect @ Rect(x, y, w, h): Rect, radius: f64) -> Result<(), cairo::Error> {
    rounded(cr, x, y, w, h, radius);
    hub_panel_gradient(cr, rect)?;
    cr.fill()
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub height: f64,
}

impl Layout {
    pub(super) fn y(self, y: f64) -> f64 {
        self.height * y / DESIGN_HEIGHT
    }

    // Search and detail pages share a 16:9 canvas. Extend only the wallpaper
    // on taller or wider outputs so covers, logos and hit targets stay aligned.
    pub(super) fn content_fit(self) -> (f64, f64, f64) {
        let s = (DESIGN_WIDTH / super::WIDTH).min(self.height / super::HEIGHT);
        ((DESIGN_WIDTH - super::WIDTH * s) / 2., (self.height - super::HEIGHT * s) / 2., s)
    }

    pub(super) fn content_transform(self, cr: &Context) {
        let (x, y, scale) = self.content_fit();
        cr.translate(x, y);
        cr.scale(scale, scale);
    }

    pub(super) fn content_point(self, x: f64, y: f64) -> (f64, f64) {
        let (left, top, scale) = self.content_fit();
        ((x * DESIGN_WIDTH - left) / scale, (y * self.height - top) / scale)
    }

    pub(super) fn font(self, size: f64) -> f64 {
        size * (self.height / DESIGN_HEIGHT).min(1.0)
    }

    pub(super) fn header_hit(self, item: HeaderItem, active: Page, menu_size: f64) -> Rect {
        // The active tab is wider. Keep a gap between targets even at the largest font size.
        let scale = self.font(menu_size / 1.3).max(1.);
        let games_width = if active == Page::Games { 275. } else { 236. } * scale;
        match item {
            HeaderItem::Games => Rect(106., self.y(49.), games_width, self.y(119.)),
            HeaderItem::Apps => Rect(106. + games_width + 8., self.y(56.), 238. * scale, self.y(119.)),
            HeaderItem::Search => Rect(1997.0, self.y(44.0), 124.0, self.y(124.0)),
            HeaderItem::Settings => Rect(2157.0, self.y(44.0), 116.0, self.y(124.0)),
            HeaderItem::Profile => Rect(2309.0, self.y(44.0), 124.0, self.y(124.0)),
        }
    }

    pub(super) fn tiles(
        self,
        pose: CarouselPose,
        len: usize,
        entrance: Option<f64>,
    ) -> impl Iterator<Item = (usize, Rect, f64)> {
        let pose = entrance.map_or(pose, |time| pose.entering(time));
        (0..=len).scan(FIRST - pose.offset, move |x, index| {
            let grow = pose.grow[index];
            let width = TILE + (SELECTED - TILE) * grow;
            let extra = if index > 0 { (FOCUS_GAP - GAP) * grow } else { 0. };
            let left = *x + extra + pose.travel[index];
            *x += extra + width + GAP + (FOCUS_GAP - GAP) * grow;
            let side = width * pose.depth[index];
            Some((index, Rect(left, self.y(TOP), side, side), grow))
        })
            .filter(|(_, rect, _)| rect.2 > 0. && rect.0 < DESIGN_WIDTH && rect.0 + rect.2 > 0.0)
    }

    pub(super) fn buttons(self) -> (Rect, Rect) {
        let height = self.y(121.5).min(121.5);
        let y = self.home_controls_bottom() - height;
        (Rect(FIRST, y, 501., height), Rect(FIRST + 525., y, height, height))
    }

    pub(super) fn home_controls_bottom(self) -> f64 {
        self.y(1514.)
    }

    pub(super) fn settings_back(self) -> Rect {
        Rect(45., self.y(105.), 100., self.y(108.))
    }

    pub(super) fn settings_row(self, index: usize) -> Rect {
        Rect(444., self.y(308. + 144. * index as f64), 1992., self.y(144.))
    }

    pub(super) fn scale_choice(self, index: usize) -> Rect {
        let Rect(x, y, width, _) = self.settings_row(1);
        let height = self.y(94.);
        Rect(x + width - 393., y + height * index as f64, 393., height)
    }
}

impl Home {
    pub(super) fn carousel_pose(&self, now: Instant) -> CarouselPose {
        match &self.carousel_motion {
            Some(motion) => motion.pose(now),
            None => CarouselPose::resting(self.selected()),
        }
    }

    pub(super) fn carousel_focused(&self) -> bool {
        self.action_focus == 0 && self.header_focus.is_none()
            && !(self.welcome_selected() && self.hubs.welcome_focus.is_some())
    }

    pub(super) fn carousel_orbit(&self, now: Instant) -> Option<u64> {
        if !self.visible
            || self.overlay != super::Overlay::None
            || self.page == Page::Settings
            || self.library.open
            || self.notice.is_some()
            || self.reduced_motion
            || self.high_contrast
            || !self.carousel_focused()
        {
            return None;
        }
        Some(self.orbit_phase(now))
    }

    pub(super) fn orbit_phase(&self, now: Instant) -> u64 {
        let elapsed = now.saturating_duration_since(self.orbit_started).as_nanos();
        (elapsed % u128::from(ORBIT_NS)) as u64
    }

    pub(super) fn paint_main(
        &mut self,
        cr: &Context,
        layout: Layout,
        time: &str,
        now: Instant,
        entrance: Option<f64>,
    ) -> Result<(), cairo::Error> {
        self.paint_background(cr, layout)?;
        cr.save()?;
        cr.translate(0., self.activity_offset(layout, now));
        self.paint_home_content(cr, layout, time, now, entrance)?;
        cr.restore()
    }

    fn paint_home_content(
        &mut self, cr: &Context, layout: Layout, time: &str, now: Instant, entrance: Option<f64>,
    ) -> Result<(), cairo::Error> {
        let hub = self.welcome_phase(now);
        if hub.hidden >= 1.0 {
            return self.paint_showcase(cr, layout, time);
        }
        if hub.entered > 0.0 {
            self.paint_welcome_shade(cr, layout)?;
            self.paint_welcome_header(cr, layout, time)?;
            self.paint_welcome_footer(cr, layout)?;
        } else if !self.devices_open() {
            self.paint_header(cr, layout, time)?;
        }
        if self.devices_open() { return self.paint_devices(cr, layout); }
        if self.page == Page::Settings {
            return self.paint_display_settings(cr, layout);
        }

        if hub.entered == 0.0 { self.paint_carousel(cr, layout, now, entrance)?; }
        if self.overlay == super::Overlay::Control && (self.panel_hides_details() || self.showing_live_cards()) {
            return Ok(());
        }
        if self.welcome_selected() {
            cr.save()?;
            cr.translate(-self.welcome_offset(now), hub.offset(layout));
            self.paint_welcome_cards(cr, layout)?;
            if let Some(rect) = self.welcome_library_rect(layout) {
                self.paint_welcome_library(cr, layout, rect)?;
            }
            if hub.entered > 0.0 {
                if let Some(rect) = self.recent_detail_rect(layout) {
                    self.paint_recent_detail(cr, layout, rect)?;
                }
            }
            if let Some((_, rect)) = self.welcome_focus_rect(layout) {
                self.paint_welcome_focus(cr, rect)?;
            }
            return cr.restore();
        }
        self.paint_info(cr, layout)?;
        if self.activity_row(now) {
            self.paint_activity_heading(cr, layout)?;
            if self.activity_offset(layout, now) < 0. {
                self.paint_activity_cards(cr, layout)?;
                if let Some(rect) = self.activity_focus(layout) { self.focus_ring(cr, rect, 24.)?; }
            }
        }
        if self.library_tile_selected() {
            self.paint_library_preview(cr, layout)?;
        } else if let Some(progress) = self.carousel_achievement_progress() {
            self.paint_carousel_achievements(cr, layout, progress)?;
        }
        Ok(())
    }

    pub(super) fn paint_carousel(
        &mut self,
        cr: &Context,
        layout: Layout,
        now: Instant,
        entrance: Option<f64>,
    ) -> Result<(), cairo::Error> {
        let count = self.carousel_count();
        let pose = self.carousel_pose(now);
        let can_draw_ring = self.carousel_focused();
        let phase = self.carousel_orbit(now);
        for (index, rect, grow) in layout.tiles(pose, count, entrance) {
            let entry = self.carousel_entry(index).cloned();
            self.paint_carousel_tile(cr, rect, entry.as_ref(), if can_draw_ring { grow } else { 0.0 }, phase)?;
            if index == self.selected() {
                if let Some(title) = self.carousel_title(index) {
                    let (x, y, alpha) = carousel_title_position(rect, grow);
                    if alpha > 0.0 {
                        paint_carousel_title(cr, title, (x, y), alpha);
                    }
                }
            }
        }

        Ok(())
    }

    pub(super) fn info_bounds(&mut self, layout: Layout) -> Option<(f64, f64, f64, bool)> {
        if self.library_tile_selected() {
            return Some((FIRST - 6., layout.y(900.), FIRST + 1160., false));
        }
        let entry = self.carousel_entry(self.selected()).filter(|entry| !entry.id.is_empty())?;
        let logo = entry.logo.clone();
        let ready = logo.as_deref().and_then(|path| self.art(path)).is_some();
        Some((FIRST - 6., layout.y(758.), FIRST + 1160., ready))
    }

    pub(super) fn header_revision(&self) -> u64 {
        self.menu_size.to_bits()
            ^ (self.menu_weight as u64) << 32
            ^ (self.page as u64) << 11
            ^ (self.header_focus.map_or(0, |item| item as u64 + 1)) << 5
            ^ (u64::from(self.library.open) << 3)
            ^ (u64::from(self.high_contrast) << 4)
            ^ self.header_art_revision.rotate_left(23)
            ^ if self.page == Page::Settings && self.settings_options {
                (self.category as u64 + 1) << 45
            } else { 0 }
    }

    pub(super) fn paint_info(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let selected = self.selected();
        let Some(item) = self.carousel_entry(selected).cloned() else {
            if self.library_tile_selected() {
                self.paint_library_summary(cr, layout)?;
                self.paint_home_actions(cr, layout, "Open Library")?;
            }
            return Ok(());
        };
        if item.id.is_empty() { return Ok(()); }
        let game = self.page == Page::Games;
        let running = game && self.running_games.contains(&item.id);
        let bottom = layout.y(1118.);
        if let Some(logo) = item.logo.as_deref().and_then(|path| self.art(path)) {
            let (iw, ih) = (f64::from(logo.width()), f64::from(logo.height()));
            let scale = (882. / iw).min(layout.y(350.) / ih);
            let (width, height) = (iw * scale, ih * scale);
            image(cr, &logo, (FIRST, bottom - height, width, height), false)?;
        } else {
            super::native::short_label(cr, &item.label, (FIRST, bottom), 1140., layout.font(98.), 750);
        }
        let summary = if running {
            "Running  ·  Steam"
        } else if game {
            item.description.as_deref().unwrap_or("Ready To Play  ·  Steam")
        } else {
            "Ready To Open  ·  App"
        };
        let (r, g, b) = if self.high_contrast { WHITE } else { (0.90, 0.92, 0.97) };
        cr.set_source_rgb(r, g, b);
        super::native::game_summary(cr, summary, (FIRST, layout.y(1163.)), 1140., layout.font(50.));
        self.paint_home_actions(cr, layout, if running { "Continue" } else if game { "Play" } else { "Open" })
    }

    fn paint_home_actions(&self, cr: &Context, layout: Layout, title: &str) -> Result<(), cairo::Error> {
        let (action, more) = layout.buttons();
        let action_focused = self.action_focus == 1;
        let more_focused = self.action_focus == 2;
        if self.overlay == super::Overlay::None {
            if action_focused {
                super::focus_sheen::mark(cr, action, action.3 / 2.);
            } else if more_focused {
                super::focus_sheen::mark(cr, more, more.3 / 2.);
            }
        }
        let muted = (0.24, 0.24, 0.26, 0.4);
        action.fill(
            cr,
            action.3 / 2.0,
            if action_focused {
                (1.0, 1.0, 1.0, 1.0)
            } else {
                muted
            },
        )?;
        more.fill(
            cr,
            more.3 / 2.0,
            if more_focused { (1.0, 1.0, 1.0, 1.0) } else { muted },
        )?;
        let baseline = action.1 + action.3 * 0.64;
        label(
            cr,
            title,
            (action.0 + action.2 / 2.0, baseline),
            layout.font(48.0),
            700,
            if action_focused { (0.0, 0.0, 0.0) } else { WHITE },
            Align::Center,
        );
        let ink = if more_focused { 0. } else { 1. };
        cr.set_source_rgb(ink, ink, ink);
        if self.library_tile_selected() {
            cr.save()?;
            cr.translate(more.0 + more.2 * 0.5, more.1 + more.3 * 0.5);
            cr.scale(more.2, more.3);
            cr.set_line_width(0.038);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.new_path();
            cr.arc(-0.035, -0.035, 0.124, 0., TAU);
            cr.move_to(0.055, 0.055);
            cr.line_to(0.162, 0.162);
            cr.stroke()?;
            return cr.restore();
        }
        for i in -1..=1 {
            cr.arc(more.0 + more.2 * (0.5 + f64::from(i) * 0.185), more.1 + more.3 / 2.,
                more.2 * 0.046, 0., TAU);
            cr.fill()?;
        }
        Ok(())
    }

    pub(super) fn paint_background(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        if self.page == Page::Settings {
            return self.paint_warm_gradient(cr, layout);
        }
        if self.uses_library_backdrop() {
            return Self::paint_library_background(cr, layout, self.library_background().as_ref());
        }
        if self.welcome_selected() {
            let wallpaper = self.welcome_wallpaper();
            return self.paint_welcome_backdrop(cr, layout, wallpaper.as_ref());
        }
        let (art, shade) = self.background_art();
        self.paint_background_art(cr, layout, art.as_ref(), shade)
    }

    pub(super) fn background_art(&mut self) -> (Option<cairo::ImageSurface>, bool) {
        let hero = (self.page == Page::Games)
            .then(|| self.carousel_entry(self.game))
            .flatten()
            .and_then(|game| game.hero.clone());
        if let Some(art) = hero.as_deref().and_then(|path| self.art(path)) {
            (Some(art), true)
        } else {
            (self.art(&self.asset("icons/ps-background.png")), false)
        }
    }

    pub(super) fn paint_background_art(
        &self,
        cr: &Context,
        layout: Layout,
        art: Option<&cairo::ImageSurface>,
        shade: bool,
    ) -> Result<(), cairo::Error> {
        cr.set_source_rgb(0.051, 0.067, 0.090);
        cr.paint()?;
        if let Some(art) = art {
            image(cr, art, (0.0, 0.0, DESIGN_WIDTH, layout.height), true)?;
        }
        let gradient = LinearGradient::new(0.0, 0.0, DESIGN_WIDTH, 0.0);
        if shade {
            gradient.add_color_stop_rgba(0.0, 0.02, 0.03, 0.05, 0.88);
            gradient.add_color_stop_rgba(0.55, 0.02, 0.03, 0.05, 0.55);
            gradient.add_color_stop_rgba(1.0, 0.02, 0.03, 0.05, 0.35);
        } else {
            gradient.add_color_stop_rgba(0.0, 0.02, 0.03, 0.05, 0.30);
            gradient.add_color_stop_rgba(1.0, 0.02, 0.03, 0.05, 0.10);
        }
        cr.set_source(&gradient)?;
        cr.paint()
    }

    pub(super) fn paint_warm_gradient(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        cr.set_source_rgb(0.055, 0.055, 0.060);
        cr.paint()?;
        if let Some(art) = self.art(&self.asset(WARM_GRADIENT)) {
            cr.save()?;
            cr.scale(
                DESIGN_WIDTH / f64::from(art.width()),
                layout.height / f64::from(art.height()),
            );
            cr.set_source_surface(&art, 0.0, 0.0)?;
            cr.source().set_extend(Extend::Pad);
            cr.paint()?;
            cr.restore()?;
        }
        Ok(())
    }

    pub(super) fn header_content(&self) -> HeaderContent {
        HeaderContent {
            settings_title: self.settings_options.then_some(SETTINGS[self.category].0),
            page: self.page,
            header_page: self.header_page(),
            library_open: self.library.open,
            high_contrast: self.high_contrast,
            header_focus: self.header_focus,
            menu_size: self.menu_size,
            menu_weight: self.menu_weight,
            search: self.asset("icons/search.png"),
            settings: self.asset("icons/settings.png"),
            profile: self.profile.clone(),
        }
    }

    pub(super) fn paint_header(&mut self, cr: &Context, layout: Layout, time: &str) -> Result<(), cairo::Error> {
        self.header_content().paint(cr, layout, time, |path| self.art(path))
    }
}

pub(super) struct HeaderContent {
    settings_title: Option<&'static str>,
    page: Page,
    header_page: Page,
    library_open: bool,
    high_contrast: bool,
    header_focus: Option<HeaderItem>,
    menu_size: f64,
    menu_weight: i32,
    search: PathBuf,
    settings: PathBuf,
    profile: PathBuf,
}

impl HeaderContent {
    pub(super) fn paint(
        &self, cr: &Context, layout: Layout, time: &str,
        mut load: impl FnMut(&std::path::Path) -> Option<cairo::ImageSurface>,
    ) -> Result<(), cairo::Error> {
        if self.page == Page::Settings && self.header_focus.is_none() {
            if self.settings_title.is_some() {
                let Rect(x, y, w, h) = layout.settings_back();
                label(cr, "‹", (x + w / 2., y + h * 0.78), layout.font(92.), 350, WHITE, Align::Center);
            }
            label(cr, self.settings_title.unwrap_or("Settings"), (145., layout.y(193.)),
                layout.font(73.), 350, WHITE, Align::Left);
            return Ok(());
        }
        let menu_scale = self.menu_size / 1.3;
        if let Some(title) = self.page.library_title().filter(|_| self.library_open) {
            let side = layout.font(134.);
            let cy = layout.y(146.);
            let tile = Rect(130. - side / 2., cy - side / 2., side, side);
            paint_hub_panel(cr, tile, 18.)?;
            if let Some(icon) = load(&self.search.with_file_name("game-library.png")) {
                let size = side * 1.52;
                image(cr, &icon, (130. - size / 2., cy - size / 2., size, size), false)?;
            }
            label(cr, title, (258., layout.y(166.)), layout.font(52.), 350, WHITE, Align::Left);
            if self.header_focus.is_none() {
                return Ok(());
            }
        }
        for (page, header, title) in [
            (Page::Games, HeaderItem::Games, "Games"),
            (Page::Apps, HeaderItem::Apps, "Apps"),
        ] {
            if self.library_open { break; }
            let active = self.page == page;
            let Rect(x, y, w, h) = layout.header_hit(header, self.header_page, self.menu_size);
            if self.header_focus == Some(header) {
                let bounds = Rect(x + 13., y + layout.y(9.), w - 26., h - layout.y(18.));
                draw_focus_ring(self.high_contrast, cr, bounds, 24.0)?;
            }
            super::native::tab_label(
                cr, title, (x + w / 2., y + h / 2.),
                layout.font(if active { 58. } else { 50. }) * menu_scale,
                if active { 700.max(self.menu_weight) } else { self.menu_weight },
                if active || self.high_contrast { WHITE } else { TAB_GREY },
            );
        }
        // Keep the header stationary when crossing the Welcome tile.
        let dx = 22.;
        let cy = layout.y(106.);
        let mut draw_icon = |cr: &Context, path: &PathBuf, Rect(x, y, w, h)| {
            if let Some(art) = load(path) {
                image(cr, &art, (x, y, w, h), false)?;
            }
            Ok::<_, cairo::Error>(())
        };
        for (item, path, icon) in [
            (
                HeaderItem::Search,
                &self.search,
                Rect(1997. + dx, cy - 40., 80., 80.),
            ),
            (
                HeaderItem::Settings,
                &self.settings,
                Rect(2157. + dx, cy - 36., 72., 72.),
            ),
        ] {
            if self.header_focus == Some(item) {
                let diameter = layout.y(97.0);
                let focus = Rect(
                    icon.0 + (icon.2 - diameter) / 2.0,
                    icon.1 + (icon.3 - diameter) / 2.0,
                    diameter,
                    diameter,
                );
                focus.fill(cr, diameter / 2.0, (0.91, 0.93, 0.97, 0.98))?;
                orbit(cr, focus, diameter / 2.0)?;
                cr.push_group();
                let result = draw_icon(cr, path, icon);
                let mask = cr.pop_group()?;
                result?;
                cr.set_source_rgb(0.02, 0.03, 0.05);
                cr.mask(mask)?;
            } else {
                draw_icon(cr, path, icon)?;
            }
        }
        let cx = 2349. + dx;
        let side = 70.;
        let radius = side / 2.;
        if let Some(art) = load(&self.profile) {
            let x = cx - side / 2.;
            let y = cy - side / 2.;
            cr.save()?;
            rounded(cr, x, y, side, side, radius);
            cr.clip();
            image(cr, &art, (x, y, side, side), true)?;
            cr.restore()?;
        }
        if self.header_focus == Some(HeaderItem::Profile) {
            let bounds = Rect(cx - 45., cy - 45., 90., 90.);
            let r = 45.;
            draw_focus_ring(self.high_contrast, cr, bounds, r)?;
        }
        if let Some((name, x)) = match self.header_focus {
            Some(HeaderItem::Search) => Some(("Search", 2037. + dx)),
            Some(HeaderItem::Settings) => Some(("Settings", 2193. + dx)),
            Some(HeaderItem::Profile) => Some(("Profile", cx)),
            _ => None,
        } {
            label(cr, name, (x, layout.y(196.)), layout.font(38.), 350, WHITE, Align::Center);
        }
        label(
            cr,
            time,
            (2736. + dx * 0.7, layout.y(129.)),
            layout.font(63.0),
            if self.high_contrast { 600 } else { 300 },
            WHITE,
            Align::Right,
        );
        Ok(())
    }

}

impl Home {
    pub(super) fn paint_carousel_tile(
        &mut self,
        cr: &Context,
        rect: Rect,
        entry: Option<&Entry>,
        ring: f64,
        phase: Option<u64>,
    ) -> Result<(), cairo::Error> {
        self.paint_tile_body(cr, rect, entry, ring)?;
        self.paint_tile_focus(cr, rect, ring, phase)
    }

    pub(super) fn paint_tile_body(
        &mut self,
        cr: &Context,
        rect: Rect,
        entry: Option<&Entry>,
        ring: f64,
    ) -> Result<(), cairo::Error> {
        let Rect(x, y, size, _) = rect;
        if self.page == Page::Games && entry.is_some_and(|entry| entry.id.is_empty()) {
            return self.paint_welcome_tile(cr, rect);
        }
        cr.save()?;
        rounded(cr, x, y, size, size, size * 34.0 / SELECTED);
        cr.clip();
        if self.page == Page::Apps || entry.is_none() {
            hub_panel_gradient(cr, rect)?;
        } else {
            cr.set_source_rgba(0.11, 0.13, 0.16, 0.85);
        }
        cr.paint()?;
        if let Some(entry) = entry {
            if let Some(art) = entry.image.as_deref().and_then(|path| self.art(path)) {
                let inset = if self.page == Page::Apps { size * 0.21 } else { 0.0 };
                image(
                    cr,
                    &art,
                    (x + inset, y + inset, size - 2.0 * inset, size - 2.0 * inset),
                    self.page == Page::Games,
                )?;
            }
        } else {
            let icon_size = size * (1.70 + 0.06 * ring);
            let inset = (size - icon_size) / 2.0;
            self.icon(
                cr,
                "icons/game-library.png",
                (x + inset, y + inset, icon_size, icon_size),
            )?;
        }
        cr.restore()
    }

    pub(super) fn focus_ring(
        &self, cr: &Context, rect: Rect, radius: f64,
    ) -> Result<(), cairo::Error> {
        draw_focus_ring(self.high_contrast, cr, rect, radius)
    }

    pub(super) fn paint_tile_focus(
        &self,
        cr: &Context,
        rect: Rect,
        ring: f64,
        phase: Option<u64>,
    ) -> Result<(), cairo::Error> {
        let Rect(x, y, size, _) = rect;
        if ring > 0.01 {
            let bounds = Rect(x - 8.0, y - 8.0, size + 16.0, size + 16.0);
            // Several tiles can still be shrinking. Keep their individual fade weights.
            paint_focus_border(cr, bounds, 34., ring, phase.unwrap_or(0), self.high_contrast)?;
        }
        Ok(())
    }

    fn paint_display_settings(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        if let Some(rect) = self.settings_focus_rect(layout) {
            settings_highlight(cr, rect, self.high_contrast)?;
        }
        if !self.settings_options {
            return self.paint_settings_groups(cr, layout);
        }
        if self.scale_menu.is_none() { self.paint_settings_help(cr, layout)?; }
        self.paint_settings_options(cr, layout, &self.settings_values())?;
        self.paint_scale_menu(cr, layout)
    }

    pub(super) fn settings_focus_rect(&self, layout: Layout) -> Option<Rect> {
        self.header_focus.is_none().then(|| {
            layout.settings_row(if self.settings_options { self.setting } else { self.category })
        })
    }

    pub(super) fn settings_values(&self) -> Vec<String> {
        (0..SETTINGS[self.category].1.len()).map(|index| self.setting_value(index)).collect()
    }

    pub(super) fn paint_settings_groups(&self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        for (index, (group, _)) in SETTINGS.iter().enumerate() {
            let row = layout.settings_row(index);
            super::settings_icons::paint(cr, index, row.0 + 74., row.1 + row.3 / 2., layout.font(62.))?;
            Self::paint_settings_label(cr, layout, index, group)?;
        }
        Ok(())
    }

    fn paint_settings_label(cr: &Context, layout: Layout, index: usize, name: &str) -> Result<(), cairo::Error> {
        let Rect(x, y, w, h) = layout.settings_row(index);
        if index > 0 {
            cr.set_source_rgba(1., 1., 1., 0.115);
            cr.rectangle(x + 43., y, w - 86., 1.5);
            cr.fill()?;
        }
        label(cr, name, (x + 146., y + h / 2. + layout.y(18.)),
            layout.font(49.), 350, WHITE, Align::Left);
        Ok(())
    }

    pub(super) fn paint_settings_help(&self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let Rect(x, _, width, _) = layout.settings_row(0);
        let text = self.setting_help();
        cr.set_source_rgba(1.,1.,1.,0.17);
        cr.rectangle(x + 43., layout.y(1390.), width - 86., 2.);
        cr.fill()?;
        label(cr, text, (x + 146., layout.y(1480.)), layout.font(36.), 400,
            if self.high_contrast { WHITE } else { (0.78,0.80,0.85) }, Align::Left);
        Ok(())
    }

    pub(super) fn paint_settings_options(&self, cr: &Context, layout: Layout, values: &[String]) -> Result<(), cairo::Error> {
        for (index, name) in SETTINGS[self.category].1.iter().enumerate() {
            Self::paint_settings_label(cr, layout, index, name)?;
            let Rect(left, top, width, height) = layout.settings_row(index);
            let right = left + width - 43.;
            let center = top + height / 2.;
            let baseline = center + layout.y(18.);
            if matches!((self.category, index), (4 | 7, 0..=1)) {
                settings_toggle(cr, right, center, values[index] == "On")?;
                continue;
            }
            if self.category == 6 && index < 2 {
                let x = right - 936.;
                let y = baseline - layout.y(22.);
                let level = f64::from(self.mix[index]) / 100.;
                for (fraction, alpha) in [(1., 0.20), (level, 0.95)] {
                    if fraction > 0. {
                        rounded(cr, x, y, fraction*715., layout.y(9.), 4.);
                        cr.set_source_rgba(1.,1.,1.,alpha);
                        cr.fill()?;
                    }
                }
                cr.arc(x + level * 715., y + layout.y(4.5), 13., 0., TAU);
                cr.set_source_rgb(1., 1., 1.);
                cr.fill()?;
            }
            label(
                cr,
                &values[index],
                (right, baseline),
                layout.font(42.0),
                350,
                if self.high_contrast { WHITE } else { GREY },
                Align::Right,
            );
            if matches!((self.category, index), (0, 4) | (1, 4) | (5, _) | (6, 2)) {
                label(cr, "›", (right + 24., baseline), layout.font(52.), 400, WHITE, Align::Center);
            }
            if self.category == 0 && index == 0 {
                label(
                    cr,
                    "▾",
                    (right + 24., baseline),
                    layout.font(48.0),
                    400,
                    GREY,
                    Align::Center,
                );
            }
        }
        Ok(())
    }

    pub(super) fn paint_scale_menu(&self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        if let Some(selected) = self.scale_menu {
            let first = layout.scale_choice(0);
            paint_hub_panel(cr, Rect(first.0, first.1, first.2, first.3 * SCALES.len() as f64), 22.)?;
            for (index, scale) in SCALES.iter().enumerate() {
                let rect = layout.scale_choice(index);
                if index == selected {
                    settings_highlight(cr, rect, self.high_contrast)?;
                }
                label(
                    cr,
                    &format!("{:.0} %", scale * 100.0),
                    (rect.0 + rect.2 / 2.0, rect.1 + rect.3 * 0.67),
                    layout.font(43.0),
                    400,
                    WHITE,
                    Align::Center,
                );
            }
        }
        Ok(())
    }
}

pub(super) fn settings_toggle(cr: &Context, right: f64, center: f64, on: bool) -> Result<(), cairo::Error> {
    rounded(cr, right - 100., center - 19., 100., 38., 19.);
    cr.set_source_rgba(1., 1., 1., if on { 0.64 } else { 0.21 });
    cr.fill()?;
    cr.arc(right - if on { 19. } else { 81. }, center, 24., 0., TAU);
    cr.set_source_rgb(1., 1., 1.);
    cr.fill()
}

pub(super) fn settings_highlight(cr: &Context, rect: Rect, contrast: bool) -> Result<(), cairo::Error> {
    rounded(cr, rect.0, rect.1, rect.2, rect.3, 6.);
    cr.set_source_rgba(0.94, 0.96, 1., 0.035);
    cr.fill()?;
    let inset = if contrast { 2.5 } else { FOCUS_STROKE / 2. };
    let Rect(x, y, w, h) = rect;
    draw_focus_ring(contrast, cr, Rect(x + inset, y + inset, w - inset * 2., h - inset * 2.),
        6.)
}

fn draw_focus_ring(
    high_contrast: bool, cr: &Context, rect: Rect, radius: f64,
) -> Result<(), cairo::Error> {
    if super::focus_sheen::record_border(cr, rect, radius) {
        return Ok(());
    }
    paint_focus_border(cr, rect, radius, 1., 0, high_contrast)
}

pub(super) fn orbit(cr: &Context, rect: Rect, radius: f64) -> Result<(), cairo::Error> {
    draw_focus_ring(false, cr, rect, radius)
}

pub(super) fn paint_focus_border(
    cr: &Context, rect: Rect, radius: f64, opacity: f64, phase: u64, high_contrast: bool,
) -> Result<(), cairo::Error> {
    if high_contrast {
        rounded(cr, rect.0, rect.1, rect.2, rect.3, radius);
        cr.set_line_width(4.55);
        cr.set_source_rgba(1., 1., 1., opacity);
        return cr.stroke();
    }
    paint_orbit_wave(cr, rect, radius, FOCUS_STROKE, opacity, phase as f64 / ORBIT_NS as f64)
}

// Follow shell.py's clockwise brightness wave using distance along the outline.
fn paint_orbit_wave(
    cr: &Context,
    Rect(x, y, w, h): Rect,
    radius: f64,
    stroke: f64,
    opacity: f64,
    phase: f64,
) -> Result<(), cairo::Error> {
    let radius = radius.min(w / 2.0).min(h / 2.0);
    let horizontal = w - 2.0 * radius;
    let vertical = h - 2.0 * radius;
    let quarter_turn = PI / 2.0;
    let corner = radius * quarter_turn;
    let perimeter = 2.0 * (horizontal + vertical) + 4.0 * corner;
    cr.save()?;
    cr.set_line_cap(cairo::LineCap::Round);
    rounded(cr, x, y, w, h, radius);
    cr.set_line_width(stroke * 2.2);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.05 * opacity);
    cr.stroke_preserve()?;

    let base = LinearGradient::new(x, y, x + w, y + h);
    base.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.30 * opacity);
    base.add_color_stop_rgba(0.5, 1.0, 1.0, 1.0, 0.40 * opacity);
    base.add_color_stop_rgba(1.0, 1.0, 1.0, 1.0, 0.30 * opacity);
    cr.set_line_width(stroke);
    cr.set_source(base)?;
    cr.stroke()?;

    // Each straight side and quarter circle shares one gradient. The stops
    // follow distance along the outline, so brightness crosses a corner at
    // the same speed as it crosses a straight side.
    cr.set_line_cap(cairo::LineCap::Butt);
    let brightness = |distance: f64| {
        let wave = 0.5 + 0.5 * (TAU * (distance / perimeter - phase)).cos();
        let blend = wave * wave * (3.0 - 2.0 * wave);
        opacity * (0.36 + 0.34 * wave) * (0.35 + 0.65 * blend)
    };
    let corners = [
        (x + w - radius, y + radius),
        (x + w - radius, y + h - radius),
        (x + radius, y + h - radius),
        (x + radius, y + radius),
    ];
    let mut from = (x + radius, y);
    let mut travelled = 0.0;
    for (i, (cx, cy)) in corners.into_iter().enumerate() {
        let start = (i as f64 - 1.0) * quarter_turn;
        let end = start + quarter_turn;
        let on_corner = |angle: f64| (cx + radius * angle.cos(), cy + radius * angle.sin());
        let straight_end = on_corner(start);
        let length = if i % 2 == 0 { horizontal } else { vertical };
        if length > 0.0 {
            let gradient = LinearGradient::new(from.0, from.1, straight_end.0, straight_end.1);
            let stops = (length / 16.0).ceil().max(1.0) as usize;
            for step in 0..=stops {
                let t = step as f64 / stops as f64;
                gradient.add_color_stop_rgba(t, 1.0, 1.0, 1.0, brightness(travelled + t * length));
            }
            cr.move_to(from.0, from.1);
            cr.line_to(straight_end.0, straight_end.1);
            cr.set_source(gradient)?;
            cr.stroke()?;
            travelled += length;
        }

        let to = on_corner(end);
        let gradient = LinearGradient::new(straight_end.0, straight_end.1, to.0, to.1);
        for step in 0..=4 {
            let t = f64::from(step) / 4.0;
            // Convert arc length to distance projected along the gradient.
            let angle = t * quarter_turn;
            let stop = (1.0 - angle.cos() + angle.sin()) * 0.5;
            gradient.add_color_stop_rgba(stop, 1.0, 1.0, 1.0, brightness(travelled + t * corner));
        }
        cr.arc(cx, cy, radius, start, end);
        cr.set_source(gradient)?;
        cr.stroke()?;
        travelled += corner;
        from = to;
    }
    cr.restore()
}

pub(super) fn profile(root: &std::path::Path) -> PathBuf {
    let user = gio::glib::user_name();
    [
        PathBuf::from("/var/lib/AccountsService/icons").join(user),
        gio::glib::home_dir().join(".face"),
        root.join("profile.png"),
    ]
    .into_iter()
    .find(|path| path.is_file())
    .unwrap_or_else(|| root.join("assets").join(super::control::Control::Profile.icon()))
}

#[derive(Debug)]
pub(super) struct Particle {
    target: (f64, f64),
    wave: (f64, f64),
    drift: (f64, f64),
    radius: f64,
    opacity: f64,
    gold: bool,
    phase: f64,
}

pub(super) fn particles() -> Vec<Particle> {
    let mut rng = StdRng::seed_from_u64(87);
    (0..140)
        .map(|_| {
            let mut normal = |center: f64, spread: f64| {
                let normal = (0..6).map(|_| rng.gen::<f64>()).sum::<f64>() - 3.0;
                (center + normal * spread * 2.0_f64.sqrt()).clamp(0.0, 1.0)
            };
            let clustered = normal(0.39, 0.22);
            let vertical = normal(0.49, 0.25);
            Particle {
                target: if rng.gen_bool(0.66) {
                    (clustered, vertical)
                } else {
                    (rng.gen(), rng.gen())
                },
                wave: (rng.gen(), rng.gen_range(-0.03..0.03)),
                drift: (rng.gen_range(-0.025..0.025), rng.gen_range(-0.025..0.025)),
                radius: if rng.gen_bool(0.08) {
                    rng.gen_range(2.4..4.4)
                } else {
                    rng.gen_range(0.3..2.2)
                },
                opacity: if rng.gen_bool(0.12) {
                    rng.gen_range(0.66..0.96)
                } else {
                    rng.gen_range(0.06..0.64)
                },
                gold: rng.gen_bool(0.18),
                phase: rng.gen_range(0.0..TAU),
            }
        })
        .collect()
}

pub(super) fn paint_launch_cover(
    cr: &Context,
    layout: Layout,
    art: Option<&cairo::ImageSurface>,
) -> Result<(), cairo::Error> {
    cr.set_source_rgb(0.0, 0.0, 0.0);
    cr.paint()?;
    if let Some(art) = art {
        image(cr, art, (0.0, 0.0, DESIGN_WIDTH, layout.height), true)?;
    }
    Ok(())
}

pub(super) fn paint_welcome(
    cr: &Context,
    layout: Layout,
    elapsed: f64,
    particles: &[Particle],
) -> Result<(), cairo::Error> {
    paint_welcome_word(cr, layout, elapsed)?;
    paint_welcome_particles(cr, layout, elapsed, particles)
}

pub(super) fn welcome_reveal(elapsed: f64) -> f64 {
    let progress = ((elapsed - 1.0) / 4.0).clamp(0.0, 1.0);
    (1.0 - (progress * PI).cos()) / 2.0
}

pub(super) fn paint_welcome_word(
    cr: &Context,
    layout: Layout,
    elapsed: f64,
) -> Result<(f64, f64), cairo::Error> {
    let reveal = welcome_reveal(elapsed);
    if reveal > 0.0 {
        cr.select_font_face("SF Compact Display", FontSlant::Normal, FontWeight::Bold);
        cr.set_font_size(layout.height * 0.055);
        let font = cr.font_extents()?;
        let advance = cr.text_extents("Welcome")?.x_advance();
        let left = (DESIGN_WIDTH - advance) / 2.0;
        let baseline = (layout.height + font.ascent() - font.descent()) / 2.0;
        let pad = layout.height * 0.012;
        cr.save()?;
        cr.rectangle(left - pad, 0.0, (advance + pad * 2.0) * reveal, layout.height);
        cr.clip();
        cr.move_to(left, baseline);
        cr.text_path("Welcome");
        cr.set_source_rgba(1.0, 0.84, 0.70, 0.12);
        cr.set_line_width(7.2);
        cr.stroke_preserve()?;
        cr.set_source_rgba(0.93, 0.92, 0.88, 0.18);
        cr.set_line_width(3.2);
        cr.stroke_preserve()?;
        let tint = LinearGradient::new(0.0, 0.0, DESIGN_WIDTH, 0.0);
        tint.add_color_stop_rgb(0.0, 0.99, 0.87, 0.77);
        tint.add_color_stop_rgb(0.48, 0.91, 0.91, 0.91);
        tint.add_color_stop_rgb(1.0, 0.73, 0.82, 0.96);
        cr.set_source(&tint)?;
        cr.fill()?;
        cr.restore()?;
        return Ok((left - pad, advance + pad * 2.0));
    }
    Ok((0.0, 0.0))
}

pub(super) fn paint_welcome_particles(
    cr: &Context,
    layout: Layout,
    elapsed: f64,
    particles: &[Particle],
) -> Result<(), cairo::Error> {
    for (_, particle, x, y, alpha) in visible_particles(layout, elapsed, particles) {
        particle.paint(cr, x, y, alpha)?;
    }
    Ok(())
}

pub(super) fn visible_particles(
    layout: Layout,
    elapsed: f64,
    particles: &[Particle],
) -> impl Iterator<Item = (usize, &Particle, f64, f64, f64)> {
    let spread = ((elapsed - 1.0) / 3.8).clamp(0.0, 1.0);
    let spread = spread * spread * (3.0 - 2.0 * spread);
    let drift = 1.0 - (-elapsed * 0.35).exp();
    particles.iter().enumerate().filter_map(move |(index, particle)| {
        let (wx, wy) = particle.wave;
        let fade = ((elapsed - wx * 0.82) / 0.16).clamp(0.0, 1.0);
        let opacity = particle.opacity * fade * (0.58 + 0.42 * (elapsed * 3.0 + particle.phase).sin());
        if opacity < 0.004 {
            return None;
        }
        let wave_y = 0.70 - 0.24 * wx + 0.075 * (wx * TAU - elapsed * 0.65).sin() + wy;
        let x = DESIGN_WIDTH
            * (wx * (1.0 - spread)
                + particle.target.0 * spread
                + particle.drift.0 * drift
                + 0.006 * (elapsed * 0.72 + particle.phase).sin());
        let y = layout.height
            * (wave_y * (1.0 - spread)
                + particle.target.1 * spread
                + particle.drift.1 * drift
                + 0.0045 * (elapsed * 0.55 + particle.phase * 1.37).sin());
        Some((index, particle, x, y, opacity))
    })
}

impl Particle {
    pub(super) fn extent(&self) -> f64 {
        if self.radius >= 1.8 {
            self.radius * 3.2
        } else {
            self.radius
        }
    }

    pub(super) fn paint(&self, cr: &Context, x: f64, y: f64, opacity: f64) -> Result<(), cairo::Error> {
        let (r, g, b) = if self.gold {
            (1.0, 0.73, 0.54)
        } else {
            (0.93, 0.95, 1.0)
        };
        if self.radius >= 1.8 {
            let radius = self.extent();
            let glow = RadialGradient::new(x, y, 0.0, x, y, radius);
            glow.add_color_stop_rgba(0.0, r, g, b, opacity * 0.22);
            glow.add_color_stop_rgba(1.0, r, g, b, 0.0);
            cr.rectangle(x - radius, y - radius, radius * 2.0, radius * 2.0);
            cr.set_source(&glow)?;
            cr.fill()?;
        }
        cr.arc(x, y, self.radius, 0.0, TAU);
        cr.set_source_rgba(r, g, b, opacity);
        cr.fill()
    }
}

#[cfg(test)]
mod carousel_motion_tests {
    use super::*;

    #[test]
    fn header_focus_centers_on_the_rendered_tab_at_each_menu_size() {
        use cairo::{Format, ImageSurface};

        let mut home = Home::new_before_catalog();
        for page in [Page::Apps, Page::Games] {
            home.open_page(page);
            for tab in [HeaderItem::Apps, HeaderItem::Games] {
                home.header_focus = Some(tab);
                for (height, weight) in [(1620., 400), (1800., 800)] {
                    let layout = Layout { height };
                    home.menu_weight = weight;
                    for size in super::super::MENU_SIZES {
                        home.menu_size = size;
                        let mut surface = ImageSurface::create(Format::A8, 1000, 220).unwrap();
                        // The compositor records the border separately, leaving only text on the surface.
                        let area = {
                            let cr = Context::new(&surface).unwrap();
                            super::super::focus_sheen::paint_with_focus(&cr, |cr| {
                                home.header_content().paint(cr, layout, "12:34", |_| None)
                            }).unwrap().unwrap()
                        };
                        let Rect(x, y, w, h) = area.border_bounds().unwrap();
                        let hit = layout.header_hit(tab, page, size);
                        let stride = surface.stride() as usize;
                        let pixels = surface.data().unwrap();
                        let (mut left, mut top, mut right, mut bottom) = (1000, 220, 0, 0);
                        for row in 0..220 {
                            for col in hit.0 as usize..(hit.0 + hit.2) as usize {
                                if pixels[row * stride + col] > 32 {
                                    left = left.min(col);
                                    top = top.min(row);
                                    right = right.max(col + 1);
                                    bottom = bottom.max(row + 1);
                                }
                            }
                        }
                        assert!(left < right && top < bottom);
                        assert!((x + w / 2. - (left + right) as f64 / 2.).abs() <= 1.5);
                        assert!((y + h / 2. - (top + bottom) as f64 / 2.).abs() <= 1.5);
                        assert!(x < left as f64 && x + w > right as f64);
                        assert!(y < top as f64 && y + h > bottom as f64);
                    }
                }
            }
        }
    }

    #[test]
    fn panel_translucency_is_uniform_across_shapes_and_rotations() {
        use cairo::{Format, ImageSurface};
        for (w, h, angle) in [(64., 64., 0.), (240., 48., 0.), (48., 240., 0.), (128., 96., PI / 6.)] {
            let mut surface = ImageSurface::create(Format::A8, 256, 256).unwrap();
            let cr = Context::new(&surface).unwrap();
            cr.translate(128., 128.);
            cr.rotate(angle);
            cr.translate(-w / 2., -h / 2.);
            paint_hub_panel(&cr, Rect(0., 0., w, h), 6.).unwrap();
            let points = [0.15, 0.5, 0.85].map(|t| cr.user_to_device(w * t, h * t));
            drop(cr);
            let stride = surface.stride() as usize;
            let data = surface.data().unwrap();
            for (x, y) in points {
                assert!((224..=225).contains(&data[y as usize * stride + x as usize]));
            }
            assert_eq!(data[0], 0);
        }
    }

    #[test]
    fn both_library_tiles_use_the_hub_gradient_behind_the_glyph() {
        use cairo::{Format, ImageSurface};

        let mut home = Home::new();
        home.root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let tile = Rect(8., 8., 304., 304.);
        let render = |paint: &mut dyn FnMut(&Context) -> Result<(), cairo::Error>| {
            let mut surface = ImageSurface::create(Format::ARgb32, 320, 320).unwrap();
            {
                let cr = Context::new(&surface).unwrap();
                paint(&cr).unwrap();
            }
            let pixels = surface.data().unwrap().to_vec();
            pixels
        };
        let gradient = render(&mut |cr| paint_hub_panel(cr, tile, 34.));
        let pixel = |pixels: &[u8], x: usize, y: usize| {
            let offset = (y * 320 + x) * 4;
            u32::from_ne_bytes(pixels[offset..offset + 4].try_into().unwrap())
        };
        for page in [Page::Games, Page::Apps] {
            home.page = page;
            for growth in [0., 1.] {
                let actual = render(&mut |cr| home.paint_tile_body(cr, tile, None, growth));
                for point in [(0, 0), (40, 40), (275, 270)] {
                    assert_eq!(pixel(&actual, point.0, point.1), pixel(&gradient, point.0, point.1));
                }
                assert!(actual.chunks_exact(4).any(|pixel| pixel == [255; 4]));
            }
        }
    }

    #[test]
    fn all_app_carousel_sizes_use_the_library_tile_background() {
        use cairo::{Format, ImageSurface};
        let mut home = Home::new_before_catalog();
        home.page = Page::Apps;
        let app = Entry {
            id: "app".into(), label: "App".into(), image: None,
            hero: None, logo: None, description: None,
        };
        for growth in [0., 0.5, 1.] {
            let size = TILE + (SELECTED - TILE) * growth;
            let rect = Rect(10., 10., size, size);
            let mut render = |entry: Option<&Entry>| {
                let mut surface = ImageSurface::create(Format::ARgb32, 384, 384).unwrap();
                let cr = Context::new(&surface).unwrap();
                home.paint_tile_body(&cr, rect, entry, growth).unwrap();
                drop(cr);
                let pixels = surface.data().unwrap().to_vec();
                pixels
            };
            let (app, library) = (render(Some(&app)), render(None));
            for t in [0.12, 0.88] {
                let pos = (10. + size * t) as usize;
                let offset = 4 * (pos * 384 + pos);
                assert_eq!(&app[offset..offset + 4], &library[offset..offset + 4]);
                let argb = u32::from_ne_bytes(app[offset..offset + 4].try_into().unwrap());
                assert!((224..=225).contains(&(argb >> 24)));
            }
        }
    }

    #[test]
    fn compact_carousel_keeps_the_same_anchor_on_every_tile() {
        let layout = Layout { height: 1620. };
        let pose = CarouselPose::resting(0);
        let mut games = layout.tiles(pose, 4, None);
        for (x, side) in [(172., 193.2), (381.2, 121.9), (511.1, 121.9)] {
            let (_, Rect(left, top, w, h), _) = games.next().unwrap();
            assert!((left - x * 1.5).abs() < 1e-6 && (w - side * 1.5).abs() < 1e-6);
            assert_eq!((top, h), (189., w));
        }
        for index in 0..SLOTS {
            let (_, Rect(x, _, size, _), _) = layout.tiles(CarouselPose::resting(index), SLOTS - 1, None)
                .find(|(i, _, _)| *i == index).unwrap();
            assert!((x - FIRST).abs() < 1e-6 && size == SELECTED);
        }
        let (play, more) = layout.buttons();
        assert_eq!((play.0, play.2, more.0), (258., 501., 783.));
        assert!((play.1 / 1.5 - 835.).abs() < 1.);
        let trophy = Home::carousel_achievement_rect(layout);
        assert_eq!(play.1 + play.3, trophy.1 + trophy.3);
    }

    #[test]
    fn content_anchors_and_pointer_targets_match_on_wide_and_tall_outputs() {
        for (w, h) in [(1920., 1080.), (3840., 2160.), (1280., 800.), (2880., 1800.), (3440., 1440.)] {
            let layout = Layout { height: DESIGN_WIDTH * h / w };
            let (left, top, scale) = layout.content_fit();
            assert!(left >= -1e-6 && top >= -1e-6);
            for i in 0..super::super::GRID_CAPACITY {
                let rect @ Rect(x, y, width, height) = super::super::search_cell(i);
                assert_eq!(width, height);
                let cx = (left + (x + width / 2.) * scale) / DESIGN_WIDTH;
                let cy = (top + (y + height / 2.) * scale) / layout.height;
                let (px, py) = layout.content_point(cx, cy);
                assert!(rect.contains(px, py));
            }
            for selection in [0, 1, 2, SLOTS - 1] {
                let pose = CarouselPose::resting(selection);
                let (_, Rect(x, y, size, h), _) = layout.tiles(pose, SLOTS - 1, None)
                    .find(|(i, _, _)| *i == selection).unwrap();
                assert!((x - 258.).abs() < 1e-6 && size == SELECTED && h == SELECTED);
                assert!(y + size < layout.buttons().0.1);
            }
        }
    }

    #[test]
    fn second_selection_keeps_equal_gaps_and_first_tile_in_view() {
        let layout = Layout { height: 1620. };
        // Reference positions at 1080p. Keep the previous cover inset and
        // leave the same 16 px on either side of the selected artwork.
        let tiles: Vec<_> = layout.tiles(CarouselPose::resting(1), 3, None)
            .map(|(_, Rect(x, _, side, _), _)| (x / 1.5, side / 1.5))
            .collect();
        let expected = [(34.1, 121.9), (172., 193.2), (381.2, 121.9), (511.1, 121.9)];
        assert_eq!(tiles.len(), expected.len());
        for ((x, side), (left, size)) in tiles.into_iter().zip(expected) {
            assert!((x - left).abs() < 1e-6 && (side - size).abs() < 1e-6);
        }
    }

    #[test]
    fn first_pair_keeps_its_spacing_through_motion_and_rapid_reversal() {
        let layout = Layout { height: DESIGN_HEIGHT };
        let start = Instant::now();
        let forward = CarouselMotion::new(CarouselPose::resting(0), 1, start, None, false);
        let turn = start + Duration::from_millis(93);
        let back = CarouselMotion::new(forward.pose(turn), 0, turn, Some(&forward), false);
        for motion in [&forward, &back] {
            for ms in 0..=340 {
                let pose = motion.pose(motion.start + Duration::from_millis(ms));
                let mut tiles = layout.tiles(pose, 2, None);
                let (_, Rect(first, _, width, _), _) = tiles.next().unwrap();
                let (_, Rect(second, _, _, _), _) = tiles.next().unwrap();
                assert!((second - first - width - FOCUS_GAP).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn rapid_retarget_inherits_pose_and_settles_art_on_the_final_selection() {
        let start = Instant::now();
        let first = CarouselMotion::new(CarouselPose::resting(0), 1, start, None, false);
        let second_input = start + Duration::from_millis(93);
        let previous = first.pose(second_input);
        let second = CarouselMotion::new(previous, 2, second_input, Some(&first), false);
        assert_eq!(second.pose(second_input).offset, previous.offset);
        assert_eq!(second.pose(second_input).grow, previous.grow);
        let sample = Duration::from_millis(1);
        let incoming = previous.offset - first.pose(second_input - sample).offset;
        let outgoing = second.pose(second_input + sample).offset - previous.offset;
        assert!(incoming > 0.0 && outgoing > 0.0);
        assert!((incoming - outgoing).abs() < incoming * 0.15);
        let third_input = second_input + Duration::from_millis(93);
        assert_eq!(second.backdrop_progress(third_input), 0.0);

        let third = CarouselMotion::new(second.pose(third_input), 1, third_input, Some(&second), false);
        assert_eq!(third.backdrop_progress(third_input + Duration::from_millis(145)), 0.0);
        let arrived = third_input + Duration::from_millis(340);
        assert_eq!(third.pose(arrived).grow, CarouselPose::resting(1).grow);
        assert!(third.active(arrived));
        let settled = third_input + Duration::from_millis(260);
        assert!(third.backdrop_progress(settled) < 0.01);
        assert!(third.active(settled));

        let deadline = third_input + Duration::from_millis(250);
        assert_eq!(third.backdrop_progress(deadline - sample), 0.0);
        assert!(third.backdrop_progress(deadline + sample) > 0.0);
        assert!((third.backdrop_progress(deadline + BACKDROP_FADE / 2) - 0.5).abs() < 1e-6);
        assert!(!third.active(deadline + BACKDROP_FADE));

        let reduced = CarouselMotion::new(previous, 2, second_input, None, true);
        assert_eq!(reduced.pose(second_input).grow, CarouselPose::resting(2).grow);
        let deadline = second_input + BACKDROP_SETTLE_DELAY;
        assert_eq!(reduced.backdrop_progress(deadline - sample), 0.0);
        assert_eq!(reduced.backdrop_progress(deadline), 1.0);
    }

    #[test]
    fn login_row_slides_from_offscreen_before_focus_expands() {
        let layout = Layout { height: 1620. };
        let rest = CarouselPose::resting(0);
        assert_eq!(layout.tiles(rest, SLOTS - 1, Some(0.)).count(), 0);
        let start = rest.entering(0.05);
        assert!(start.travel[0] < start.travel[1]);
        assert_eq!(start.travel[1], DESIGN_WIDTH - FIRST);
        assert_eq!(rest.entering(1.16).grow[0], 0.);
        let parked = rest.entering(1.70);
        assert_eq!(parked.travel, [0.; SLOTS]);
        assert!(parked.grow[0] > 0. && parked.grow[0] < 0.5);
        assert_eq!(rest.entering(2.66).grow, rest.grow);
    }

    #[test]
    fn login_travel_limits_frame_steps_and_arrives_at_the_same_time() {
        let rest = CarouselPose::resting(0);
        for hz in [60, 90, 120, 144, 165, 240] {
            let mut previous = rest.entering(0.);
            for frame in 1..=hz * 3 {
                let now = frame as f64 / f64::from(hz);
                let pose = rest.entering(now);
                for i in 0..SLOTS {
                    let step = previous.travel[i] - pose.travel[i];
                    assert!((0.0..=DESIGN_WIDTH * 2.0 / f64::from(hz)).contains(&step));
                    assert!(pose.depth[i] >= previous.depth[i]);
                    if now >= ENTRANCE_DURATION {
                        assert_eq!(pose.travel[i], 0.);
                        assert_eq!(pose.depth[i], 1.);
                    }
                }
                previous = pose;
            }
        }
    }

    #[test]
    fn entrance_travels_before_expanding_and_can_be_interrupted() {
        let layout = Layout { height: 1620. };
        let pose = CarouselPose::resting(0);
        for frame in 0..=400 {
            let time = frame as f64 / 144.;
            let mut edge = 0.;
            for (_, Rect(left, _, side, _), ring) in layout.tiles(pose, SLOTS - 1, Some(time)) {
                assert!(left >= edge);
                if time < EXPAND_START {
                    assert!(side <= TILE);
                    assert_eq!(ring, 0.);
                }
                edge = left + side;
            }
        }
        let now = Instant::now();
        for time in [0.18, 0.9, 1.6, 2.4] {
            let before = pose.entering(time);
            let motion = CarouselMotion::new(before, 1, now, None, false);
            let after = motion.pose(now);
            assert_eq!(after.travel, before.travel);
            assert_eq!(after.depth, before.depth);
            assert_eq!(after.grow, before.grow);
        }
    }

    #[test]
    fn focus_wave_advances_on_every_refresh() {
        let mut home = Home::new_before_catalog();
        home.high_contrast = false;
        home.reduced_motion = false;
        for hz in [60, 90, 120, 144, 240] {
            let start = home.orbit_started;
            let a = home.carousel_orbit(start).unwrap();
            let b = home.carousel_orbit(start + Duration::from_secs_f64(1. / hz as f64)).unwrap();
            assert!(b > a);
            assert_eq!(home.carousel_orbit(start + Duration::from_secs(9)), Some(a));
        }
    }

    #[test]
    fn carousel_uses_the_same_clock_on_each_tab() {
        let start = Instant::now();
        let duration = 340;
        let motion = CarouselMotion::new(CarouselPose::resting(0), 1, start, None, false);
        assert!(motion.travelling(start + Duration::from_millis(duration - 1)));
        assert!(!motion.travelling(start + Duration::from_millis(duration)));
        let midpoint = motion.pose(start + Duration::from_millis(duration / 2));
        assert!((midpoint.grow[1] - carousel_easing(0.5)).abs() < 1e-6);
    }
}
