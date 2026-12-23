//! Controller and pointer share a single layout in panel coordinates.
mod library;
use super::{Home, HomeAction, Keysym, Layout, Panel, Rect, Request, DESIGN_WIDTH};
use crate::home::{
    native::{label, short_label, tab_label, Align},
    rounded,
    services::spotify::{Action, Track},
};
use cairo::{Context, Error, LinearGradient};
use std::f64::consts::{PI, TAU};

const WIDTH: f64 = 1500.;
const HEIGHT: f64 = 670.;
const GREEN: (f64, f64, f64) = (0.118, 0.843, 0.376);
const WHITE: (f64, f64, f64) = (1., 1., 1.);
const MUTED: (f64, f64, f64) = (0.74, 0.76, 0.75);
const SHUFFLE: usize = 0;
const PREV: usize = 1;
const PLAY: usize = 2;
const NEXT: usize = 3;
const REPEAT: usize = 4;
const SEEK: usize = 5;
const PRIMARY: usize = 6;
const SECONDARY: usize = 7;
const MID: f64 = 996.;
const CY: f64 = 514.;
const BAR: f64 = 349.;
const LEFT: f64 = 574.;
const SPAN: f64 = 844.;

fn frame(layout: Layout) -> (f64, f64, f64) {
    let scale = layout.y(1.).min(1.);
    (
        (DESIGN_WIDTH - WIDTH * scale) / 2.,
        layout.y(1544.) - HEIGHT * scale,
        scale,
    )
}

fn clock(t: u64) -> String {
    format!("{}:{:02}", t / 60, t % 60)
}

impl Home {
    pub(in crate::home) fn preview_music(&mut self, active: bool) {
        if active {
            self.services.media = Some(crate::home::services::Media {
                player: "spotify".into(),
                artist: "LarpStation".into(),
                title: "Midnight Drive".into(),
                playing: true,
                spotify: Some(Track {
                    duration: 248,
                    position: 103,
                    seek: true,
                    previous: true,
                    next: true,
                    toggle: true,
                    shuffle: Some(true),
                    repeat: Some("None".into()),
                    ..Default::default()
                }),
                ..Default::default()
            });
        }
        self.return_to_music();
    }

    pub(in crate::home) fn return_to_music(&mut self) {
        self.control = self
            .dock
            .iter()
            .position(|&i| i == super::Control::Music)
            .unwrap_or(self.control);
        self.open_panel(Panel::Music);
    }

    fn spotify_app(&self) -> Option<&str> {
        self.apps
            .iter()
            .find(|app| {
                matches!(
                    app.id.to_ascii_lowercase().as_str(),
                    "spotify.desktop"
                        | "com.spotify.client.desktop"
                        | "spotify_spotify.desktop"
                        | "spotify-client.desktop"
                )
            })
            .map(|app| app.id.as_str())
    }

