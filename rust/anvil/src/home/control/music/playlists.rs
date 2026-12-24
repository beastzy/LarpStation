//! Playlist identity, navigation geometry and cover textures for Music.
use super::*;
use crate::home::{native::bounded_label, spotify_library::Request as Job};
use std::time::Instant;

pub(super) const FIRST: usize = 8;
const PICKS: [(&str, &str, &str); 5] = [
    ("Today’s Top Hits", "Pop", "37i9dQZF1DXcBWIGoYBM5M"),
    ("Deep Focus", "Instrumental", "37i9dQZF1DWZeKCadgRdKQ"),
    ("lofi chill", "Beats", "37i9dQZF1DWYoYGBbGKurt"),
    ("Heart Beats", "Electronic", "37i9dQZF1DWSRc3WJklgBs"),
    ("RapCaviar", "Hip-hop", "37i9dQZF1DX0XUsuxWHRQd"),
];

pub(super) const VISIBLE: usize = 4;
const COVERS: [&str; 6] = ["moon", "blue", "spin", "gold", "pulse", "sunset"];
const SECONDS: f64 = 0.235;

// Tile centers and extents are expressed in the draft's 1080p coordinates.
// Keep the last position when switching between the rail, header and player.
#[derive(Debug, Default)]
pub(in crate::home) struct MusicCarousel {
    index: usize,
    motion: Option<(Instant, Vec<(usize, Rect, f64)>)>,
    requested: Option<String>,
}

