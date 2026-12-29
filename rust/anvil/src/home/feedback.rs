//! Map keyboard, controller and pointer input to the same recorded UI cues.
//! Routine redraws and background updates never enter this path.
use super::{
    control::{Panel, SwitcherFocus},
    Cue, Home, HomeAction, Keysym, Overlay, Page, SearchTab,
};

pub(super) struct Feedback {
    pub(super) version: u64,
    pub(super) overlay: Overlay,
    page: Page,
    tab: SearchTab,
    dialog: bool,
    keyboard: bool,
    confirming: bool,
    panel: Option<Panel>,
    editing: bool,
    text_len: Option<usize>,
    selection: usize,
    cue_serial: u64,
}

impl Feedback {
    pub(super) fn read(home: &Home) -> Self {
        Self {
            version: home.version,
            overlay: home.overlay,
            page: home.page,
            tab: home.search_page,
            keyboard: home.text_keyboard_open()
                || home.password_keyboard_open()
                || (home.control_panel == Some(Panel::Music)
                    && home.spotify_library.view == super::spotify_library::View::Setup),
            confirming: home.control_panel == Some(Panel::Switcher)
                && home.switcher_focus == SwitcherFocus::Confirm,
            dialog: home.scale_menu.is_some()
                || home.search_keyboard.is_some()
                || home.control_power.is_some()
                || home.share_draft.is_some()
                || home.control_panel == Some(Panel::Switcher)
                    && home.switcher_focus == SwitcherFocus::Confirm,
            panel: home.control_panel,
            editing: home.editing_dock.is_some(),
            // Only observe public fields while editing. Opening a form or restoring
            // a saved query must not play an extra character sound.
            text_len: match home.overlay {
                Overlay::Search | Overlay::Hubs => Some(home.search.len()),
                Overlay::Control if home.control_panel == Some(Panel::Music)
                    && home.spotify_library.view == super::spotify_library::View::Setup =>
                    Some(home.spotify_library.draft.len()),
                _ => None,
            },
            selection: home.selected(),
            cue_serial: home.cue_serial.get(),
        }
    }

    pub(super) fn key(sym: Keysym) -> Option<Cue> {
        match sym {
            Keysym::Return
            | Keysym::KP_Enter
            | Keysym::space
            | Keysym::Menu
            | Keysym::F10
            | Keysym::F23
            | Keysym::F2
            | Keysym::F3 => Some(Cue::Select),
            Keysym::Escape => Some(Cue::Cancel),
            Keysym::Up | Keysym::Down | Keysym::Left | Keysym::Right | Keysym::Tab | Keysym::ISO_Left_Tab => {
                Some(Cue::Move)
            }
            _ => None,
        }
    }

    fn sound(&self, home: &Home, action: &HomeAction, default: Option<Cue>) -> Option<Cue> {
        use HomeAction as A;
        if self.cue_serial != home.cue_serial.get()
            || (self.version == home.version && matches!(action, A::None))
        {
            return None;
        }
        // These actions already have an explicit sound or close Control Center.
        match action {
            A::LaunchApp(_) | A::PlayCapture(_) | A::SteamPage(_) if self.overlay == Overlay::Control => {
                return None
            }
            A::ToggleControl | A::Capture | A::Recording(_) | A::OpenCreate => return None,
            A::LaunchGame { .. }
            | A::LaunchApp(_)
            | A::PlayCapture(_)
            | A::ResumeWindow(_)
            | A::Resume
            | A::Switch => return Some(Cue::Select),
            _ => {}
        }
        if (self.overlay == Overlay::Control) != home.control_open() {
            return None;
        }
        let next = Self::read(home);
        if self.editing != next.editing {
            return Some(if next.editing {
                Cue::OptionsOpen
            } else {
                Cue::OptionsClose
            });
        }
        if self.overlay != next.overlay {
            return Some(match (self.overlay, next.overlay) {
                (_, Overlay::More) => Cue::OptionsOpen,
                (Overlay::More, _) => Cue::OptionsClose,
                (_, Overlay::None) => Cue::Cancel,
                _ => Cue::Select,
            });
        }
        if next.keyboard && !self.keyboard { return Some(Cue::Keyboard); }
        if self.confirming && !next.confirming {
            return Some(if matches!(action, A::CloseWindow(_)) { Cue::Yes } else { Cue::No });
        }
        if let A::FinishDisplay(yes) = action {
            return Some(if *yes { Cue::Yes } else { Cue::No });
        }
        if self.dialog != next.dialog {
            return if next.dialog { Some(Cue::Dialog) } else { default };
        }
        if self.panel != next.panel {
            return Some(if next.panel.is_none() || default == Some(Cue::Cancel) {
                Cue::PanelBack
            } else {
                Cue::Panel
            });
        }
        if self.page != next.page {
            return Some(if matches!((self.page, next.page), (Page::Games, Page::Apps) | (Page::Apps, Page::Games)) {
                Cue::Space
            } else {
                Cue::Panel
            });
        }
        if self.tab != next.tab { return Some(Cue::Panel); }
        if let (Some(a), Some(b)) = (self.text_len, next.text_len) {
            if a != b { return Some(if b < a { Cue::Backspace } else { Cue::Typing }); }
        }
        if next.keyboard && default == Some(Cue::Move) { return Some(Cue::KeyMove); }
        if self.selection != next.selection && default == Some(Cue::Select) && matches!(action, A::None) {
            return Some(Cue::Move);
        }
        default
    }

    pub(super) fn play(self, home: &Home, action: &HomeAction, default: Option<Cue>) {
        if let Some(cue) = self.sound(home, action, default) {
            home.cue(cue);
        }
    }
}
