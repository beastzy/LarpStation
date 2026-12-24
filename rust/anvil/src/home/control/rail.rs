//! Shared layout and animated cover strip for Music and Switcher.
use super::{Home, Layout, Panel, Rect, DESIGN_WIDTH};
use cairo::{Context, Error, LinearGradient};
use std::time::Instant;

pub(super) const WIDTH: f64 = 996.;
pub(super) const HEIGHT: f64 = 648.;
pub(super) const LIBRARY_HEIGHT: f64 = 670.;
pub(super) const VISIBLE: usize = 4;
const SECONDS: f64 = 0.235;
const SCALE: f64 = 0.85;

pub(in crate::home) type RailMotion = (Instant, Vec<(usize, Rect, f64)>);

#[derive(Debug, PartialEq)]
pub(in crate::home) enum RailKey {
    Music((String, bool, bool, bool)),
    Window(u64, bool, bool, bool, bool),
}

pub(super) fn frame(layout: Layout, height: f64) -> (f64, f64, f64) {
    let (width, scale) = if height == LIBRARY_HEIGHT {
        (1500., layout.y(1.).min(1.) * 0.95)
    } else {
        (WIDTH, (layout.height / 1080.).min(1.5))
    };
    // Keep the panel anchored above the dock and hit testing in sync.
    let scale = scale * SCALE;
    (
        (DESIGN_WIDTH - width * scale) / 2.,
        layout.y(1544.) - height * scale,
        scale,
    )
}

impl Home {
    pub(in crate::home) fn rail_visible(&self) -> bool {
        self.control_panel == Some(Panel::Switcher) || self.music_visible()
    }

    fn rail_count(&self) -> usize {
        if self.control_panel == Some(Panel::Switcher) {
            self.control_windows.len()
        } else {
            self.playlist_count()
        }
    }

    fn rail_index(&self) -> usize {
        if self.control_panel == Some(Panel::Switcher) {
            self.control_row
        } else {
            self.playlist_index()
        }
    }

    pub(super) fn rail_offset(&self) -> usize {
        self.rail_index()
            .saturating_sub(1)
            .min(self.rail_count().saturating_sub(VISIBLE))
    }

    pub(super) fn begin_rail_slide(&mut self, now: Instant) {
        self.rail_motion = Some((now, self.rail_rects(Some(now))));
    }

    pub(in crate::home) fn rail_tile_key(&self, i: usize, live: bool) -> RailKey {
        if self.control_panel == Some(Panel::Switcher) {
            RailKey::Window(
                self.switcher_revision,
                live,
                self.control_row == i,
                self.switcher_focused(i),
                self.high_contrast,
            )
        } else {
            RailKey::Music(self.music_tile_key(i))
        }
    }

    pub(in crate::home) fn paint_rail_tile(
        &mut self,
        cr: &Context,
        i: usize,
        live: bool,
    ) -> Result<(), Error> {
        if self.control_panel == Some(Panel::Switcher) {
            self.paint_switcher_tile(cr, i, live)
        } else {
            self.paint_music_tile(cr, i)
        }
    }

    pub(in crate::home) fn paint_rail_veil(&self, cr: &Context, layout: Layout) -> Result<(), Error> {
        let fade = LinearGradient::new(0., 0., 0., layout.height);
        for (offset, alpha) in [(0., 0.30), (0.34, 0.79), (0.7, 0.92), (1., 0.98)] {
            fade.add_color_stop_rgba(offset, 0.018, 0.026, 0.062, alpha);
        }
        cr.set_source(&fade)?;
        cr.paint()
    }

    pub(in crate::home) fn rail_moving(&self, now: Instant) -> bool {
        self.rail_visible()
            && !self.reduced_motion
            && self
                .rail_motion
                .as_ref()
                .is_some_and(|(at, _)| now.saturating_duration_since(*at).as_secs_f64() < SECONDS)
    }

    fn target_rect(&self, index: usize) -> Rect {
        let current = self.rail_index();
        let x = 2.
            + VISIBLE.saturating_sub(self.rail_count()) as f64 * 116.5
            + (index as f64 - self.rail_offset() as f64) * 233.
            + if index > current { 85. } else { 0. };
        let w = if index == current { 294. } else { 209. };
        Rect(x, 286. - w / 2., w, w)
    }

    pub(super) fn rail_rects(&self, now: Option<Instant>) -> Vec<(usize, Rect, f64)> {
        let start = self.rail_offset();
        let mut tiles: Vec<_> = (start..(start + VISIBLE).min(self.rail_count()))
            .map(|i| (i, self.target_rect(i), 1.))
            .collect();
        let Some(now) = now.filter(|&now| self.rail_moving(now)) else {
            return tiles;
        };
        let Some((at, previous)) = &self.rail_motion else {
            return tiles;
        };
        let t = 1. - (1. - now.saturating_duration_since(*at).as_secs_f64() / SECONDS).powi(3);
        // Resume from the on-screen positions if another press interrupts a slide.
        for (index, r, alpha) in &mut tiles {
            let Rect(x, y, w, _) = *r;
            let (Rect(a, b, s, _), opacity) = previous
                .iter()
                .find(|(id, _, _)| id == index)
                .map(|(_, r, o)| (*r, *o))
                .unwrap_or((Rect(x + if *index == start { -233. } else { 233. }, y, w, w), 0.));
            let size = s + (w - s) * t;
            *r = Rect(a + (x - a) * t, b + (y - b) * t, size, size);
            *alpha = opacity + (1. - opacity) * t;
        }
        for &(index, Rect(x, y, w, h), opacity) in previous {
            if index < self.rail_count() && (index + 1 == start || index == start + VISIBLE) {
                let end = self.target_rect(index).0;
                tiles.push((index, Rect(x + (end - x) * t, y, w, h), opacity * (1. - t)));
            }
        }
        tiles
    }

    pub(super) fn hit_rail(&self, x: f64, y: f64) -> Option<usize> {
        self.rail_rects(Some(Instant::now()))
            .into_iter()
            .take(VISIBLE)
            .find(|(_, Rect(a, b, w, h), alpha)| *alpha > 0.15 && Rect(*a, *b, *w, *h + 48.).contains(x, y))
            .map(|(i, _, _)| i)
    }

    pub(in crate::home) fn rail_tiles(
        &self,
        layout: Layout,
        now: Option<Instant>,
    ) -> Vec<(usize, Rect, f64)> {
        let (ox, oy, s) = frame(layout, HEIGHT);
        self.rail_rects(now)
            .into_iter()
            .map(|(i, Rect(x, y, w, _), alpha)| (i, Rect(ox + x * s, oy + y * s, w * s, w * s), alpha))
            .collect()
    }
}
