//! The right column stays navigable while the transport follows the active app.
use super::*;
use crate::home::{native::ellipsized, spotify_library::View};

pub(super) const FIRST: usize = 8;
const PICKS: [(&str, &str, &str); 5] = [
    ("Today’s Top Hits", "Pop", "37i9dQZF1DXcBWIGoYBM5M"),
    ("Deep Focus", "Instrumental", "37i9dQZF1DWZeKCadgRdKQ"),
    ("lofi chill", "Beats", "37i9dQZF1DWYoYGBbGKurt"),
    ("Heart Beats", "Electronic", "37i9dQZF1DWSRc3WJklgBs"),
    ("RapCaviar", "Hip-hop", "37i9dQZF1DX0XUsuxWHRQd"),
];

pub(super) fn row(i: usize) -> Rect {
    Rect(1538., 120. + 104. * i as f64, 590., 94.)
}

impl Home {
    pub(super) fn playlist_count(&self) -> usize {
        if !self.spotify_library.lists.rows.is_empty() {
            self.spotify_library.lists.rows.len()
        } else if !self.services.playlists.is_empty() {
            self.services.playlists.len()
        } else {
            PICKS.len()
        }
    }

    pub(super) fn activate_playlist(&mut self, i: usize) -> HomeAction {
        let lib = &mut self.spotify_library;
        if let Some(list) = lib.lists.rows.get(i) {
            if lib.pending.is_none() {
                let id = list.id.clone();
                lib.lists.focus = i + 1;
                lib.view = View::Lists;
                lib.load(id, 0);
            }
        } else if let Some(list) = self.services.playlists.get(i) {
            self.send_service(Request::Spotify(Action::Playlist(list.path.clone())));
        } else if let Some((_, _, id)) = PICKS.get(i) {
            let uri = if self.spotify_app().is_some() {
                format!("spotify:playlist:{id}")
            } else {
                format!("https://open.spotify.com/playlist/{id}")
            };
            return HomeAction::Command {
                program: "xdg-open".into(),
                arguments: vec![uri],
                hide_home: true,
            };
        }
        self.changed();
        HomeAction::None
    }

    pub(super) fn paint_playlists(&self, cr: &Context) -> Result<(), Error> {
        let personal = !self.spotify_library.lists.rows.is_empty() || !self.services.playlists.is_empty();
        cr.set_source_rgba(1., 1., 1., 0.12);
        cr.rectangle(1496., 48., 2., 574.);
        cr.fill()?;
        spotify_mark(cr, 1585., 76., 24.)?;
        label(
            cr,
            if personal {
                "Your playlists"
            } else {
                "Spotify picks"
            },
            (1630., 90.),
            40.,
            730,
            WHITE,
            Align::Left,
        );
        for (i, &(pick, genre, _)) in PICKS.iter().enumerate().take(self.playlist_count()) {
            let (title, sub) = if let Some(list) = self.spotify_library.lists.rows.get(i) {
                (list.title.as_str(), list.extra.as_str())
            } else if let Some(list) = self.services.playlists.get(i) {
                (list.title.as_str(), "Spotify")
            } else {
                (pick, genre)
            };
            let Rect(x, y, w, h) = row(i);
            let focused = self.control_row == FIRST + i;
            rounded(cr, x, y, w, h, 18.);
            if focused {
                cr.set_source_rgba(GREEN.0, GREEN.1, GREEN.2, 0.17);
            } else {
                cr.set_source_rgba(1., 1., 1., 0.043);
            }
            cr.fill()?;
            if focused {
                self.focus_ring(cr, row(i), 18.)?;
            }
            let (r, g, b) = [
                (0.99, 0.36, 0.52),
                (0.18, 0.75, 0.9),
                (0.64, 0.43, 1.),
                (1., 0.59, 0.17),
                (0.15, 0.85, 0.55),
            ][i];
            let grad = LinearGradient::new(x + 16., y + 10., x + 73., y + 85.);
            grad.add_color_stop_rgb(0., r, g, b);
            grad.add_color_stop_rgb(1., r * 0.28, g * 0.23, b * 0.49);
            rounded(cr, x + 13., y + 11., 72., 72., 11.);
            cr.set_source(&grad)?;
            cr.fill()?;
            cr.set_source_rgba(1., 1., 1., 0.94);
            for n in 0..5 {
                let v = 10. + ((n * 11 + i * 17) % 31) as f64;
                rounded(cr, x + 26. + 10. * n as f64, y + 47. - v / 2., 6., v, 3.);
            }
            cr.fill()?;
            short_label(cr, title, (x + 109., y + 42.), 410., 32., 680);
            ellipsized(cr, sub, (x + 109., y + 75.), 405., 26., 470, 0.7);
            cr.save()?;
            cr.translate(x + w - 40., y + 47.);
            cr.set_source_rgba(1., 1., 1., if focused { 1. } else { 0.6 });
            if personal {
                cr.move_to(-6., -10.);
                cr.line_to(4., 0.);
                cr.line_to(-6., 10.);
            } else {
                cr.move_to(-10., 10.);
                cr.line_to(9., -9.);
                cr.move_to(-8., -9.);
                cr.line_to(9., -9.);
                cr.line_to(9., 8.);
            }
            cr.set_line_width(3.5);
            cr.stroke()?;
            cr.restore()?;
        }
        Ok(())
    }
}
