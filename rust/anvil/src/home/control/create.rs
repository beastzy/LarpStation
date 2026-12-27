//! Share gestures are interpreted once, after SDL and native device deduplication.
use super::*;
use crate::recording::RecordingAction;
use std::time::Duration;

const DOUBLE_TAP: Duration = Duration::from_millis(300);

impl Home {
    pub(crate) fn cancel_share(&mut self) {
        self.share_pending = None;
    }

    pub(crate) fn share_tick(&mut self, now: Instant) -> Option<HomeAction> {
        if self.share_pending.is_some_and(|deadline| now >= deadline) {
            self.cancel_share();
            return Some(self.share_result(HomeAction::OpenCreate));
        }
        None
    }

    pub(crate) fn share_button(&mut self, hold: bool, now: Instant) -> HomeAction {
        use HomeAction::*;
        let preset = self.share_draft.unwrap_or(self.share_console);
        let action = if hold {
            self.cancel_share();
            if preset {
                Capture
            } else {
                Recording(RecordingAction::Manual)
            }
        } else if preset {
            if self.share_pending.take().is_some_and(|deadline| now < deadline) {
                Recording(RecordingAction::SaveRecent)
            } else {
                self.share_pending = Some(now + DOUBLE_TAP);
                return HomeAction::None;
            }
        } else if self.control_open() && self.share_draft.is_none() {
            OpenCreate
        } else {
            Capture
        };
        self.share_result(action)
    }

    fn share_result(&mut self, action: HomeAction) -> HomeAction {
        if self.share_draft.is_none() {
            return action;
        }
        let label = match action {
            HomeAction::Capture => "Screenshot",
            HomeAction::Recording(RecordingAction::Manual) => "Start or stop recording",
            HomeAction::OpenCreate => "Open Create",
            _ => "Save recent gameplay",
        };
        self.control_message = Some(format!("Test · {label}"));
        self.changed();
        HomeAction::None
    }

    pub(crate) fn replay_disabled(&self) -> bool {
        !self.recording_replay
    }

    pub(crate) fn explain_replay(&mut self) {
        self.open_create();
        self.control_row = 2;
        self.control_message = Some(
            if self.recording_manual {
                "Stop recording before enabling replay."
            } else {
                "Replay is off. Enable it for future clips."
            }
            .into(),
        );
    }

