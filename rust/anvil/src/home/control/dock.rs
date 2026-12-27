use super::*;

impl Home {
    // Home and Power anchor the visible row. The suffix after Power is the
    // hidden tray, so a single order always accounts for every control once.
    pub(in crate::home) fn dock_count(&self) -> usize {
        self.dock.iter().position(|&c| c == Control::Power).unwrap() + 1
    }

    pub(super) fn edit_dock(&mut self, sym: Keysym) {
        let count = self.dock_count();
        let hidden = self.hidden_cursor;
        match sym {
            Keysym::Escape => self.cancel_dock_edit(),
            Keysym::Up if count < CONTROL.len() => self.hidden_cursor = Some(hidden.unwrap_or(count)),
            Keysym::Down if hidden.is_some() => self.hidden_cursor = None,
            Keysym::Down if self.control > 0 && self.control < count - 1 => {
                self.dock[self.control..count].rotate_left(1);
                self.control = self.control.min(count.saturating_sub(3).max(1));
            }
            Keysym::Left | Keysym::Right => {
                let delta = if sym == Keysym::Left { -1 } else { 1 };
                if let Some(index) = hidden {
                    self.hidden_cursor = Some(bounded(index, delta, CONTROL.len()).max(count));
                } else if count > 2 {
                    let next = bounded(self.control, delta, count).clamp(1, count - 2);
                    self.dock.swap(self.control, next);
                    self.control = next;
                }
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space if hidden.is_some() => {
                self.dock[self.control..=hidden.unwrap()].rotate_right(1);
                self.hidden_cursor = None;
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space | Keysym::Menu => {
                let order = self.dock.map(Control::icon).join(" ");
                let order = if count < CONTROL.len() {
                    format!("dock-v2 {order}")
                } else {
                    order
                };
                self.hidden_cursor = None;
                self.editing_dock = None;
                self.persist_setting("control_order", &order);
            }
            _ => return,
        }
        self.changed();
    }

    fn hidden_center(&self, index: usize) -> f64 {
        let offset = (index - self.dock_count()) as f64 - (CONTROL.len() - self.dock_count() - 1) as f64 / 2.;
        rail::WIDTH / 2. + offset * 121.
    }

    pub(super) fn click_dock_editor(&mut self, layout: Layout, x: f64, y: f64) {
        let n = self.dock_count();
        let (u, v) = sheet::local(layout, sheet::EDIT, x, y);
        for index in n..CONTROL.len() {
            if (u - self.hidden_center(index)).hypot(v - 168.) <= 59. {
                self.hidden_cursor = Some(index);
                self.edit_dock(Keysym::Return);
                return;
            }
        }
        if let Some(i) = (1..n - 1).find(|&i| layout.control_cell(i, n).contains(x, y)) {
            self.hidden_cursor = None;
            self.control = i;
            self.edit_dock(Keysym::Down);
        } else if Rect(0., 0., rail::WIDTH, sheet::EDIT).contains(u, v) {
            self.edit_dock(Keysym::Menu);
        } else {
            self.edit_dock(Keysym::Escape);
        }
    }

    pub(super) fn paint_dock_editor(&mut self, cr: &Context) -> Result<(), cairo::Error> {
        let n = self.dock_count();
        let title = self
            .hidden_cursor
            .map_or("Hidden Controls", |i| self.dock[i].caption());
        self.heading(
            cr,
            self.hidden_cursor.map_or(Control::Home, |i| self.dock[i]).icon(),
            title,
            &format!("{} hidden", CONTROL.len() - n),
        )?;
        if n == CONTROL.len() {
            crate::home::native::tab_label(
                cr,
                "All controls are visible",
                (498., 170.),
                29.,
                480,
                sheet::DIM,
            );
        }
        for index in n..CONTROL.len() {
            let x = self.hidden_center(index);
            let selected = self.hidden_cursor == Some(index);
            sheet::tile(cr, self, Rect(x - 48., 120., 96., 96.), selected, 48.)?;
            cr.save()?;
            cr.translate(x, 168.);
            cr.scale(0.58, 0.58);
            self.paint_control_icon(cr, self.dock[index], false)?;
            cr.restore()?;
        }
        let hint = if self.hidden_cursor.is_some() {
            "← →  Choose     Select  Restore     ↓  Dock     Options  Save     Back  Cancel"
        } else if n == 2 {
            "↑  Hidden controls     Select  Save     Back  Cancel"
        } else {
            "← →  Move     ↓  Hide     ↑  Hidden controls     Select  Save     Back  Cancel"
        };
        sheet::footer(cr, sheet::EDIT, "Customize Control Center", hint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_and_restore_every_optional_control_without_losing_the_anchors() {
        let mut h = Home::new_before_catalog();
        h.dock = CONTROL;
        h.toggle_control();
        h.control = 1;
        h.press_control(Keysym::Menu);
        for _ in 0..10 {
            h.press_control(Keysym::Down);
        }
        assert_eq!(&h.dock[..h.dock_count()], &[Control::Home, Control::Power]);
        let text = format!("dock-v2 {}", h.dock.map(Control::icon).join(" "));
        assert_eq!(parse_order(&text), Some(h.dock));
        h.press_control(Keysym::Up);
        h.press_control(Keysym::Right);
        let restore = h.dock[h.hidden_cursor.unwrap()];
        h.press_control(Keysym::Return);
        assert_eq!(h.dock[h.control], restore);
        assert_eq!(h.dock_count(), 3);
        h.press_control(Keysym::Escape);
        assert_eq!(h.dock, CONTROL);
        assert_eq!(h.control, 1);
    }
}
