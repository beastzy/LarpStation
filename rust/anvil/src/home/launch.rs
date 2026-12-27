use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use cairo::ImageSurface;
use tracing::info;

use super::{
    native::{label, Align},
    visual::{Layout, DESIGN_WIDTH},
    Cue, Home, HomeAction,
};
use smithay::input::keyboard::Keysym;

const STATUS_AFTER: Duration = Duration::from_secs(5);
const STATUS_FADE: f64 = 0.22;

const REVEAL: f64 = 0.50;
const PRESENT_TIMEOUT: Duration = Duration::from_secs(8);
const READY_HOLD: Duration = Duration::from_millis(500);
const WINDOW_TIMEOUT: Duration = Duration::from_secs(150);

#[derive(Debug)]
pub(crate) struct Launch {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) serial: u64,
    pub(crate) ready_at: Option<Instant>,
    reveal_game: bool,
    art: Option<PathBuf>,
    pub(crate) requested: Instant,
    acknowledged: bool,
    pub(crate) steam_window: bool,
    pub(crate) inspecting: bool,
    revealed_at: Option<Instant>,
}

impl Home {
    pub(crate) fn begin_launch(&mut self, id: String, title: String, art: Option<PathBuf>) -> u64 {
        self.changed();
        let serial = self.version;
        self.cue(Cue::Launch);
        self.launch = Some(Launch {
            id,
            title,
            art,
            serial,
            requested: Instant::now(),
            acknowledged: false,
            steam_window: false,
            inspecting: false,
            revealed_at: None,
            ready_at: None,
            reveal_game: false,
        });
        self.notice = None;
        self.sync_music();
        serial
    }

    pub(crate) fn steam_acknowledged(&mut self, serial: u64) {
        if let Some(launch) = self
            .launch
            .as_mut()
            .filter(|l| l.serial == serial && l.ready_at.is_none())
        {
            launch.acknowledged = true;
            info!(
                serial,
                elapsed_ms = launch.requested.elapsed().as_millis(),
                "Steam launch command returned"
            );
            self.changed();
        }
    }

    pub(crate) fn owns_launch_input(&self) -> bool {
        self.launch.as_ref().is_some_and(|l| !l.inspecting)
    }

    pub(crate) fn inspecting_steam(&self) -> bool {
        self.launch.as_ref().is_some_and(|l| l.inspecting)
    }

    pub(super) fn launch_key(&mut self, sym: Keysym, now: Instant) -> HomeAction {
        let Some(launch) = &self.launch else {
            return HomeAction::None;
        };
        // Never cancel a matched game in the middle of the presentation hold.
        if launch.ready_at.is_some() || launch.inspecting {
            return HomeAction::None;
        }
        match sym {
            Keysym::Escape => {
                self.cancel_launch();
                self.cue(Cue::Cancel);
                HomeAction::CancelGame
            }
            Keysym::Menu | Keysym::F10 if launch.steam_window && self.launch_status(now).is_some() => {
                HomeAction::InspectSteam
            }
            _ => HomeAction::None,
        }
    }

    pub(super) fn launch_status(&self, now: Instant) -> Option<(u64, f64)> {
        let launch = self.launch.as_ref()?;
        if launch.ready_at.is_some() || launch.inspecting {
            return None;
        }
        let elapsed = now
            .saturating_duration_since(launch.requested)
            .checked_sub(STATUS_AFTER)?;
        let alpha = if self.reduced_motion {
            1.
        } else {
            (elapsed.as_secs_f64() / STATUS_FADE).min(1.)
        };
        let key =
            launch.acknowledged as u64 | (launch.steam_window as u64) << 1 | (self.swap_confirm as u64) << 2;
        Some((key, alpha))
    }

    pub(super) fn paint_launch_status(
        &self,
        cr: &cairo::Context,
        layout: Layout,
    ) -> Result<(), cairo::Error> {
        let Some(launch) = self.launch.as_ref() else {
            return Ok(());
        };
        let stage = if launch.acknowledged {
            "Waiting for game window"
        } else {
            "Waiting for Steam"
        };
        let options = if launch.steam_window {
            "Options / F10   Show Steam      "
        } else {
            ""
        };
        let back = if self.swap_confirm { "× / A" } else { "○ / B" };
        let hint = format!("{options}{back} / Esc   Back");
        let shade = cairo::LinearGradient::new(0., layout.y(1480.), 0., layout.height);
        shade.add_color_stop_rgba(0., 0., 0., 0., 0.);
        shade.add_color_stop_rgba(1., 0., 0., 0., 0.85);
        cr.set_source(&shade)?;
        cr.paint()?;
        label(
            cr,
            stage,
            (165., layout.y(1700.)),
            layout.font(42.),
            450,
            (1., 1., 1.),
            Align::Left,
        );
        label(
            cr,
            &hint,
            (DESIGN_WIDTH - 165., layout.y(1700.)),
            layout.font(36.),
            400,
            (0.91, 0.93, 0.98),
            Align::Right,
        );
        Ok(())
    }