    pub(super) fn edit_shortcuts(&mut self, sym: Keysym) -> HomeAction {
        let Some(draft) = self.share_draft else {
            return HomeAction::None;
        };
        self.cancel_share();
        self.control_message = None;
        match sym {
            Keysym::Left | Keysym::Up => self.share_draft = Some(false),
            Keysym::Right | Keysym::Down => self.share_draft = Some(true),
            Keysym::Escape => self.share_draft = None,
            Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                self.share_draft = None;
                self.share_console = draft;
                self.persist_toggle("share_console", draft);
                self.control_message = Some("Share shortcuts saved".into());
            }
            _ => (),
        }
        self.changed();
        HomeAction::None
    }

    fn shortcut_rect(console: bool) -> Rect {
        Rect(if console { 514. } else { 7. }, 115., 475., 212.)
    }

    pub(super) fn click_shortcuts(&mut self, x: f64, y: f64) -> HomeAction {
        for console in [false, true] {
            if Self::shortcut_rect(console).contains(x, y) {
                if self.share_draft == Some(console) {
                    return self.edit_shortcuts(Keysym::Return);
                }
                return self.edit_shortcuts(if console { Keysym::Right } else { Keysym::Left });
            }
        }
        self.edit_shortcuts(Keysym::Escape)
    }

    pub(super) fn paint_shortcuts(&mut self, cr: &Context, draft: bool) -> Result<(), cairo::Error> {
        self.heading(
            cr,
            CAPTURE_ICON,
            "Share Shortcuts",
            if draft { "2  /  2" } else { "1  /  2" },
        )?;
        for (console, title, values) in [
            (
                false,
                "Quick Capture",
                ["Screenshot", "Start / stop recording", "Two screenshots"],
            ),
            (
                true,
                "Console",
                ["Open Create", "Screenshot", "Save recent gameplay"],
            ),
        ] {
            let r @ Rect(x, y, w, _) = Self::shortcut_rect(console);
            sheet::tile(cr, self, r, console == draft, 22.)?;
            label(cr, title, (x + 24., y + 47.), 29., 650, sheet::WHITE, Align::Left);
            if console == self.share_console {
                label(
                    cr,
                    "Active",
                    (x + w - 24., y + 45.),
                    21.,
                    530,
                    (0.38, 0.95, 0.72),
                    Align::Right,
                );
            }
            for (i, (gesture, description)) in
                ["Tap", "Hold", "Double tap"].into_iter().zip(values).enumerate()
            {
                let base = y + 94. + 42. * i as f64;
                label(cr, gesture, (x + 24., base), 22., 430, sheet::DIM, Align::Left);
                label(
                    cr,
                    description,
                    (x + w - 24., base),
                    22.,
                    530,
                    sheet::WHITE,
                    Align::Right,
                );
            }
        }
        sheet::footer(
            cr,
            sheet::SHORTCUTS,
            self.control_message
                .as_deref()
                .unwrap_or("Try Share here without capturing"),
            "← →  Choose preset      Select  Save      Back  Cancel",
        )
    }
}
impl Home {
    pub(super) fn capture_glyph(&self, cr: &Context, action: usize) -> Result<(), cairo::Error> {
        cr.set_line_width(6.);
        cr.set_line_cap(cairo::LineCap::Round);
        use std::f64::consts::{PI, TAU};
        match action {
            0 => {
                crate::home::rounded(cr, -49., -32., 98., 68., 11.);
                cr.stroke()?;
                cr.arc(0., 2., 19., 0., TAU);
                cr.stroke()?;
                cr.move_to(-17., -41.);
                cr.line_to(17., -41.);
                cr.stroke()?;
            }
            1 => {
                cr.arc(0., 0., 39., 0., TAU);
                cr.stroke()?;
                cr.set_source_rgb(0.96, 0.18, 0.2);
                if self.recording_manual {
                    crate::home::rounded(cr, -18., -18., 36., 36., 5.);
                } else {
                    cr.arc(0., 0., 25., 0., TAU);
                }
                cr.fill()?;
            }
            2 => {
                cr.arc(0., 0., 38., -PI * 0.8, PI * 1.04);
                cr.stroke()?;
                cr.move_to(-39., -39.);
                cr.line_to(-39., -20.);
                cr.line_to(-20., -20.);
                cr.stroke()?;
                if self.recording_replay {
                    crate::home::rounded(cr, -14., -14., 28., 28., 4.);
                } else {
                    cr.arc(0., 0., 15., 0., TAU);
                }
                cr.fill()?;
            }
            5 => {
                for (dy, knob) in [(-24., -15.), (0., 17.), (24., -5.)] {
                    cr.move_to(-38., dy);
                    cr.line_to(38., dy);
                    cr.stroke()?;
                    cr.arc(knob, dy, 9., 0., TAU);
                    cr.fill()?;
                }
            }
            _ => {
                cr.arc(0., 0., 38., -PI * 0.8, PI * 1.04);
                cr.stroke()?;
                cr.move_to(-39., -39.);
                cr.line_to(-39., -20.);
                cr.line_to(-20., -20.);
                cr.stroke()?;
                cr.move_to(-9., -15.);
                cr.line_to(15., 0.);
                cr.line_to(-9., 15.);
                cr.fill()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_editor_saves_only_after_confirm() {
        let mut home = Home::new_before_catalog();
        home.root = std::env::temp_dir().join(format!("larp-share-{}", std::process::id()));
        std::fs::create_dir_all(&home.root).unwrap();
        home.share_console = false;
        home.open_create();
        for _ in 0..3 {
            home.press_control(Keysym::Right);
        }
        home.press_control(Keysym::Return);
        home.press_control(Keysym::Right);
        assert_eq!(home.share_draft, Some(true));
        assert!(!home.root.join("share_console").exists());
        home.press_control(Keysym::Return);
        assert_eq!(
            std::fs::read_to_string(home.root.join("share_console")).unwrap(),
            "on"
        );
        std::fs::remove_dir_all(&home.root).unwrap();
    }

    #[test]
    fn console_gestures_fire_once_and_drafts_do_not_capture() {
        let mut h = Home::new_before_catalog();
        h.share_console = true;
        let now = Instant::now();
        let end = now + DOUBLE_TAP;
        assert!(matches!(h.share_button(false, now), HomeAction::None));
        assert!(h.share_tick(end - Duration::from_millis(1)).is_none());
        assert!(matches!(h.share_tick(end), Some(HomeAction::OpenCreate)));
        assert!(h.share_tick(end).is_none());
        h.share_button(false, now);
        assert!(matches!(
            h.share_button(false, end - Duration::from_millis(1)),
            HomeAction::Recording(RecordingAction::SaveRecent)
        ));
        assert!(h.share_tick(end).is_none());
        assert!(matches!(h.share_button(true, end), HomeAction::Capture));
        h.share_draft = Some(false);
        assert!(matches!(h.share_button(true, end), HomeAction::None));
        assert!(h.control_message.as_deref().unwrap().contains("Test"));
        h.edit_shortcuts(Keysym::Escape);
        assert!(h.share_console);
    }
}
