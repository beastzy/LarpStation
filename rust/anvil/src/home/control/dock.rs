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

    fn hidden_center(&self, layout: Layout, index: usize) -> (f64, f64) {
        (
            layout
                .control_center(index - self.dock_count(), CONTROL.len() - self.dock_count())
                .0,
            layout.y(1396.),
        )
    }

    pub(super) fn click_dock_editor(&mut self, layout: Layout, x: f64, y: f64) {
        let n = self.dock_count();
        for index in n..CONTROL.len() {
            let (cx, cy) = self.hidden_center(layout, index);
            if (x - cx).hypot(y - cy) <= layout.y(72.) {
                self.hidden_cursor = Some(index);
                self.edit_dock(Keysym::Return);
                return;
            }
        }
        if let Some(i) = (1..n - 1).find(|&i| layout.control_cell(i, n).contains(x, y)) {
            self.hidden_cursor = None;
            self.control = i;
            self.edit_dock(Keysym::Down);
        } else if Self::edit_hint(layout).contains(x, y) {
            self.edit_dock(Keysym::Menu);
        } else {
            self.edit_dock(Keysym::Escape);
        }
    }

    pub(super) fn paint_dock_editor(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let r @ Rect(_, y, _, _) = Self::edit_hint(layout);
        paint_hub_panel(cr, r, 32.)?;
        let n = self.dock_count();
        let title = self
            .hidden_cursor
            .map_or("Hidden Controls", |i| self.dock[i].caption());
        label(
            cr,
            title,
            (1440., y + layout.y(65.)),
            layout.y(40.),
            600,
            ON_PANEL,
            Align::Center,
        );
        if n == CONTROL.len() {
            label(
                cr,
                "All controls are visible",
                (1440., layout.y(1413.)),
                layout.y(35.),
                400,
                ON_PANEL,
                Align::Center,
            );
        }
        for index in n..CONTROL.len() {
            let (x, y) = self.hidden_center(layout, index);
            let selected = self.hidden_cursor == Some(index);
            let radius = layout.y(61.);
            if selected {
                cr.arc(x, y, radius, 0., std::f64::consts::TAU);
                cr.set_source_rgb(0.94, 0.95, 0.98);
                cr.fill()?;
                let d = radius + layout.y(7.);
                self.focus_ring(cr, Rect(x - d, y - d, d * 2., d * 2.), d)?;
            }
            cr.save()?;
            cr.translate(x, y);
            let scale = layout.y(0.74);
            cr.scale(scale, scale);
            self.paint_control_icon(cr, self.dock[index], selected)?;
            cr.restore()?;
        }
        let hint = if self.hidden_cursor.is_some() {
            "← → Choose     Select to restore     ↓ Dock     Options to save     Back to cancel"
        } else if n == 2 {
            "↑ Hidden controls     Select to save     Back to cancel"
        } else {
            "← → Move     ↓ Hide     ↑ Hidden controls     Select to save     Back to cancel"
        };
        label(
            cr,
            hint,
            (1440., layout.y(1520.)),
            layout.y(33.),
            450,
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
