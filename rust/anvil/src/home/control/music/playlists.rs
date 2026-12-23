//! Keep playback and playlists on the same narrow, controller-friendly panel.
use super::*;
use crate::home::{native::ellipsized, spotify_library::Request as Job};

pub(super) const FIRST: usize = 8;
const PICKS: [(&str, &str, &str); 5] = [
    ("Today’s Top Hits", "Pop", "37i9dQZF1DXcBWIGoYBM5M"),
    ("Deep Focus", "Instrumental", "37i9dQZF1DWZeKCadgRdKQ"),
    ("lofi chill", "Beats", "37i9dQZF1DWYoYGBbGKurt"),
    ("Heart Beats", "Electronic", "37i9dQZF1DWSRc3WJklgBs"),
    ("RapCaviar", "Hip-hop", "37i9dQZF1DX0XUsuxWHRQd"),
];

pub(super) const VISIBLE: usize = 5;

pub(super) fn row(i: usize) -> Rect {
    Rect(51., 734. + 77. * i as f64, WIDTH - 102., 70.)
}

impl Home {
    fn personal_count(&self) -> usize {
        if self.spotify_library.lists.rows.is_empty() {
            self.services.playlists.len()
        } else {
            self.spotify_library.lists.rows.len()
        }
    }

    pub(super) fn playlist_count(&self) -> usize {
        self.personal_count().max(VISIBLE)
    }

    pub(super) fn playlist_offset(&self) -> usize {
        self.control_row
            .saturating_sub(FIRST + VISIBLE - 1)
            .min(self.playlist_count() - VISIBLE)
    }

    pub(super) fn activate_playlist(&mut self, i: usize) -> HomeAction {
        let lib = &mut self.spotify_library;
        if let Some(list) = lib.lists.rows.get(i) {
            let id = list.id.clone();
            lib.lists.focus = i + 1;
            lib.start(Job::Play { id, position: None });
        } else {
            let action = if i < self.personal_count() {
                let path = self.services.playlists[i].path.clone();
                if path.starts_with("spotify:playlist:") {
                    Action::OpenPlaylist(path)
                } else {
                    Action::Playlist(path)
                }
            } else {
                let Some((_, _, id)) = PICKS.get(i - self.personal_count()) else {
                    return HomeAction::None;
                };
                Action::OpenPlaylist(format!("spotify:playlist:{id}"))
            };
            self.send_service(Request::Spotify(action));
        }
        self.changed();
        HomeAction::None
    }

    pub(super) fn paint_playlists(&self, cr: &Context) -> Result<(), Error> {
        let count = self.personal_count();
        let offset = self.playlist_offset();
        cr.set_source_rgba(1., 1., 1., 0.12);
        cr.rectangle(65., 646., WIDTH - 130., 2.);
        cr.fill()?;
        spotify_mark(cr, 90., 691., 22.)?;
        label(
            cr,
            if count == 0 { "Spotify picks" } else { "Playlists" },
            (130., 705.),
            39.,
            730,
            WHITE,
            Align::Left,
        );
        let lib = &self.spotify_library;
        let info = if matches!(lib.pending, Some(Job::Play { .. })) {
            "Starting playback…".to_owned()
        } else if let Some(msg) = lib.message {
            msg.to_owned()
        } else if count > VISIBLE {
            format!("{}–{} of {}", offset + 1, offset + VISIBLE, count)
        } else {
            String::new()
        };
        label(cr, &info, (WIDTH - 72., 703.), 27., 500, MUTED, Align::Right);
        for slot in 0..VISIBLE {
            let i = offset + slot;
            let (title, sub) = if let Some(list) = lib.lists.rows.get(i) {
                (list.title.as_str(), "Your library")
            } else if i < count {
                (self.services.playlists[i].title.as_str(), "Your library")
            } else {
                let (title, genre, _) = PICKS[i - count];
                (title, if count > 0 { "Spotify pick" } else { genre })
            };
            let Rect(x, y, w, h) = row(slot);
            let focused = self.control_row == FIRST + i;
            rounded(cr, x, y, w, h, 15.);
            if focused {
                cr.set_source_rgba(GREEN.0, GREEN.1, GREEN.2, 0.17);
            } else {
                cr.set_source_rgba(1., 1., 1., 0.043);
            }
            cr.fill()?;
            if focused {
                self.focus_ring(cr, row(slot), 15.)?;
            }
            let (r, g, b) = if i < count {
                GREEN
            } else {
                [
                    (0.99, 0.36, 0.52),
                    (0.18, 0.75, 0.9),
                    (0.64, 0.43, 1.),
                    (1., 0.59, 0.17),
                    (0.15, 0.85, 0.55),
                ][i - count]
            };
            let grad = LinearGradient::new(x + 15., y + 9., x + 64., y + 61.);
            grad.add_color_stop_rgb(0., r, g, b);
            grad.add_color_stop_rgb(1., r * 0.28, g * 0.23, b * 0.49);
            rounded(cr, x + 15., y + 9., 52., 52., 8.);
            cr.set_source(&grad)?;
            cr.fill()?;
            cr.set_source_rgba(1., 1., 1., 0.94);
            for n in 0..5 {
                let v = 8. + ((n * 11 + (i % 23) * 17) % 24) as f64;
                rounded(cr, x + 25. + 7. * n as f64, y + 35. - v / 2., 4., v, 2.);
            }
            cr.fill()?;
            ellipsized(cr, title, (x + 91., y + 46.), 938., 33., 680, 1.);
            label(
                cr,
                sub,
                (x + w - 94., y + 45.),
                28.,
                500,
                if i < count { GREEN } else { MUTED },
                Align::Right,
            );
            cr.set_source_rgba(1., 1., 1., if focused { 1. } else { 0.66 });
            cr.move_to(x + w - 53., y + 22.);
            cr.rel_line_to(21., 13.);
            cr.rel_line_to(-21., 13.);
            cr.close_path();
            cr.fill()?;
        }
        Ok(())
    }
}