    pub(super) fn preview_launch(&mut self, cr: &cairo::Context, layout: Layout) -> Result<(), cairo::Error> {
        if let Some(game) = self.games.first().cloned() {
            self.begin_launch(game.id, game.label, game.hero);
            let launch = self.launch.as_mut().unwrap();
            launch.acknowledged = true;
            launch.steam_window = true;
            let art = self.launch_art();
            super::visual::paint_launch_cover(cr, layout, art.as_ref())?;
            self.paint_launch_status(cr, layout)?;
        }
        Ok(())
    }

    pub(crate) fn launch_error(&mut self, serial: u64, error: String) {
        if self
            .launch
            .as_ref()
            .is_some_and(|launch| launch.serial == serial && launch.ready_at.is_none())
        {
            self.cancel_launch();
            self.show_error(error);
        }
    }

    pub(crate) fn launch_expired(&self, now: Instant) -> bool {
        self.launch.as_ref().is_some_and(|l| {
            l.ready_at.is_none() && now.saturating_duration_since(l.requested) >= WINDOW_TIMEOUT
        })
    }

    pub(super) fn check_launch(&mut self, now: Instant) {
        let Some(launch) = &mut self.launch else {
            return;
        };
        if let Some(ready_at) = launch.ready_at {
            launch.reveal_game = now.saturating_duration_since(ready_at) >= READY_HOLD;
        } else if !launch.inspecting && now.saturating_duration_since(launch.requested) >= WINDOW_TIMEOUT {
            let serial = launch.serial;
            let error = format!("{} did not open a window. Check Steam and retry.", launch.title);
            self.launch_error(serial, error);
        }
    }

    pub(crate) fn cancel_launch(&mut self) {
        if self.launch.take().is_some() {
            self.sync_music();
            self.changed();
        }
    }

    pub(crate) fn game_ready(&mut self) {
        if let Some(launch) = &mut self.launch {
            let ready_at = Instant::now();
            info!(
                serial = launch.serial,
                game = %launch.title,
                app_id = %launch.id,
                play_to_surface_ms = ready_at.duration_since(launch.requested).as_millis(),
                "Game surface ready; holding launch cover"
            );
            launch.inspecting = false;
            launch.ready_at = Some(ready_at);
            self.visible = false;
            self.library.open = false;
            self.overlay = super::Overlay::None;
            self.carousel_motion = None;
            self.changed();
        }
    }

    pub(crate) fn cover_underlay(&self) -> bool {
        self.launch
            .as_ref()
            .is_some_and(|launch| launch.reveal_game || launch.inspecting)
    }

    pub(crate) fn presentation_stalled(&self, now: Instant) -> bool {
        self.launch
            .as_ref()
            .and_then(|launch| launch.ready_at)
            .is_some_and(|ready| now.saturating_duration_since(ready) >= PRESENT_TIMEOUT)
    }

    pub(crate) fn presented_game(&mut self) {
        if self.launch.as_ref().is_some_and(|launch| launch.reveal_game) {
            if let Some(launch) = self.launch.take() {
                if let Some(ready_at) = launch.ready_at {
                    let presented_at = Instant::now();
                    info!(
                        app_id = %launch.id,
                        serial = launch.serial,
                        hold_ms = presented_at.duration_since(ready_at).as_millis(),
                        play_to_rendered_ms = presented_at.duration_since(launch.requested).as_millis(),
                        "Game frame composed for presentation"
                    );
                }
            }
            self.changed();
        }
    }

    pub(super) fn launch_is_animating(&self, now: Instant) -> bool {
        self.launch.as_ref().is_some_and(|launch| {
            launch.ready_at.is_some()
                || self.launch_status(now).is_some_and(|(_, alpha)| alpha < 1.)
                || (!self.reduced_motion
                    && launch
                        .revealed_at
                        .is_none_or(|start| now.saturating_duration_since(start).as_secs_f64() < REVEAL))
        })
    }

