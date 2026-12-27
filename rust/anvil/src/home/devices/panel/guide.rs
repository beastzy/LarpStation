//! Present the existing Bluetooth model inside Control Center. Device discovery,
//! confirmation, cancellation and pairing use the same state machine as Settings.
use super::{Panel, Prompt};
use crate::home::{
    control::sheet::{self, ROWS},
    native::{ellipsized, short_label, tab_label},
    visual::Rect,
    Home, Keysym,
};
use cairo::{Context, Error};
const BACK: Rect = Rect(0., 545., 135., 78.);
const FORGET: Rect = Rect(791., 545., 201., 78.);
const CONFIRM: Rect = Rect(326., 324., 344., 80.);
const WHITE: (f64, f64, f64) = (1., 1., 1.);

impl Panel {
    fn guide_start(&self) -> usize {
        self.index.saturating_sub(ROWS - 1)
    }
    pub(in crate::home::devices) fn click_guide(&mut self, x: f64, y: f64) -> bool {
        if BACK.contains(x, y) || !Rect(0., 0., 996., sheet::BLUETOOTH).contains(x, y) {
            return self.press(Keysym::Escape);
        }
        if self.prompt.is_some() {
            if CONFIRM.contains(x, y) {
                self.select(false);
            }
        } else if !self.locked() {
            if self.can_forget() && FORGET.contains(x, y) {
                self.select(true);
            } else if let Some(slot) = (0..ROWS)
                .find(|&slot| sheet::row(slot).contains(x, y) && self.guide_start() + slot <= self.list.len())
            {
                self.index = self.guide_start() + slot;
                self.select(false);
            }
        }
        false
    }
    pub(in crate::home::devices) fn paint_guide(&self, cr: &Context, home: &Home) -> Result<(), Error> {
        if let Some(prompt) = &self.prompt {
            let (msg, button) = match prompt {
                Prompt::Device(action) => (action.question().to_owned(), action.button()),
                Prompt::Compare(code, _) => (
                    format!("Does this code match your accessory?    {code}"),
                    "Matches",
                ),
            };
            if let Some(r) = self.selected() {
                short_label(cr, &r.name, (7., 183.), 980., 31., 630);
            }
            short_label(cr, &msg, (7., 248.), 980., 27., 480);
            sheet::tile(cr, home, CONFIRM, true, 40.)?;
            tab_label(cr, button, (498., 364.), 27., 620, WHITE);
        } else {
            let start = self.guide_start();
            for (slot, i) in (start..=self.list.len()).take(ROWS).enumerate() {
                let rect @ Rect(x, y, _, _) = sheet::row(slot);
                sheet::tile(cr, home, rect, !self.locked() && i == self.index, 19.)?;
                if i == 0 {
                    short_label(cr, "Find Nearby Accessories", (x + 26., y + 50.), 920., 27., 590);
                } else {
                    let r = &self.list[i - 1];
                    short_label(cr, &r.name, (x + 26., y + 50.), 511., 27., 560);
                    ellipsized(
                        cr,
                        &r.detail,
                        (x + 553., y + 49.),
                        404.,
                        22.,
                        470,
                        if r.active { 1. } else { 0.76 },
                    );
                }
            }
        }
        cr.set_source_rgba(1., 1., 1., 0.27);
        cr.rectangle(0., 526., 996., 1.3);
        cr.fill()?;
        BACK.fill(cr, 39., (1., 1., 1., 0.13))?;
        tab_label(cr, "Back", (67., 584.), 25., 560, WHITE);
        let forget = self.prompt.is_none() && self.can_forget() && !self.locked();
        if forget {
            FORGET.fill(cr, 39., (1., 1., 1., 0.13))?;
            tab_label(cr, "Forget", (891., 584.), 25., 560, WHITE);
        }
        ellipsized(
            cr,
            &self.note,
            (160., 592.),
            if forget { 608. } else { 830. },
            22.,
            470,
            0.84,
        );
        Ok(())
    }
}
