//! Compact playback strip and the gradient behind the playlist carousel.
use super::*;
use crate::home::{
    native::{bounded_label, ellipsized},
    spotify_library::Request as Job,
};

impl Home {
    pub(in crate::home) fn paint_music_veil(&self, cr: &Context, layout: Layout) -> Result<(), Error> {
        let fade = LinearGradient::new(0., 0., 0., layout.height);
        for (offset, alpha) in [(0., 0.30), (0.34, 0.79), (0.7, 0.92), (1., 0.98)] {
            fade.add_color_stop_rgba(offset, 0.018, 0.026, 0.062, alpha);
        }
        cr.set_source(&fade)?;
        cr.paint()
    }

    pub(in crate::home::control) fn paint_music(&self, cr: &Context, layout: Layout) -> Result<(), Error> {
        let (x, y, s) = frame(layout, self.panel_height());
        cr.save()?;
        cr.translate(x, y);
        cr.scale(s, s);
        if self.spotify_library.open() {
            let grad = LinearGradient::new(0., 0., 780., LIBRARY_HEIGHT);
            grad.add_color_stop_rgb(0., 0.084, 0.269, 0.168);
            grad.add_color_stop_rgb(0.9, 0.067, 0.068, 0.068);
            rounded(cr, 0., 0., 1500., LIBRARY_HEIGHT, 40.);
            cr.set_source(&grad)?;
            cr.fill()?;
            spotify_mark(cr, 95., 82., 35.)?;
            label(cr, "Spotify", (143., 100.), 52., 800, WHITE, Align::Left);
            self.paint_library_panel(cr)?;
            return cr.restore();
        }
        let lib = &self.spotify_library;
        if matches!(self.control_row, PRIMARY | SECONDARY) {
            let (a, b) = if lib.configured() {
                ("Your Library", self.spotify_destination())
            } else {
                (self.spotify_destination(), "Advanced")
            };
            for (index, title) in [(PRIMARY, a), (SECONDARY, b)] {
                let rect = self.music_button(index);
                let focused = self.control_row == index;
                rounded(cr, rect.0, rect.1, rect.2, rect.3, 30.);
                if focused {
                    cr.set_source_rgb(1., 1., 1.);
                } else {
                    cr.set_source_rgba(1., 1., 1., 0.1);
                }
                cr.fill()?;
                tab_label(
                    cr,
                    title,
                    (rect.0 + rect.2 / 2., 49.),
                    22.,
                    620,
                    if focused { (0., 0., 0.) } else { WHITE },
                );
                if focused {
                    self.focus_ring(cr, Rect(rect.0 - 4., rect.1 - 4., rect.2 + 8., rect.3 + 8.), 34.)?;
                }
            }
        } else {
            spotify_mark(cr, 24., 49., 22.)?;
            label(cr, "Spotify", (54., 60.), 33., 780, WHITE, Align::Left);
            cr.set_source_rgba(1., 1., 1., 0.4);
            cr.rectangle(178., 33., 1.5, 32.);
            cr.fill()?;
            let section = if self.playlist_index() < self.personal_count() {
                "Your playlists"
            } else {
                "Spotify picks"
            };
            label(cr, section, (201., 59.), 30., 460, WHITE, Align::Left);
        }
        label(
            cr,
            &format!("{}  /  {}", self.playlist_index() + 1, self.playlist_count()),
            (988., 57.),
            22.,
            490,
            MUTED,
            Align::Right,
        );
        let message = if matches!(lib.pending, Some(Job::Play { .. })) {
            Some("Starting playback…")
        } else {
            self.control_message.as_deref().or(lib.message)
        };
        if let Some(msg) = message {
            bounded_label(cr, msg, (WIDTH / 2., 104.), WIDTH, 21., 1);
        }
        cr.set_source_rgba(1., 1., 1., 0.27);
        cr.rectangle(0., 515., WIDTH, 1.3);
        cr.fill()?;
        self.paint_mini_player(cr)?;
        cr.restore()
    }