    pub(super) fn launch_cover_alpha(&mut self, now: Instant) -> Option<(u64, f64)> {
        let (serial, art, ready) = self
            .launch
            .as_ref()
            .map(|launch| (launch.serial, launch.art.clone(), launch.ready_at.is_some()))?;
        let art_ready = art.as_deref().and_then(|path| self.art(path)).is_some();
        if ready || self.reduced_motion || self.launch_status(now).is_some() {
            return Some((serial, 1.0));
        }
        if art.as_ref().is_some_and(|path| self.queued_art.contains(path)) {
            return None;
        }
        if !art_ready {
            return Some((serial, 1.0));
        }
        let started = self.launch.as_mut()?.revealed_at.get_or_insert(now);
        let elapsed = now.saturating_duration_since(*started).as_secs_f64();
        let t = (elapsed / REVEAL).clamp(0.0, 1.0);
        let fraction = 1.0 - (1.0 - t).powi(3);
        Some((serial, fraction))
    }

    pub(super) fn launch_art(&mut self) -> Option<ImageSurface> {
        let art = self.launch.as_ref().and_then(|launch| launch.art.clone());
        art.as_deref().and_then(|path| self.art(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_fast_launch_then_observed_status_and_guide_handoff() {
        let mut home = Home::new_before_catalog();
        home.reduced_motion = false;
        let serial = home.begin_launch("42".into(), "Fixture".into(), None);
        let start = home.launch.as_ref().unwrap().requested;
        let late = start + STATUS_AFTER + Duration::from_millis(250);
        assert!(home
            .launch_status(start + STATUS_AFTER - Duration::from_millis(1))
            .is_none());
        home.steam_acknowledged(serial.wrapping_sub(1));
        assert_eq!(home.launch_status(late).unwrap().0 & 1, 0);
        home.steam_acknowledged(serial);
        assert_eq!(home.launch_status(late).unwrap().0 & 1, 1);
        assert!(matches!(home.launch_key(Keysym::Menu, late), HomeAction::None));
        home.launch.as_mut().unwrap().steam_window = true;
        assert!(matches!(
            home.launch_key(Keysym::Menu, late),
            HomeAction::InspectSteam
        ));
        home.launch.as_mut().unwrap().inspecting = true;
        assert!(home.launch_status(late).is_none());
        home.presented_game();
        assert_eq!(home.launch.as_ref().unwrap().serial, serial);
        home.game_ready();
        assert!(!home.cover_underlay());
        assert!(home.launch_status(late).is_none());
        assert!(matches!(home.launch_key(Keysym::Escape, late), HomeAction::None));
        assert!(home.launch.is_some());
    }

    #[test]
    fn launch_back_and_swapped_confirm_keep_their_roles() {
        let mut home = Home::new_before_catalog();
        for swapped in [false, true] {
            home.swap_confirm = swapped;
            let serial = home.begin_launch("42".into(), "Game".into(), None);
            assert!(home.owns_launch_input());
            let (confirm, back) = if swapped {
                (Keysym::Escape, Keysym::Return)
            } else {
                (Keysym::Return, Keysym::Escape)
            };
            assert!(matches!(home.press_gamepad(confirm), HomeAction::None));
            assert_eq!(home.launch.as_ref().unwrap().serial, serial);
            assert!(matches!(home.press_gamepad(back), HomeAction::CancelGame));
            assert!(home.launch.is_none());
        }
    }

    #[test]
    fn handoff_requires_hold_and_recovers_if_presentation_stalls() {
        let mut home = Home::new();
        home.begin_launch("42".into(), "Fixture".into(), None);
        home.game_ready();
        let ready = home.launch.as_ref().unwrap().ready_at.unwrap();
        home.check_launch(ready + Duration::from_millis(499));
        assert!(!home.cover_underlay());
        home.check_launch(ready + READY_HOLD);
        assert!(home.cover_underlay());
        assert!(!home.presentation_stalled(ready + READY_HOLD));
        assert!(home.presentation_stalled(ready + PRESENT_TIMEOUT));
        home.presented_game();
        assert!(!home.presentation_stalled(ready + PRESENT_TIMEOUT));
    }
}
