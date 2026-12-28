//! Match physical button positions on the device that most recently navigated.
use super::Home;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Style {
    Keyboard,
    PlayStation,
    Xbox,
    Nintendo,
}

pub(super) struct Keys {
    pub confirm: &'static str,
    pub back: &'static str,
    pub west: &'static str,
    pub north: &'static str,
    pub left: &'static str,
    pub right: &'static str,
    pub edit: &'static str,
    pub showcase: &'static str,
}

impl Home {
    pub(crate) fn controller_prompts(&mut self, vendor: u16) {
        self.set_prompt_style(match vendor {
            0x054c => Style::PlayStation,
            0x057e => Style::Nintendo,
            _ => Style::Xbox,
        });
    }

    pub(super) fn set_prompt_style(&mut self, style: Style) {
        if self.prompt_style != style {
            self.prompt_style = style;
            // Invalidate legends without triggering sound or a new selection.
            self.version = self.version.wrapping_add(1);
        }
    }

    pub(super) fn prompts(&self) -> Keys {
        let [mut confirm, mut back, west, north, left, right, edit, showcase] = match self.prompt_style {
            Style::Keyboard => ["Enter", "Esc", "F8", "F6", "⇧Tab", "Tab", "F10", "F9"],
            Style::PlayStation => ["×", "○", "□", "△", "L1", "R1", "R3", "L3"],
            Style::Xbox => ["A", "B", "X", "Y", "LB", "RB", "RS", "LS"],
            Style::Nintendo => ["B", "A", "Y", "X", "L", "R", "RS", "LS"],
        };
        if self.swap_confirm && self.prompt_style != Style::Keyboard {
            std::mem::swap(&mut confirm, &mut back);
        }
        Keys {
            confirm,
            back,
            west,
            north,
            left,
            right,
            edit,
            showcase,
        }
    }
}

#[test]
fn hints_follow_last_device_and_confirm_mapping() {
    let mut home = Home::new_before_catalog();
    home.swap_confirm = false;
    for (vendor, confirm, back, west) in [
        (0x054c, "×", "○", "□"),
        (0x3537, "A", "B", "X"),
        (0x057e, "B", "A", "Y"),
    ] {
        home.controller_prompts(vendor);
        let pad = home.prompts();
        assert_eq!((pad.confirm, pad.back, pad.west), (confirm, back, west));
    }
    home.swap_confirm = true;
    assert_eq!(home.prompts().confirm, "A");
    home.press(super::Keysym::Right);
    assert_eq!(home.prompts().confirm, "Enter");
    assert_eq!(home.prompts().back, "Esc");
}
