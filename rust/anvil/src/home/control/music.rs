//! Controller and pointer share a single layout in panel coordinates.
mod library;
mod player;
mod playlists;
use super::{Home, HomeAction, Keysym, Layout, Panel, Rect, Request, DESIGN_WIDTH};
use crate::home::{
    native::{label, short_label, tab_label, Align},
    rounded,
    services::spotify::{Action, Track},
};
use cairo::{Context, Error, LinearGradient};
pub(in crate::home) use playlists::MusicCarousel;
use playlists::FIRST;
use std::f64::consts::{PI, TAU};

const MUSIC_SCALE: f64 = 0.85;
const WIDTH: f64 = 996.;
const HEIGHT: f64 = 648.;
const LIBRARY_HEIGHT: f64 = 670.;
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
const MID: f64 = 508.;
const CY: f64 = 588.;
const BAR: f64 = 586.;
const LEFT: f64 = 645.;
const SPAN: f64 = 343.;

fn frame(layout: Layout, height: f64) -> (f64, f64, f64) {
    let (width, scale) = if height == LIBRARY_HEIGHT {
        (1500., layout.y(1.).min(1.) * 0.95)
    } else {
        (WIDTH, (layout.height / 1080.).min(1.5))
    };
    // Keep the player anchored above the dock and hit testing in sync.
    let scale = scale * MUSIC_SCALE;
    (
        (DESIGN_WIDTH - width * scale) / 2.,
        layout.y(1544.) - height * scale,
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
                artist: "Satellite Club".into(),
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

    pub(in crate::home) fn start_spotify_minimized(&mut self) -> HomeAction {
        let Some(app) = self.spotify_app() else {
            self.send_service(Request::CancelPlaylist);
            self.control_error("Use Spotify desktop or connect Your Library to play here.");
            return HomeAction::None;
        };
        let launch = match app.to_ascii_lowercase().as_str() {
            "com.spotify.client.desktop" => {
                HomeAction::run("flatpak", &["run", "com.spotify.Client", "--minimized"])
            }
            "spotify_spotify.desktop" => HomeAction::run("snap", &["run", "spotify", "--minimized"]),
            _ => HomeAction::run("spotify", &["--minimized"]),
        };
        if self.control_panel == Some(Panel::Music) {
            self.control_message = Some("Starting Spotify…".into());
            self.changed();
        }
        launch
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

    pub(super) fn music_accent(&self) -> (f64, f64, f64) {
        let Some(source) = self
            .services
            .media
            .as_ref()
            .filter(|m| !m.is_spotify() && !self.spotify_library.open())
        else {
            return GREEN;
        };
        let color = source
            .accent
            .unwrap_or_else(|| match source.name().to_ascii_lowercase().as_str() {
                "firefox" | "vlc" | "brave" => [255, 121, 43],
                "youtube" | "youtube music" | "red" => [255, 54, 67],
                "discord" => [113, 122, 255],
                "zen" => [201, 164, 138],
                "mpv" => [186, 99, 229],
                "chrome" | "chromium" => [71, 156, 255],
                _ => [105, 175, 239],
            });
        let [r, g, b] = color.map(|c| f64::from(c) / 255.);
        let light = 0.299 * r + 0.587 * g + 0.114 * b;
        let mix = ((0.54 - light) / (1.001 - light)).clamp(0., 1.);
        let lift = |x| x + (1. - x) * mix;
        (lift(r), lift(g), lift(b))
    }

    fn panel_height(&self) -> f64 {
        if self.spotify_library.open() {
            LIBRARY_HEIGHT
        } else {
            HEIGHT
        }
    }

    fn music_button(&self, index: usize) -> Rect {
        match index {
            PRIMARY => Rect(0., 19., 176., 60.),
            SECONDARY => Rect(190., 19., 206., 60.),
            SEEK => Rect(LEFT - 10., BAR - 29., SPAN + 18., 75.),
            _ => {
                let step = if self.transport_focused() { 52. } else { 64. };
                Rect(
                    MID + (index as f64 - PLAY as f64) * step - step / 2.,
                    CY - 34.,
                    step,
                    68.,
                )
            }
        }
    }

    fn transport_focused(&self) -> bool {
        self.control_row <= SEEK && self.spotify_track().is_some()
    }

    fn music_enabled(&self, index: usize) -> bool {
        if index >= FIRST {
            return index - FIRST < self.playlist_count();
        }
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
            .unwrap_or_else(|| FIRST + self.playlist_index())
    }

    pub(in crate::home) fn refresh_music_focus(&mut self, arrived: bool) {
        if self.control_panel != Some(Panel::Music) {
            return;
        }
        self.clamp_playlist();
        if self.control_row >= FIRST {
            self.control_row = FIRST + self.playlist_index();
        } else if (arrived && self.control_row < PRIMARY) || !self.music_enabled(self.control_row) {
            self.control_row = self.first_music_button();
        }
    }

    pub(super) fn music_top(&self, layout: Layout) -> f64 {
        frame(layout, self.panel_height()).1 - 3.
    }

    pub(super) fn click_music(&mut self, layout: Layout, x: f64, y: f64) -> HomeAction {
        let (ox, oy, scale) = frame(layout, self.panel_height());
        let (x, y) = ((x - ox) / scale, (y - oy) / scale);
        if self.spotify_library.open() {
            if !Rect(0., 0., 1500., LIBRARY_HEIGHT).contains(x, y) {
                return self.press_panel(Keysym::Escape);
            }
            return self.click_library_panel(x, y);
        }
        if let Some(i) = self.hit_playlist(x, y) {
            self.focus_playlist(i);
            self.control_message = None;
            return self.activate_playlist(i);
        }
        if !Rect(-12., 0., WIDTH + 24., HEIGHT).contains(x, y) {
            return self.press_panel(Keysym::Escape);
        }
        // The header displays actions only after it receives focus. A click
        // on the playlist heading must never launch an invisible action.
        if !matches!(self.control_row, PRIMARY | SECONDARY) && Rect(0., 19., 396., 60.).contains(x, y) {
            self.control_row = PRIMARY;
            self.changed();
            return HomeAction::None;
        }
        for i in 0..FIRST {
            if matches!(i, SHUFFLE | REPEAT) && !self.transport_focused() {
                continue;
            }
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
        if index >= FIRST {
            let i = self.playlist_index();
            match sym {
                Keysym::Left if i > 0 => self.focus_playlist(i - 1),
                Keysym::Right if i + 1 < self.playlist_count() => self.focus_playlist(i + 1),
                Keysym::Up => self.control_row = PRIMARY,
                Keysym::Down => self.control_row = self.first_music_button(),
                Keysym::Return | Keysym::KP_Enter | Keysym::space => return self.activate_playlist(i),
                _ => return HomeAction::None,
            }
            self.changed();
            return HomeAction::None;
        }
        match sym {
            Keysym::Right if index == PRIMARY => self.control_row = SECONDARY,
            Keysym::Left if index == SECONDARY => self.control_row = PRIMARY,
            Keysym::Down if index >= PRIMARY => self.control_row = FIRST + self.playlist_index(),
            Keysym::Up if index <= SEEK => self.control_row = FIRST + self.playlist_index(),
            Keysym::Down if index < SEEK && self.music_enabled(SEEK) => self.control_row = SEEK,
            Keysym::Return | Keysym::KP_Enter | Keysym::space if index >= PRIMARY => {
                match (index, self.spotify_library.configured()) {
                    (PRIMARY, true) => self.spotify_library.enter(),
                    (SECONDARY, false) => self.spotify_library.advanced(),
                    _ => return self.open_spotify(),
                }
            }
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
                } else if sym == Keysym::Right && self.music_enabled(SEEK) {
                    self.control_row = SEEK;
                }
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space if index == SEEK => {
                self.control_row = self.first_music_button();
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space if self.music_enabled(index) => {
                if let Some(stream) = self.services.media.as_ref().and_then(|m| m.stream.as_ref()) {
                    let change = match index {
                        PREV => -5,
                        NEXT if stream.volume < 100 => 5,
                        PLAY => 0,
                        _ => return HomeAction::None,
                    };
                    self.send_service(Request::Stream(stream.index, change));
                } else if let Some(t) = self.spotify_track() {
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
        assert_eq!(home.control_row, FIRST);
        home.press_gamepad(Keysym::Down);
        assert_eq!(home.control_row, PLAY);
        home.press_gamepad(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Request::Spotify(Action::Toggle))));
        home.press_gamepad(Keysym::Right);
        home.press_gamepad(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Request::Spotify(Action::Next))));
        home.press_gamepad(Keysym::Down);
        home.press_gamepad(Keysym::Left);
        assert!(matches!(rx.try_recv(), Ok(Request::Spotify(Action::Seek(_, 93)))));
        home.press_gamepad(Keysym::Left);
        assert!(matches!(rx.try_recv(), Ok(Request::Spotify(Action::Seek(_, 83)))));
        assert_eq!(home.live_second(), 83);
        home.press_gamepad(Keysym::Up);
        assert_eq!(home.control_row, FIRST);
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
        home.press_music(Keysym::Down);
        home.press_music(Keysym::Left);
        home.press_music(Keysym::Left);
        home.press_music(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Request::Transport(id,"previous")) if id == "browser"));
        home.press_music(Keysym::Up);
        assert_eq!(home.control_row, FIRST);
    }

    #[test]
    fn music_idle_launches_the_discovered_desktop_entry() {
        let mut home = Home::new_before_catalog();
        let mut app = home.welcome_tile.clone();
        app.id = "com.spotify.Client.desktop".into();
        home.apps = vec![app];
        home.preview_music(false);
        home.press_music(Keysym::Up);
        assert_eq!(home.control_row, PRIMARY);
        assert!(matches!(home.start_spotify_minimized(),
            HomeAction::Command{program,arguments,hide_home:false}
            if program=="flatpak" && arguments==["run", "com.spotify.Client", "--minimized"]));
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
        home.press_music(Keysym::Down);
        assert_eq!(home.control_row, PLAY);
        home.press_music(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Request::Spotify(Action::Toggle))));
        home.spotify_player = None;
        home.refresh_music_focus(false);
        assert_eq!(home.control_row, FIRST);
        assert!(!home.music_enabled(PLAY));
    }

    #[test]
    fn playlist_carousel_preserves_selection_across_player_updates() {
        let mut home = Home::new_before_catalog();
        home.apps.clear();
        home.preview_music(true);
        home.press_music(Keysym::Right);
        assert_eq!(home.control_row, FIRST + 1);
        home.refresh_music_focus(true);
        assert_eq!(home.control_row, FIRST + 1);
        let (tx, rx) = mpsc::channel();
        home.service_requests = Some(tx);
        assert!(matches!(home.press_music(Keysym::Return), HomeAction::None));
        assert!(
            matches!(rx.try_recv(), Ok(Request::Spotify(Action::OpenPlaylist(uri)))
            if uri == "spotify:playlist:37i9dQZF1DWZeKCadgRdKQ")
        );
        home.press_music(Keysym::Down);
        assert_eq!(home.control_row, PLAY);
        home.press_music(Keysym::Up);
        assert_eq!(home.control_row, FIRST + 1);
        home.services
            .playlists
            .push(crate::home::services::spotify::Playlist {
                title: "My playlist".into(),
                path: "/lists/abc".into(),
            });
        let layout = Layout { height: 1500. };
        let (x, y, s) = frame(layout, home.panel_height());
        home.reduced_motion = true;
        let (rx0, ry) = (2., 286.);
        home.click_music(layout, x + s * (rx0 + 24.), y + s * (ry + 10.));
        assert!(matches!(rx.try_recv(),Ok(Request::Spotify(Action::Playlist(path))) if path=="/lists/abc"));
    }

    #[test]
    fn saved_playlists_come_first_and_scroll_with_the_controller() {
        let mut home = Home::new_before_catalog();
        home.preview_music(false);
        let (tx, rx) = mpsc::channel();
        home.service_requests = Some(tx);
        let path = "spotify:playlist:1234567890123456789012";
        home.services.playlists = vec![
            crate::home::services::spotify::Playlist {
                title: "My playlist".into(),
                path: path.into()
            };
            7
        ];
        for _ in 0..8 {
            home.press_music(Keysym::Right);
        }
        assert_eq!(home.control_row, FIRST + 6);
        assert_eq!(home.playlist_offset(), 3);
        assert!(matches!(home.press_music(Keysym::Return), HomeAction::None));
        assert!(matches!(rx.try_recv(),Ok(Request::Spotify(Action::OpenPlaylist(uri))) if uri == path));
        home.services.playlists.truncate(1);
        home.refresh_music_focus(false);
        assert_eq!(home.control_row, FIRST + 4);
        for _ in 0..6 {
            home.press_music(Keysym::Left);
        }
        assert_eq!(home.control_row, FIRST);
        assert_eq!(home.playlist_offset(), 0);
        home.press_music(Keysym::Right);
        home.press_music(Keysym::Return);
        assert!(
            matches!(rx.try_recv(),Ok(Request::Spotify(Action::OpenPlaylist(uri))) if uri.ends_with("37i9dQZF1DXcBWIGoYBM5M"))
        );
    }

    #[test]
    fn stream_uses_app_color_and_never_changes_system_volume() {
        let mut home = Home::new_before_catalog();
        home.services.media = Some(crate::home::services::preview_source(true));
        home.preview_music(false);
        let (tx, rx) = mpsc::channel();
        home.service_requests = Some(tx);
        assert_ne!(home.music_accent(), GREEN);
        home.press_music(Keysym::Down);
        home.press_music(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Request::Stream(31, 0))));
        home.press_music(Keysym::Left);
        home.press_music(Keysym::Return);
        assert!(matches!(rx.try_recv(), Ok(Request::Stream(31, -5))));
        home.services.media = None;
        home.refresh_music_focus(false);
        assert_eq!(home.music_accent(), GREEN);
        assert_eq!(home.control_row, FIRST);
    }

    #[test]
    fn pointer_uses_scaled_track_and_skips_unsupported_controls() {
        let mut home = Home::new_before_catalog();
        home.preview_music(true);
        let (tx, rx) = mpsc::channel();
        home.service_requests = Some(tx);
        let layout = Layout { height: 1500. };
        let (x, y, s) = frame(layout, home.panel_height());
        home.click_music(layout, x + s * (LEFT + SPAN / 2.), y + s * BAR);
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
        assert_eq!(home.control_row, FIRST);
    }
}
