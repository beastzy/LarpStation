//! Recorded effects only. Overrides are decoded once on the mixer worker.
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub(in crate::home) const PROFILES: [&str; 5] = ["PS5", "PS1", "PS2", "PS3", "PS4"];

macro_rules! recordings {
    ($($name:ident => ($filename:literal, $gain:literal)),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub(in crate::home) enum Cue { $($name),+ }
        impl Cue {
            pub(super) const FILES: [Self; [$(Self::$name),+].len()] = [$(Self::$name),+];
            pub(super) fn asset(self) -> (&'static str, f32) {
                match self { $(Self::$name => ($filename, $gain)),+ }
            }
        }
    }
}

recordings! {
    Home => ("PS5_Home.mp3", 4.0),
    Peripherals => ("PS5_Peripherals.mp3", 2.1),
    Move => ("PS5_Change.mp3", 4.0),
    Select => ("PS5_Select.mp3", 2.1),
    Cancel => ("Cancel.mp3", 2.1),
    ControlOpen => ("Open Control Center.mp3", 2.9),
    ControlClose => ("Close Control Center.mp3", 2.9),
    Screenshot => ("Take Screenshot.mp3", 2.8),
    OptionsOpen => ("Open Option Menu.mp3", 2.1),
    OptionsClose => ("Close Option Menu.mp3", 2.1),
    Dialog => ("Open Dialog.mp3", 2.1),
    Typing => ("Text Input.mp3", 2.1),
    // The old filename predates the comparison with the notification recording.
    Notification => ("PS5_Control_Center.mp3", 2.1),
    Achievement => ("Trophy_Notification.mp3", 0.75),
    Platinum => ("Trophy_Platinum.mp3", 0.27),
    Yes => ("Prompt_Enter.mp3", 0.39),
    No => ("Prompt_Back.mp3", 0.39),

    Move1 => ("classic/ps1/Navigation.mp3", 0.72),
    Select1 => ("classic/ps1/Navigation_Enter.mp3", 0.72),
    Cancel1 => ("classic/ps1/Navigation_Back.mp3", 0.60),
    Move2 => ("classic/ps2/Navigation.mp3", 0.46),
    Select2 => ("classic/ps2/Navigation_Enter.mp3", 0.30),
    Cancel2 => ("classic/ps2/Navigation_Back.mp3", 0.34),
    Move3 => ("classic/ps3/Navigation.mp3", 1.00),
    Select3 => ("classic/ps3/Navigation_Enter.mp3", 1.20),
    Cancel3 => ("classic/ps3/Navigation_Back.mp3", 1.40),
    Move4 => ("classic/ps4/Navigation.mp3", 0.44),
    Select4 => ("classic/ps4/Navigation_Enter.mp3", 0.37),
    Cancel4 => ("classic/ps4/Navigation_Back.mp3", 0.45),

    Panel => ("Change Panel.mp3", 3.6),
    PanelBack => ("Change Panel 2.mp3", 3.6),
    KeyMove => ("Keyboard Move.mp3", 3.2),
    Backspace => ("Backspace.mp3", 2.6),

    // Optional recordings. Never load the retired synthetic WAVs from assets.
    RecordStart => ("record-start.wav", 1.0),
    RecordSaved => ("record-saved.wav", 1.0),
    Error => ("error.wav", 1.0),
    ErrorDialog => ("error-dialog.wav", 1.0),
    ErrorToast => ("error-toast.wav", 1.0),
    Interactive => ("interactive.wav", 1.0),
    Space => ("change-space.wav", 1.0),
    Slider => ("slider.wav", 1.0),
    SwitchOn => ("switch-on.wav", 1.0),
    SwitchOff => ("switch-off.wav", 1.0),
    CheckOn => ("checkbox-on.wav", 1.0),
    CheckOff => ("checkbox-off.wav", 1.0),
    Keyboard => ("keyboard-open.wav", 1.0),
    InvalidText => ("text-error.wav", 1.0),
    Wake => ("wake.wav", 1.0),
    Logout => ("logout.wav", 1.0),
}

impl Cue {
    pub(super) fn max_delay(self) -> Duration {
        Duration::from_millis(match self {
            Self::Home => 950,
            Self::Peripherals => 450,
            Self::Wake => 1500,
            _ => 250,
        })
    }

    pub(super) fn local_only(self) -> bool {
        self.asset().0.ends_with(".wav")
    }

    pub(super) fn path(self, root: &Path) -> PathBuf {
        if self.local_only() {
            return root.join("state/sfx").join(self.asset().0);
        }
        root.join("assets/sfx").join(self.asset().0)
    }

    pub(super) fn source(self, root: &Path) -> (PathBuf, f32) {
        // Retain existing user overrides, including their original gain.
        let name = match self {
            Self::Panel => Some("change-panel.wav"),
            Self::PanelBack => Some("change-panel-2.wav"),
            Self::KeyMove => Some("keyboard-move.wav"),
            Self::Backspace => Some("backspace.wav"),
            Self::Notification => Some("notification.wav"),
            Self::Achievement => Some("achievement.wav"),
            Self::Platinum => Some("platinum.wav"),
            _ => None,
        };
        if let Some(file) = name {
            let path = root.join("state/sfx").join(file);
            if path.is_file() {
                return (path, 1.0);
            }
        }
        (self.path(root), self.asset().1)
    }

    pub(in crate::home) fn switch(on: bool) -> Self {
        if on {
            Self::SwitchOn
        } else {
            Self::SwitchOff
        }
    }

    pub(super) fn fallback(self) -> Option<Self> {
        use Cue::*;
        Some(match self {
            // Prefer short recorded cues to a full confirmation on repeated
            // adjustments. Each step still honors a local recording first.
            CheckOn => SwitchOn,
            CheckOff => SwitchOff,
            Space | SwitchOn => Panel,
            SwitchOff => PanelBack,
            Slider => KeyMove,
            KeyMove | Move1 | Move2 | Move3 | Move4 => Move,
            Logout | Panel | Yes | Select1 | Select2 | Select3 | Select4 => Select,
            PanelBack | No | Cancel1 | Cancel2 | Cancel3 | Cancel4 => Cancel,
            Interactive => Peripherals,
            Keyboard => Dialog,
            Backspace => Typing,
            ErrorDialog | ErrorToast | InvalidText => Error,
            Error => Notification,
            Platinum => Achievement,
            _ => return None,
        })
    }

    pub(super) fn profile(self, index: usize) -> Self {
        use Cue::*;
        match self {
            Move => [Move, Move1, Move2, Move3, Move4][index],
            Select => [Select, Select1, Select2, Select3, Select4][index],
            Cancel => [Cancel, Cancel1, Cancel2, Cancel3, Cancel4][index],
            _ => self,
        }
    }

    pub(super) fn tick(self) -> bool {
        matches!(
            self,
            Self::Move
                | Self::Move1
                | Self::Move2
                | Self::Move3
                | Self::Move4
                | Self::Typing
                | Self::Slider
                | Self::KeyMove
                | Self::Backspace
        )
    }
}
