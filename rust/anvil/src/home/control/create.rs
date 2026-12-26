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

    fn shortcut_rect(layout: Layout, console: bool) -> Rect {
        Rect(
            if console { 1464. } else { 630. },
            layout.y(1140.),
            786.,
            layout.y(320.),
        )
    }

    pub(super) fn click_shortcuts(&mut self, layout: Layout, x: f64, y: f64) -> HomeAction {
        for console in [false, true] {
            if Self::shortcut_rect(layout, console).contains(x, y) {
                if self.share_draft == Some(console) {
                    return self.edit_shortcuts(Keysym::Return);
                }
                return self.edit_shortcuts(if console { Keysym::Right } else { Keysym::Left });
            }
        }
        self.edit_shortcuts(Keysym::Escape)
    }

    pub(super) fn paint_shortcuts(
        &mut self,
        cr: &Context,
        layout: Layout,
        draft: bool,
    ) -> Result<(), cairo::Error> {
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
            let rect @ Rect(x, y, w, _) = Self::shortcut_rect(layout, console);
            paint_hub_panel(cr, rect, 28.)?;
            if console == draft {
                self.focus_ring(cr, rect, 28.)?;
            }
            label(
                cr,
                title,
                (x + 40., y + layout.y(72.)),
                layout.y(44.),
                650,
                ON_PANEL,
                Align::Left,
            );
            if console == self.share_console {
                label(
                    cr,
                    "Active",
                    (x + w - 40., y + layout.y(72.)),
                    layout.y(30.),
                    500,
                    ON_PANEL,
                    Align::Right,
                );
            }
            for (i, (gesture, description)) in
                ["Tap", "Hold", "Double tap"].into_iter().zip(values).enumerate()
            {
                let baseline = y + layout.y(147. + 62. * i as f64);
                label(
                    cr,
                    gesture,
                    (x + 40., baseline),
                    layout.y(32.),
                    400,
                    (0.76, 0.8, 0.86),
                    Align::Left,
                );
                label(
                    cr,
                    description,
                    (x + w - 40., baseline),
                    layout.y(34.),
                    500,
                    ON_PANEL,
                    Align::Right,
                );
            }
        }
        let hint = self
            .control_message
            .as_deref()
            .unwrap_or("Try Share here without capturing");
        label(
            cr,
            &format!("{hint}     ·     Select to save     ·     Back to cancel"),
            (1440., layout.y(1538.)),
            layout.y(34.),
            500,
            ON_PANEL,
            Align::Center,
        );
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