impl Home {
    pub(in crate::home) fn preview_playlists(&mut self) {
        self.services.playlists = [
            "Night Drive",
            "Deep Focus",
            "On Repeat",
            "Golden Hour",
            "After Hours",
            "Neon City",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, title)| crate::home::services::spotify::Playlist {
            title: title.into(),
            path: format!("/lists/preview{i}"),
        })
        .collect();
        self.music.requested = Some("/lists/preview0".into());
        self.album_cover = self.art(&self.asset("ui/music/sunset.jpg"));
    }

    pub(in crate::home) fn music_visible(&self) -> bool {
        self.control_panel == Some(Panel::Music) && !self.spotify_library.open()
    }

    pub(in crate::home::control) fn enter_music(&mut self) -> usize {
        self.music.motion = None;
        self.clamp_playlist();
        FIRST + self.music.index
    }

    pub(super) fn personal_count(&self) -> usize {
        if self.spotify_library.lists.rows.is_empty() {
            self.services.playlists.len()
        } else {
            self.spotify_library.lists.rows.len()
        }
    }

    pub(super) fn playlist_count(&self) -> usize {
        // Fill short libraries with clearly distinguished Spotify suggestions.
        self.personal_count().max(PICKS.len())
    }

    pub(super) fn playlist_index(&self) -> usize {
        self.music.index.min(self.playlist_count() - 1)
    }

    pub(super) fn clamp_playlist(&mut self) {
        if self.music.index >= self.playlist_count() {
            self.music.index = self.playlist_count() - 1;
            self.music.motion = None;
        }
    }

    pub(super) fn playlist_offset(&self) -> usize {
        self.playlist_index()
            .saturating_sub(1)
            .min(self.playlist_count() - VISIBLE)
    }

    pub(super) fn focus_playlist(&mut self, index: usize) {
        let index = index.min(self.playlist_count() - 1);
        if index != self.music.index && !self.reduced_motion {
            let now = Instant::now();
            self.music.motion = Some((now, self.playlist_rects(Some(now))));
        }
        self.music.index = index;
        self.control_row = FIRST + index;
    }

    pub(in crate::home) fn music_moving(&self, now: Instant) -> bool {
        self.music_visible()
            && !self.reduced_motion
            && self
                .music
                .motion
                .as_ref()
                .is_some_and(|(at, _)| now.saturating_duration_since(*at).as_secs_f64() < SECONDS)
    }

    fn target_rect(&self, index: usize) -> Rect {
        let current = self.playlist_index();
        let x = 2.
            + (index as f64 - self.playlist_offset() as f64) * 233.
            + if index > current { 85. } else { 0. };
        let w = if index == current { 294. } else { 209. };
        Rect(x, 286. - w / 2., w, w)
    }

    fn playlist_rects(&self, now: Option<Instant>) -> Vec<(usize, Rect, f64)> {
        let start = self.playlist_offset();
        let mut tiles: Vec<_> = (start..start + VISIBLE)
            .map(|i| (i, self.target_rect(i), 1.))
            .collect();
        let Some(now) = now.filter(|&now| self.music_moving(now)) else {
            return tiles;
        };
        let Some((at, previous)) = &self.music.motion else {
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
            if index < self.playlist_count() && (index + 1 == start || index == start + VISIBLE) {
                let end = self.target_rect(index).0;
                tiles.push((index, Rect(x + (end - x) * t, y, w, h), opacity * (1. - t)));
            }
        }
        tiles
    }

    pub(super) fn hit_playlist(&self, x: f64, y: f64) -> Option<usize> {
        self.playlist_rects(Some(Instant::now()))
            .into_iter()
            .take(VISIBLE)
            .find(|(_, Rect(a, b, w, h), alpha)| *alpha > 0.15 && Rect(*a, *b, *w, *h + 48.).contains(x, y))
            .map(|(i, _, _)| i)
    }

    pub(in crate::home) fn music_tiles(
        &self,
        layout: Layout,
        now: Option<Instant>,
    ) -> Vec<(usize, Rect, f64)> {
        let (ox, oy, s) = frame(layout, HEIGHT);
        self.playlist_rects(now)
            .into_iter()
            .map(|(i, Rect(x, y, w, _), alpha)| (i, Rect(ox + x * s, oy + y * s, w * s, w * s), alpha))
            .collect()
    }

    fn playlist(&self, i: usize) -> (&str, &str) {
        if let Some(row) = self.spotify_library.lists.rows.get(i) {
            (&row.title, &row.id)
        } else if i < self.personal_count() {
            let list = &self.services.playlists[i];
            (&list.title, &list.path)
        } else {
            let (name, _, id) = PICKS[i - self.personal_count()];
            (name, id)
        }
    }

    fn playing_playlist(&self, i: usize) -> bool {
        self.music.requested.as_deref() == Some(self.playlist(i).1)
            && self
                .services
                .media
                .as_ref()
                .is_some_and(|m| m.is_spotify() && m.playing)
    }

    pub(super) fn activate_playlist(&mut self, i: usize) -> HomeAction {
        if i >= self.playlist_count() {
            return HomeAction::None;
        }
        if self.playing_playlist(i) && self.music_enabled(PLAY) {
            self.send_service(Request::Spotify(Action::Toggle));
        } else {
            let id = self.playlist(i).1.to_owned();
            self.music.requested = Some(id.clone());
            let lib = &mut self.spotify_library;
            if i < lib.lists.rows.len() {
                lib.lists.focus = i + 1;
                lib.start(Job::Play { id, position: None });
            } else {
                let action = if i >= self.personal_count() {
                    Action::OpenPlaylist(format!("spotify:playlist:{id}"))
                } else if id.starts_with("spotify:playlist:") {
                    Action::OpenPlaylist(id)
                } else {
                    Action::Playlist(id)
                };
                self.send_service(Request::Spotify(action));
            }
        }
        self.changed();
        HomeAction::None
    }

    pub(in crate::home) fn music_tile_key(&self, i: usize) -> (String, bool, bool, bool) {
        (
            self.playlist(i).0.to_owned(),
            self.control_row == FIRST + i,
            self.playing_playlist(i),
            self.high_contrast,
        )
    }

    pub(in crate::home) fn paint_music_tile(&mut self, cr: &Context, i: usize) -> Result<(), Error> {
        let focused = self.control_row == FIRST + i;
        let name = COVERS[i % COVERS.len()];
        let art = self.art(&self.asset(&format!("ui/music/{name}.jpg")));
        cr.save()?;
        rounded(cr, 0., 0., 294., 294., 16.);
        cr.clip();
        if let Some(art) = art {
            crate::home::image(cr, &art, (0., 0., 294., 294.), true)?;
        } else {
            cr.set_source_rgb(0.11, 0.13, 0.17);
            cr.paint()?;
            spotify_mark(cr, 147., 147., 42.)?;
        }
        if !focused {
            cr.set_source_rgba(0.03, 0.05, 0.1, 0.17);
            cr.paint()?;
        }
        cr.restore()?;
        if focused {
            self.focus_ring(cr, Rect(-7., -7., 308., 308.), 22.)?;
            cr.arc(250., 250., 27., 0., TAU);
            cr.set_source_rgb(GREEN.0, GREEN.1, GREEN.2);
            cr.fill()?;
            cr.save()?;
            cr.translate(250., 250.);
            cr.scale(0.53, 0.53);
            cr.set_source_rgb(0.025, 0.075, 0.045);
            glyph(cr, PLAY, self.playing_playlist(i))?;
            cr.restore()?;
        }
        let title = self.playlist(i).0;
        // Labels scale with the cover so the title never crosses its neighbours.
        bounded_label(cr, title, (147., 331.), 312., if focused { 27. } else { 30. }, 1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn fast_reversal_reuses_visible_positions_and_reduced_motion_settles_at_once() {
        let mut home = Home::new_before_catalog();
        home.preview_music(false);
        home.reduced_motion = false;
        home.focus_playlist(1);
        home.music.motion = None;
        home.focus_playlist(2);
        let start = home.music.motion.as_ref().unwrap().0;
        home.music.motion.as_mut().unwrap().0 = start - Duration::from_millis(70);
        let forward = home.music.motion.clone();
        home.focus_playlist(1);
        let reverse = home.music.motion.as_ref().unwrap().0;
        let pose = home.playlist_rects(Some(reverse));
        home.music.motion = forward;
        home.music.index = 2;
        let previous = home.playlist_rects(Some(reverse));
        for (index, Rect(x, _, w, _), a) in previous {
            let (_, Rect(left, _, size, _), opacity) = pose.iter().find(|tile| tile.0 == index).unwrap();
            assert!((left - x).abs() < 0.001 && (size - w).abs() < 0.001);
            assert!((opacity - a).abs() < 0.001);
        }
        home.reduced_motion = true;
        home.focus_playlist(4);
        assert!(!home.music_moving(reverse));
        let final_pose = home.playlist_rects(Some(reverse));
        assert_eq!(final_pose.len(), VISIBLE);
        assert!(matches!(final_pose.last(), Some((4, Rect(_, _, 294., _), 1.))));
    }
}
