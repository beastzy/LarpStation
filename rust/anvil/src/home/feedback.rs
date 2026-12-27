//! Select one sound from the UI change, regardless of the input device.
//! Background refreshes never go through this path.
use super::{
    audio::Accent,
    control::{Panel, SwitcherFocus},
    Cue, Home, HomeAction, Keysym, Overlay, Page, SearchTab,
};

pub(super) struct Feedback {
    pub(super) version: u64,
    pub(super) overlay: Overlay,
    page: Page,
    tab: SearchTab,
    library: bool,
    options: bool,
    dialog: bool,
    panel: Option<Panel>,
    depth: usize,
    editing: bool,
    toggles: [bool; 5],
    mix: [u8; 2],
    query: Option<String>,
    pins: usize,
    selection: usize,
    cue_serial: u64,
}

impl Feedback {
    pub(super) fn read(home: &Home) -> Self {
        let dialog = home.scale_menu.is_some()
            || home.search_keyboard.is_some()
            || home.control_power.is_some()
            || home.share_draft.is_some()
            || home.control_panel == Some(Panel::Switcher) && home.switcher_focus == SwitcherFocus::Confirm;
        Self {
            version: home.version,
            overlay: home.overlay,
            page: home.page,
            tab: home.search_page,
            library: home.library.open,
            options: home.settings_options,
            dialog,
            panel: home.control_panel,
            depth: home.hubs.sound_depth()
                + usize::from(home.devices_open() || home.guide_device_open())
                + usize::from(home.theme_menu_open())
                + usize::from(home.in_activities())
                + usize::from(home.hubs.welcome_focus.is_some()),
            editing: home.editing_dock.is_some(),
            toggles: [
                home.do_not_disturb,
                home.desktop_notifications,
                home.high_contrast,
                home.swap_confirm,
                home.reduced_motion,
            ],
            mix: home.mix,
            query: (home.overlay == Overlay::Search).then(|| home.search.clone()),
            pins: home.favorites.pin_count(),
            selection: home.selected(),
            cue_serial: home.cue_serial.get(),
        }
    }

    pub(super) fn key(sym: Keysym) -> Option<Cue> {
        match sym {
            Keysym::Return | Keysym::KP_Enter | Keysym::space => Some(Cue::Select),
            Keysym::Escape => Some(Cue::Cancel),
            Keysym::Up
            | Keysym::Down
            | Keysym::Left
            | Keysym::Right
            | Keysym::Tab
            | Keysym::ISO_Left_Tab
            | Keysym::F2
            | Keysym::F3 => Some(Cue::Move),
            Keysym::BackSpace | Keysym::Delete | Keysym::F8 => Some(Cue::Accent(Accent::Erase)),
            Keysym::Menu | Keysym::F10 | Keysym::F23 => Some(Cue::Select),
            _ => None,
        }
    }

    fn sound(&self, home: &Home, action: &HomeAction, default: Option<Cue>) -> Option<Cue> {
        use Accent::*;
        use HomeAction as A;
        // The handler may have already played a cue, e.g. a device change or error.
        if self.cue_serial != home.cue_serial.get() {
            return None;
        }
        if self.version == home.version && matches!(action, A::None) {
            return None;
        }
        // Actions whose outcome or overlay owns the feedback.
        match action {
            A::LaunchApp(_) | A::PlayCapture(_) | A::SteamPage(_) if self.overlay == Overlay::Control => {
                return None
            }
            A::ToggleControl | A::Capture | A::Recording(_) | A::OpenCreate | A::LaunchGame { .. } => {
                return None
            }
            A::LaunchApp(_) | A::PlayCapture(_) | A::ResumeWindow(_) | A::Resume | A::Switch => {
                return Some(Cue::Accent(Resume))
            }
            A::ShowHome if !home.visible => return None,
            A::CloseWindow(_) => return Some(Cue::Accent(Leave)),
            _ => {}
        }
        if (self.overlay == Overlay::Control) != home.control_open() {
            return None;
        }
        let next = Self::read(home);
        if self.pins != next.pins {
            return Some(Cue::Accent(if self.pins < next.pins { Pin } else { Unpin }));
        }
        if self.mix != next.mix {
            return Some(Cue::Accent(Adjust));
        }
        for (old, new) in self.toggles.iter().zip(next.toggles) {
            if *old != new {
                return Some(Cue::Accent(if new { ToggleOn } else { ToggleOff }));
            }
        }
        if self.editing != next.editing {
            return Some(if next.editing {
                Cue::OptionsOpen
            } else if default == Some(Cue::Cancel) {
                Cue::OptionsClose
            } else {
                Cue::Accent(Save)
            });
        }
        if self.dialog != next.dialog {
            return Some(if next.dialog {
                Cue::Dialog
            } else if default == Some(Cue::Cancel) {
                Cue::Cancel
            } else {
                Cue::Select
            });
        }
        if self.panel != next.panel {
            let closing = next.panel.is_none() || default == Some(Cue::Cancel);
            return Some(Cue::Accent(if closing { Leave } else { Enter }));
        }
        if self.overlay != next.overlay {
            return Some(match (self.overlay, next.overlay) {
                (_, Overlay::More) => Cue::OptionsOpen,
                (Overlay::More, _) => Cue::OptionsClose,
                (_, Overlay::None) => Cue::Accent(Leave),
                _ => Cue::Accent(Enter),
            });
        }
        if self.page != next.page || self.tab != next.tab {
            return Some(Cue::Accent(Accent::Page));
        }
        if self.library != next.library || self.options != next.options || self.depth != next.depth {
            let opening = if self.library != next.library {
                next.library
            } else if self.options != next.options {
                next.options
            } else {
                next.depth > self.depth
            };
            return Some(Cue::Accent(if opening { Enter } else { Leave }));
        }
        if let (Some(old), Some(new)) = (&self.query, &next.query) {
            if old != new {
                return Some(if old.len() > new.len() {
                    Cue::Accent(Erase)
                } else {
                    Cue::Typing
                });
            }
        }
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