    fn paint_mini_player(&self, cr: &Context) -> Result<(), Error> {
        let source = self.services.media.as_ref();
        let stream = source.and_then(|m| m.stream.as_ref());
        let track = self.spotify_track();
        let playing = source.map_or_else(|| self.spotify_player.is_some_and(|p| p.playing), |m| m.playing);
        let accent = self.music_accent();
        let external = source.is_some_and(|m| !m.is_spotify());
        cr.save()?;
        rounded(cr, 2., 547., 87., 87., 8.);
        cr.clip();
        if let Some(image) = &self.album_cover {
            crate::home::image(cr, image, (2., 547., 87., 87.), true)?;
        } else {
            cr.set_source_rgba(accent.0, accent.1, accent.2, 0.17);
            cr.paint()?;
            if external {
                cr.set_source_rgb(accent.0, accent.1, accent.2);
                for (j, h) in [14., 32., 46., 24., 34.].into_iter().enumerate() {
                    rounded(cr, 20. + 11. * j as f64, 590. - h / 2., 7., h, 3.);
                }
                cr.fill()?;
            } else {
                spotify_mark(cr, 45., 590., 26.)?;
            }
        }
        cr.restore()?;
        let width = if self.transport_focused() { 229. } else { 279. };
        let (title, artist) = match source {
            Some(m) => (
                m.title.as_str(),
                if m.artist.is_empty() {
                    m.name()
                } else {
                    m.artist.as_str()
                },
            ),
            None => ("Spotify", if playing { "Playing" } else { "Choose a playlist" }),
        };
        short_label(cr, title, (111., 583.), width, 29., 680);
        ellipsized(cr, artist, (111., 617.), width, 22., 440, 0.8);
        for i in 0..=REPEAT {
            if matches!(i, SHUFFLE | REPEAT) && !self.transport_focused() {
                continue;
            }
            let rect = self.music_button(i);
            let x = rect.0 + rect.2 / 2.;
            let selected = self.control_row == i;
            let enabled = self.music_enabled(i);
            let active = track.is_some_and(|t| match i {
                SHUFFLE => t.shuffle == Some(true),
                REPEAT => matches!(t.repeat.as_deref(), Some("Track" | "Playlist")),
                _ => false,
            });
            let mut ink = if active { GREEN } else { WHITE };
            if selected || i == PLAY {
                let color = if selected { accent } else { WHITE };
                cr.set_source_rgba(color.0, color.1, color.2, if enabled { 1. } else { 0.28 });
                cr.arc(x, CY, if i == PLAY { 27. } else { 20. }, 0., TAU);
                cr.fill()?;
                ink = (0.035, 0.04, 0.07);
                if selected {
                    let r = if i == PLAY { 32. } else { 24. };
                    self.focus_ring(cr, Rect(x - r, CY - r, 2. * r, 2. * r), r)?;
                }
            }
            cr.save()?;
            cr.translate(x, CY);
            cr.set_source_rgba(ink.0, ink.1, ink.2, if enabled { 1. } else { 0.35 });
            if let Some(input) = stream {
                if i == PLAY {
                    tab_label(
                        cr,
                        if input.muted { "Unmute" } else { "Mute" },
                        (0., 0.),
                        12.,
                        650,
                        ink,
                    );
                } else {
                    tab_label(cr, if i == PREV { "−" } else { "+" }, (0., 0.), 34., 600, ink);
                }
            } else {
                let size = if matches!(i, SHUFFLE | REPEAT) { 0.37 } else { 0.48 };
                cr.scale(size, size);
                glyph(cr, i, playing)?;
            }
            cr.restore()?;
            if active {
                cr.set_source_rgb(GREEN.0, GREEN.1, GREEN.2);
                cr.arc(x, CY + 32., 3., 0., TAU);
                cr.fill()?;
            }
        }
        if let Some(input) = stream {
            self.paint_timeline(cr, f64::from(input.volume.min(100)) / 100., accent)?;
            label(
                cr,
                if input.muted { "Muted" } else { "App volume" },
                (LEFT, 619.),
                18.,
                500,
                MUTED,
                Align::Left,
            );
            label(
                cr,
                &format!("{}%", input.volume),
                (LEFT + SPAN, 619.),
                18.,
                500,
                MUTED,
                Align::Right,
            );
        } else if let Some(t) = track.filter(|t| t.duration > 0) {
            self.paint_timeline(
                cr,
                t.position as f64 / t.duration as f64,
                if self.control_row == SEEK { GREEN } else { WHITE },
            )?;
            label(cr, &clock(t.position), (LEFT, 619.), 18., 500, MUTED, Align::Left);
            label(
                cr,
                &clock(t.duration),
                (LEFT + SPAN, 619.),
                18.,
                500,
                MUTED,
                Align::Right,
            );
            if self.control_row == SEEK {
                tab_label(cr, "← 10 s →", (LEFT + SPAN / 2., 612.), 18., 550, WHITE);
            }
        } else if let Some(m) = source {
            cr.set_source_rgb(accent.0, accent.1, accent.2);
            for (i, h) in [10., 24., 18., 30., 13.].into_iter().enumerate() {
                rounded(cr, LEFT + 8. * i as f64, CY - h / 2., 5., h, 2.);
            }
            cr.fill()?;
            short_label(cr, m.name(), (LEFT + 54., CY + 8.), SPAN - 54., 23., 550);
        } else {
            label(
                cr,
                "↑  Spotify options",
                (LEFT + SPAN, CY + 7.),
                20.,
                480,
                MUTED,
                Align::Right,
            );
        }
        Ok(())
    }

    fn paint_timeline(&self, cr: &Context, pct: f64, c: (f64, f64, f64)) -> Result<(), Error> {
        let x = LEFT + SPAN * pct.clamp(0., 1.);
        cr.save()?;
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_width(if self.control_row == SEEK { 7. } else { 4. });
        cr.set_source_rgba(1., 1., 1., 0.25);
        cr.move_to(LEFT, BAR);
        cr.line_to(LEFT + SPAN, BAR);
        cr.stroke()?;
        cr.set_source_rgb(c.0, c.1, c.2);
        cr.move_to(LEFT, BAR);
        cr.line_to(x, BAR);
        cr.stroke()?;
        cr.arc(x, BAR, if self.control_row == SEEK { 9. } else { 5. }, 0., TAU);
        cr.fill()?;
        cr.restore()
    }
}