    fn spotify_destination(&self) -> &'static str {
        if self.spotify_app().is_some() {
            "Open Spotify"
        } else {
            "Web player"
        }
    }

    // Use the regular app launcher so a running desktop client is focused.
    // Neither path needs a Web API app or collects credentials in the shell.
    fn open_spotify(&mut self) -> HomeAction {
        self.spotify_library.view = crate::home::spotify_library::View::Player;
        self.control_row = self.first_music_button();
        if let Some(id) = self.spotify_app() {
            return HomeAction::LaunchApp(id.to_owned());
        }
        HomeAction::Command {
            program: "xdg-open".into(),
            arguments: vec!["https://open.spotify.com/".into()],
            hide_home: true,
        }
    }

    fn spotify_track(&self) -> Option<&Track> {
        self.services.media.as_ref()?.spotify.as_ref()
    }

    fn music_button(&self, index: usize) -> Rect {
        let empty = self.services.media.is_none();
        if empty && self.music_enabled(PLAY) {
            match index {
                PLAY => return Rect(LEFT, 441., 190., 94.),
                PRIMARY => return Rect(794., 441., 323., 94.),
                SECONDARY => return Rect(1147., 441., 289., 94.),
                _ => (),
            }
        }
        match index {
            PRIMARY if empty => Rect(574., 441., 453., 94.),
            SECONDARY if empty => Rect(1060., 441., 348., 94.),
            PRIMARY => Rect(688., 43., 375., 78.),
            SECONDARY => Rect(1100., 43., 336., 78.),
            SEEK => Rect(LEFT - 12., BAR - 34., SPAN + 24., 68.),
            _ => Rect(MID + (index as f64 - 2.) * 162. - 64., CY - 64., 128., 128.),
        }
    }

    fn music_enabled(&self, index: usize) -> bool {
        if matches!(index, PRIMARY | SECONDARY) {
            return true;
        }
        if self.services.media.is_none() {
            return index == PLAY && self.spotify_player.is_some_and(|p| p.can_toggle);
        }
        let Some(track) = self.spotify_track() else {
            return matches!(index, PREV | PLAY | NEXT);
        };
        match index {
            SHUFFLE => track.shuffle.is_some(),
            PREV => track.previous,
            PLAY => track.toggle,
            NEXT => track.next,
            REPEAT => track.repeat.is_some(),
            SEEK => track.seek,
            _ => false,
        }
    }

    pub(super) fn first_music_button(&self) -> usize {
        [PLAY, NEXT, PREV, SHUFFLE, REPEAT, SEEK]
            .into_iter()
            .find(|&i| self.music_enabled(i))
            .unwrap_or(PRIMARY)
    }

    pub(in crate::home) fn refresh_music_focus(&mut self, arrived: bool) {
        if self.control_panel == Some(Panel::Music) && (arrived || !self.music_enabled(self.control_row)) {
            self.control_row = self.first_music_button();
        }
    }

    pub(super) fn music_top(layout: Layout) -> f64 {
        frame(layout).1 - 3.
    }

    pub(super) fn click_music(&mut self, layout: Layout, x: f64, y: f64) -> HomeAction {
        let (ox, oy, scale) = frame(layout);
        let (x, y) = ((x - ox) / scale, (y - oy) / scale);
        if !Rect(0., 0., WIDTH, HEIGHT).contains(x, y) {
            return self.press_panel(Keysym::Escape);
        }
        if self.spotify_library.open() {
            return self.click_library_panel(x, y);
        }
        for i in 0..=SECONDARY {
            if self.music_enabled(i) && self.music_button(i).contains(x, y) {
                self.control_row = i;
                self.control_message = None;
                self.changed();
                if i == SEEK {
                    self.seek_music(((x - LEFT) / SPAN).clamp(0., 1.));
                    return HomeAction::None;
                }
                return self.press_music(Keysym::Return);
            }
        }
        HomeAction::None
    }

    fn seek_music(&mut self, fraction: f64) {
        let Some(t) = self
            .services
            .media
            .as_mut()
            .and_then(|m| m.spotify.as_mut())
            .filter(|t| t.seek)
        else {
            return;
        };
        // Repeated D-pad presses must accumulate before the first D-Bus reply.
        let second = (fraction * t.duration as f64).round() as u64;
        t.position = second.min(t.duration.saturating_sub(1));
        let action = Action::Seek(t.id.clone(), t.position);
        self.send_service(Request::Spotify(action));
    }

    pub(super) fn press_music(&mut self, sym: Keysym) -> HomeAction {
        if self.spotify_library.open() {
            return self.press_library_panel(sym);
        }
        let index = self.control_row;
        self.control_message = None;
        match sym {
            Keysym::Right if index == PLAY && self.services.media.is_none() => self.control_row = PRIMARY,
            Keysym::Left if index == PRIMARY && self.services.media.is_none() && self.music_enabled(PLAY) => {
                self.control_row = PLAY
            }
            Keysym::Right if index == PRIMARY => self.control_row = SECONDARY,
            Keysym::Left if index == SECONDARY => self.control_row = PRIMARY,
            Keysym::Return | Keysym::KP_Enter | Keysym::space if index >= PRIMARY => {
                match (index, self.spotify_library.configured()) {
                    (PRIMARY, true) => self.spotify_library.enter(),
                    (SECONDARY, false) => self.spotify_library.advanced(),
                    _ => return self.open_spotify(),
                }
            }
            Keysym::Up if index < SEEK && self.music_enabled(SEEK) => self.control_row = SEEK,
            Keysym::Up => self.control_row = PRIMARY,
            Keysym::Down if index == PRIMARY && self.music_enabled(SEEK) => self.control_row = SEEK,
            Keysym::Down if index >= SEEK => self.control_row = self.first_music_button(),
            Keysym::Left | Keysym::Right if index == SEEK => {
                if let Some(t) = self.spotify_track().filter(|t| t.seek) {
                    let to = if sym == Keysym::Left {
                        t.position.saturating_sub(10)
                    } else {
                        t.position + 10
                    };
                    self.seek_music(to as f64 / t.duration as f64);
                }
            }
            Keysym::Left | Keysym::Right if index < SEEK => {
                let next = if sym == Keysym::Left {
                    (0..index).rev().find(|&i| self.music_enabled(i))
                } else {
                    (index + 1..=REPEAT).find(|&i| self.music_enabled(i))
                };
                if let Some(i) = next {
                    self.control_row = i;
                }
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space if index == SEEK => {
                self.control_row = self.first_music_button();
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space if self.music_enabled(index) => {
                if let Some(t) = self.spotify_track() {
                    let action = match index {
                        SHUFFLE => Action::Shuffle(t.shuffle != Some(true)),
                        PREV => Action::Previous,
                        PLAY => Action::Toggle,
                        NEXT => Action::Next,
                        REPEAT => Action::Repeat(
                            match t.repeat.as_deref() {
                                Some("None") => "Playlist",
                                Some("Playlist") => "Track",
                                _ => "None",
                            }
                            .into(),
                        ),
                        _ => return HomeAction::None,
                    };
                    self.send_service(Request::Spotify(action));
                } else if self.services.media.is_none() && index == PLAY {
                    self.send_service(Request::Spotify(Action::Toggle));
                } else if let Some(track) = &self.services.media {
                    let action = ["previous", "play-pause", "next"][index - 1];
                    self.send_service(Request::Transport(track.player.clone(), action));
                }
            }
            _ => return HomeAction::None,
        }
        self.changed();
        HomeAction::None
    }

    // Missing metadata never indicates that Spotify needs a login. Only
    // the optional Web API connection has an authorization state of its own.
    fn music_idle_text(&self) -> (&'static str, &'static str, &'static str) {
        match self.spotify_player {
            Some(player) if player.playing => (
                "Playing on Spotify",
                "Track details aren’t available yet.",
                "Open Spotify to see what’s playing.",
            ),
            Some(player) if player.can_toggle => (
                "Spotify is open",
                "Press Play to start listening,",
                "or choose a playlist in Spotify.",
            ),
            Some(_) => (
                "Spotify is open",
                "Choose a track in Spotify.",
                "Playback controls will appear here.",
            ),
            None if self.spotify_library.configured() => (
                "Listen on Spotify",
                "Browse playlists here or open Spotify",
                "to choose what to play.",
            ),
            None if self.spotify_app().is_some() => (
                "Listen on Spotify",
                "Pick a song or playlist in Spotify.",
                "Press Guide to control playback here.",
            ),
            None => (
                "Listen on Spotify",
                "Browse your playlists and play music",
                "in the Spotify web player.",
            ),
        }
    }

    pub(super) fn paint_music(&self, cr: &Context, layout: Layout) -> Result<(), Error> {
        let (x, y, scale) = frame(layout);
        cr.save()?;
        cr.translate(x, y);
        cr.scale(scale, scale);
        let media = self.services.media.as_ref();
        let track = self.spotify_track();
        let branded = self.spotify_library.open() || track.is_some() || media.is_none();
        let gradient = LinearGradient::new(0., 0., WIDTH * 0.24, HEIGHT);
        if branded {
            gradient.add_color_stop_rgb(0., 0.08, 0.265, 0.178);
        } else {
            gradient.add_color_stop_rgb(0., 0.18, 0.21, 0.28);
        }
        gradient.add_color_stop_rgb(0.9, 0.067, 0.068, 0.068);
        rounded(cr, 0., 0., WIDTH, HEIGHT, 40.);
        cr.set_source(&gradient)?;
        cr.fill_preserve()?;
        cr.set_source_rgba(1., 1., 1., 0.12);
        cr.set_line_width(2.);
        cr.stroke()?;
        if branded {
            spotify_mark(cr, 95., 82., 35.)?;
            label(cr, "Spotify", (143., 100.), 52., 800, WHITE, Align::Left);
        } else {
            label(cr, "Music", (68., 100.), 52., 800, WHITE, Align::Left);
        }
        if self.spotify_library.open() {
            self.paint_library_panel(cr)?;
            return cr.restore();
        }
        let configured = self.spotify_library.configured();
        let (primary, secondary) = if configured {
            ("Your Library", self.spotify_destination())
        } else {
            (self.spotify_destination(), "Advanced")
        };
        self.music_pill(
            cr,
            self.music_button(PRIMARY),
            primary,
            self.control_row == PRIMARY,
        )?;
        self.music_pill(
            cr,
            self.music_button(SECONDARY),
            secondary,
            self.control_row == SECONDARY,
        )?;
        cr.save()?;
        rounded(cr, 65., 168., 440., 440., 20.);
        cr.clip();
        if let Some(cover) = &self.album_cover {
            crate::home::image(cr, cover, (65., 168., 440., 440.), true)?;
        } else {
            record(cr, branded)?;
        }
        cr.restore()?;
        if let Some(m) = media {
            let status = if m.playing { "NOW PLAYING" } else { "PAUSED" };
            label(
                cr,
                status,
                (LEFT, 186.),
                28.,
                700,
                if branded { GREEN } else { MUTED },
                Align::Left,
            );
            short_label(cr, &m.title, (LEFT, 254.), SPAN, 56., 750);
            crate::home::native::ellipsized(cr, &m.artist, (LEFT, 307.), SPAN, 38., 450, 0.76);
            if let Some(t) = track.filter(|t| t.duration > 0) {
                let amount = SPAN * t.position as f64 / t.duration as f64;
                let scrub = self.control_row == SEEK;
                cr.set_line_cap(cairo::LineCap::Round);
                cr.set_line_width(if scrub { 12. } else { 8. });
                cr.set_source_rgba(1., 1., 1., 0.20);
                cr.move_to(LEFT, BAR);
                cr.rel_line_to(SPAN, 0.);
                cr.stroke()?;
                cr.set_source_rgb(GREEN.0, GREEN.1, GREEN.2);
                cr.move_to(LEFT, BAR);
                cr.rel_line_to(amount, 0.);
                cr.stroke()?;
                if scrub {
                    cr.arc(LEFT + amount, BAR, 15., 0., TAU);
                    cr.set_source_rgb(1., 1., 1.);
                    cr.fill()?;
                    tab_label(cr, "←  10 seconds  →", (MID, 393.), 28., 600, WHITE);
                }
                label(cr, &clock(t.position), (LEFT, 403.), 29., 500, MUTED, Align::Left);
                label(
                    cr,
                    &clock(t.duration),
                    (LEFT + SPAN, 403.),
                    29.,
                    500,
                    MUTED,
                    Align::Right,
                );
            }
            for i in 0..=REPEAT {
                if !branded && matches!(i, SHUFFLE | REPEAT) {
                    continue;
                }
                let cx = MID + (i as f64 - 2.) * 162.;
                let selected = i == self.control_row;
                let active = track.is_some_and(|t| match i {
                    SHUFFLE => t.shuffle == Some(true),
                    REPEAT => matches!(t.repeat.as_deref(), Some("Track" | "Playlist")),
                    _ => false,
                });
                let enabled = self.music_enabled(i);
                let ink = if !enabled {
                    (0.35, 0.35, 0.35)
                } else if selected || i == PLAY {
                    let fill = if selected { GREEN } else { WHITE };
                    cr.set_source_rgb(fill.0, fill.1, fill.2);
                    cr.arc(cx, CY, if i == PLAY { 59. } else { 51. }, 0., TAU);
                    cr.fill()?;
                    (0., 0., 0.)
                } else if active {
                    GREEN
                } else {
                    WHITE
                };
                if selected {
                    let r = if i == PLAY { 68. } else { 60. };
                    self.focus_ring(cr, Rect(cx - r, CY - r, r * 2., r * 2.), r)?;
                }
                cr.save()?;
                cr.translate(cx, CY);
                cr.set_source_rgb(ink.0, ink.1, ink.2);
                glyph(cr, i, m.playing)?;
                cr.restore()?;
                if active {
                    cr.set_source_rgb(GREEN.0, GREEN.1, GREEN.2);
                    cr.arc(cx, CY + 74., 5., 0., TAU);
                    cr.fill()?;
                }
            }
            let hint = match self.control_row {
                SHUFFLE => {
                    if track.is_some_and(|t| t.shuffle == Some(true)) {
                        "Shuffle on"
                    } else {
                        "Shuffle off"
                    }
                }
                PREV => "Previous track",
                PLAY => {
                    if m.playing {
                        "Pause"
                    } else {
                        "Play"
                    }
                }
                NEXT => "Next track",
                REPEAT => match track.and_then(|t| t.repeat.as_deref()) {
                    Some("Playlist") => "Repeat all",
                    Some("Track") => "Repeat one",
                    _ => "Repeat off",
                },
                _ => "",
            };
            tab_label(
                cr,
                self.control_message.as_deref().unwrap_or(hint),
                (MID, 620.),
                31.,
                550,
                WHITE,
            );
        } else {
            let (title, first, second) = self.music_idle_text();
            label(cr, title, (LEFT, 258.), 64., 750, WHITE, Align::Left);
            label(cr, first, (LEFT, 330.), 37., 450, MUTED, Align::Left);
            label(cr, second, (LEFT, 380.), 37., 450, MUTED, Align::Left);
            if self.music_enabled(PLAY) {
                let text = if self.spotify_player.is_some_and(|p| p.playing) {
                    "Pause"
                } else {
                    "Play"
                };
                self.music_pill(cr, self.music_button(PLAY), text, self.control_row == PLAY)?;
            }
            if let Some(error) = &self.control_message {
                crate::home::native::ellipsized(cr, error, (LEFT, 605.), SPAN, 31., 550, 1.);
            }
        }
        cr.restore()
    }
}

fn spotify_mark(cr: &Context, x: f64, y: f64, r: f64) -> Result<(), Error> {
    cr.save()?;
    cr.translate(x, y);
    cr.scale(r, r);
    cr.arc(0., 0., 1., 0., TAU);
    cr.set_source_rgb(GREEN.0, GREEN.1, GREEN.2);
    cr.fill()?;
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_source_rgb(0.02, 0.055, 0.035);
    for (width, offset, size) in [(0.68, -0.34, 0.18), (0.57, -0.02, 0.15), (0.47, 0.28, 0.13)] {
        cr.set_line_width(size);
        cr.move_to(-width, offset);
        cr.curve_to(
            -0.2,
            offset - 0.15,
            0.28,
            offset - 0.1,
            width - 0.05,
            offset + 0.13,
        );
        cr.stroke()?;
    }
    cr.restore()
}

fn record(cr: &Context, branded: bool) -> Result<(), Error> {
    cr.save()?;
    cr.translate(285., 388.);
    let g = LinearGradient::new(-220., -220., 180., 220.);
    if branded {
        g.add_color_stop_rgb(0., 0.12, 0.86, 0.4);
    } else {
        g.add_color_stop_rgb(0., 0.32, 0.4, 0.76);
    }
    g.add_color_stop_rgb(1., 0.03, 0.09, 0.10);
    cr.set_source(&g)?;
    cr.paint()?;
    cr.arc(0., 0., 183., 0., TAU);
    cr.set_source_rgb(0.065, 0.067, 0.068);
    cr.fill()?;
    cr.set_line_width(2.);
    for i in 0..17 {
        cr.arc(0., 0., 71. + 6.5 * i as f64, 0., TAU);
        cr.set_source_rgba(1., 1., 1., 0.085);
        cr.stroke()?;
    }
    for a in [0.67, PI + 0.67] {
        cr.move_to(0., 0.);
        cr.arc(0., 0., 183., a, a + 0.55);
        cr.close_path();
        cr.set_source_rgba(1., 1., 1., 0.055);
        cr.fill()?;
    }
    cr.set_source(&g)?;
    cr.arc(0., 0., 63., 0., TAU);
    cr.fill()?;
    cr.arc(0., 0., 12., 0., TAU);
    cr.set_source_rgb(0.04, 0.04, 0.04);
    cr.fill()?;
    cr.restore()
}

fn glyph(cr: &Context, i: usize, playing: bool) -> Result<(), Error> {
    cr.set_line_width(5.);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    match i {
        PLAY if playing => {
            for x in [-18., 5.] {
                rounded(cr, x, -22., 13., 44., 3.);
            }
            cr.fill()
        }
        PLAY | PREV | NEXT => {
            if i == PREV {
                cr.scale(-1., 1.);
            }
            if i != PLAY {
                cr.scale(0.85, 0.85);
                cr.translate(-5., 0.);
                rounded(cr, 22., -25., 8., 50., 2.);
            }
            cr.move_to(-15., -26.);
            cr.line_to(26., 0.);
            cr.line_to(-15., 26.);
            cr.close_path();
            cr.fill()
        }
        SHUFFLE => {
            cr.move_to(-26., -16.);
            cr.curve_to(0., -16., 0., 16., 22., 16.);
            cr.move_to(-26., 16.);
            cr.curve_to(-5., 16., 0., -16., 22., -16.);
            for y in [-16., 16.] {
                cr.move_to(16., y - 9.);
                cr.line_to(26., y);
                cr.line_to(16., y + 9.);
            }
            cr.stroke()
        }
        _ => {
            for _ in 0..2 {
                cr.move_to(-26., 6.);
                cr.line_to(-26., -6.);
                cr.curve_to(-26., -14., -22., -18., -14., -18.);
                cr.line_to(17., -18.);
                cr.move_to(8., -27.);
                cr.line_to(18., -18.);
                cr.line_to(8., -9.);
                cr.stroke()?;
                cr.rotate(PI);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn controller_navigates_transport_seek_and_back() {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.swap_confirm = false;
        home.toggle_control();
        home.preview_music(true);
        let (tx, rx) = mpsc::channel();
        home.service_requests = Some(tx);
        assert_eq!(home.control_row, PLAY);
        home.press_gamepad(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Request::Spotify(Action::Toggle))));
        home.press_gamepad(Keysym::Right);
        home.press_gamepad(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Request::Spotify(Action::Next))));
        home.press_gamepad(Keysym::Up);
        home.press_gamepad(Keysym::Left);
        assert!(matches!(rx.try_recv(), Ok(Request::Spotify(Action::Seek(_, 93)))));
        home.press_gamepad(Keysym::Left);
        assert!(matches!(rx.try_recv(), Ok(Request::Spotify(Action::Seek(_, 83)))));
        assert_eq!(home.live_second(), 83);
        home.press_gamepad(Keysym::Up);
        assert_eq!(home.control_row, PRIMARY);
        home.press_gamepad(Keysym::Down);
        home.press_gamepad(Keysym::Down);
        assert_eq!(home.control_row, PLAY);
        home.press_gamepad(Keysym::Escape);
        assert!(home.control_panel.is_none());
        assert!(home.control_open());
    }

    #[test]
    fn fallback_player_keeps_its_own_transport_and_skip_order() {
        let mut home = Home::new_before_catalog();
        home.services.media = Some(crate::home::services::Media {
            player: "browser".into(),
            ..Default::default()
        });
        let (tx, rx) = mpsc::channel();
        home.service_requests = Some(tx);
        home.open_panel(Panel::Music);
        home.press_music(Keysym::Left);
        home.press_music(Keysym::Left);
        home.press_music(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Request::Transport(id,"previous")) if id == "browser"));
        home.press_music(Keysym::Up);
        assert_eq!(home.control_row, PRIMARY);
    }

    #[test]
    fn music_idle_launches_the_discovered_desktop_entry() {
        let mut home = Home::new_before_catalog();
        let mut app = home.welcome_tile.clone();
        app.id = "com.spotify.Client.desktop".into();
        home.apps = vec![app];
        home.preview_music(false);
        assert_eq!(home.control_row, PRIMARY);
        assert!(matches!(home.press_music(Keysym::Return),
            HomeAction::LaunchApp(id) if id == "com.spotify.Client.desktop"));
    }

    #[test]
    fn idle_spotify_can_play_without_a_track_and_recovers_when_it_closes() {
        use crate::home::services::spotify::Player;
        let mut home = Home::new_before_catalog();
        let (tx, rx) = mpsc::channel();
        home.service_requests = Some(tx);
        home.spotify_player = Some(Player {
            playing: false,
            can_toggle: true,
        });
        home.preview_music(false);
        assert_eq!(home.music_idle_text().0, "Spotify is open");
        assert_eq!(home.control_row, PLAY);
        home.press_music(Keysym::Right);
        assert_eq!(home.control_row, PRIMARY);
        home.press_music(Keysym::Left);
        home.press_music(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Request::Spotify(Action::Toggle))));
        home.spotify_player = None;
        home.refresh_music_focus(false);
        assert_eq!(home.control_row, PRIMARY);
        assert!(!home.music_enabled(PLAY));
        assert_eq!(home.music_idle_text().0, "Listen on Spotify");
    }

    #[test]
    fn pointer_uses_scaled_track_and_skips_unsupported_controls() {
        let mut home = Home::new_before_catalog();
        home.preview_music(true);
        let (tx, rx) = mpsc::channel();
        home.service_requests = Some(tx);
        let layout = Layout { height: 1500. };
        let (x, y, s) = frame(layout);
        home.click_music(layout, x + s * MID, y + s * BAR);
        assert!(matches!(
            rx.try_recv(),
            Ok(Request::Spotify(Action::Seek(_, 124)))
        ));
        let track = home.services.media.as_mut().unwrap().spotify.as_mut().unwrap();
        track.seek = false;
        track.next = false;
        home.refresh_music_focus(false);
        assert_eq!(home.control_row, PLAY);
        home.press_music(Keysym::Right);
        assert_eq!(home.control_row, REPEAT);
        home.press_music(Keysym::Up);
        assert_eq!(home.control_row, PRIMARY);
    }
}
