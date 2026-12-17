//! Contextual cards above the dock. Focus follows the source, never its
//! position in the row, so a player exiting cannot turn Select into Stop.
use super::*;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(in crate::home) enum LiveCard {
    Game,
    Music,
    Recording,
}

use LiveCard::*;

impl Home {
    fn sources(&self) -> impl Iterator<Item = LiveCard> + Clone {
        [
            self.control_game.as_ref().map(|_| Game),
            self.services.media.as_ref().map(|_| Music),
            self.recording_manual.then_some(Recording),
        ]
        .into_iter()
        .flatten()
    }

    pub(in crate::home) fn live_focus(&self) -> Option<LiveCard> {
        self.live_card
            .filter(|&card| self.sources().any(|source| source == card))
    }

    fn live_rects(&self, layout: Layout) -> impl Iterator<Item = (LiveCard, Rect)> {
        let active = self.live_focus();
        let sources = self.sources();
        let n = sources.clone().count() as f64;
        let expanded = active.is_some();
        // Leave ten pixels for the outer focus ring within the cached panel.
        let pitch = 560.;
        let mut left = (DESIGN_WIDTH - n * pitch) / 2. + 16.;
        if expanded {
            left -= 62.;
        }
        sources.map(move |source| {
            let focused = active == Some(source);
            let width = pitch - 32. + if focused { 124. } else { 0. };
            let height = if focused {
                640.
            } else if expanded {
                480.
            } else {
                133.
            };
            let rect = Rect(left, layout.y(1560. - height), width, layout.y(height));
            left += width + 32.;
            (source, rect)
        })
    }

    pub(super) fn live_top(&self, layout: Layout) -> f64 {
        self.live_rects(layout)
            .map(|(_, r)| r.1 - 14.)
            .fold(layout.height, f64::min)
    }

    pub(super) fn click_live(&mut self, layout: Layout, x: f64, y: f64) -> Option<HomeAction> {
        let (card, _) = self.live_rects(layout).find(|(_, rect)| rect.contains(x, y))?;
        if self.live_focus() == Some(card) {
            return Some(self.activate_live(card));
        }
        self.live_card = Some(card);
        self.panel_opened = Some(Instant::now());
        self.changed();
        Some(HomeAction::None)
    }

    pub(super) fn focus_nearest(&mut self) {
        if self.live_focus().is_some() {
            return;
        }
        let layout = Layout {
            height: self.view_height,
        };
        let x = layout.control_center(self.control).0;
        self.live_card = self
            .live_rects(layout)
            .min_by_key(|(_, r)| (x - (r.0 + r.2 * 0.5)).abs() as u32)
            .map(|(card, _)| card);
        if self.live_card.is_some() {
            self.panel_opened = Some(Instant::now());
        }
    }

    pub(super) fn step_live(&mut self, previous: bool) {
        let Some(active) = self.live_focus() else { return };
        let Some(index) = self.sources().position(|card| card == active) else {
            return;
        };
        let target = if previous {
            index.saturating_sub(1)
        } else {
            index + 1
        };
        let next = self.sources().nth(target);
        if next.is_some() {
            self.live_card = next;
        }
    }

    pub(super) fn activate_live(&mut self, card: LiveCard) -> HomeAction {
        match card {
            Game => HomeAction::ToggleControl,
            Music => {
                self.open_panel(Panel::Music);
                HomeAction::None
            }
            Recording => HomeAction::Recording(crate::recording::RecordingAction::Manual),
        }
    }

    pub(in crate::home) fn live_second(&self) -> u64 {
        if self.control_panel.is_some() || self.editing_dock.is_some() {
            return 0;
        }
        self.recording_since.map_or(0, |start| start.elapsed().as_secs())
    }

    pub(super) fn paint_live(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let active = self.live_focus();
        let u = (layout.height / 1800.).min(1.);
        for (card, rect @ Rect(x, y, w, h)) in self.live_rects(layout) {
            let focused = active == Some(card);
            let expanded = active.is_some();
            let (heading, title, detail, action, icon) = match card {
                Game => {
                    let game = self
                        .games
                        .iter()
                        .find(|e| Some(&e.id) == self.control_game.as_ref());
                    let name = game.map_or("Current game", |g| g.label.as_str());
                    let progress = self.control_achievements();
                    (
                        "Playing",
                        name.to_owned(),
                        progress.unwrap_or_default(),
                        "Return to game",
                        Control::Controller,
                    )
                }
                Music => {
                    let Some(media) = &self.services.media else {
                        continue;
                    };
                    (
                        if media.playing { "Now Playing" } else { "Paused" },
                        media.title.clone(),
                        media.artist.clone(),
                        "Playback controls",
                        Control::Music,
                    )
                }
                Recording => {
                    let t = self.live_second();
                    (
                        "Recording",
                        format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60),
                        "Screen capture".into(),
                        "Stop and save",
                        Control::Create,
                    )
                }
            };
            self.paint_card(cr, x, y, w, h)?;
            cr.save()?;
            super::super::rounded(cr, x, y, w, h, 30.);
            cr.clip();
            let mut artwork = false;
            if card == Game && expanded {
                let hero = self
                    .games
                    .iter()
                    .find(|e| Some(&e.id) == self.control_game.as_ref())
                    .and_then(|g| g.hero.clone().or_else(|| g.image.clone()));
                if let Some(art) = hero.and_then(|path| self.art(&path)) {
                    super::super::image(cr, &art, (x, y, w, h), true)?;
                    artwork = true;
                }
            }
            if expanded {
                let gradient = LinearGradient::new(x, y, x, y + h);
                let tint = match card {
                    Game => (0.1, 0.32, 0.28),
                    Recording => (0.43, 0.08, 0.13),
                    Music => (0.18, 0.2, 0.47),
                };
                if artwork {
                    gradient.add_color_stop_rgba(0., 0., 0., 0., 0.7);
                    gradient.add_color_stop_rgba(0.29, 0., 0., 0., 0.08);
                } else {
                    gradient.add_color_stop_rgb(0., tint.0, tint.1, tint.2);
                }
                gradient.add_color_stop_rgba(0.63, 0.03, 0.04, 0.057, 0.87);
                gradient.add_color_stop_rgb(1., 0.03, 0.04, 0.057);
                cr.set_source(gradient)?;
                cr.paint()?;
                if !artwork {
                    if let Some(art) = self.art(&self.asset(icon.icon())) {
                        let side = h * 0.26;
                        super::super::image(
                            cr,
                            &art,
                            (x + (w - side) * 0.5, y + h * 0.23, side, side),
                            false,
                        )?;
                    }
                }
            }
            let inset = 32.;
            let text_y = if expanded { y + h * 0.66 } else { y + h * 0.76 };
            let heading_y = y + layout.y(if expanded { 64. } else { 49. });
            let extra = if card == Recording {
                cr.arc(
                    x + inset + 10. * u,
                    heading_y - 10. * u,
                    10. * u,
                    0.,
                    std::f64::consts::TAU,
                );
                cr.set_source_rgb(1., 0.16, 0.24);
                cr.fill()?;
                34. * u
            } else {
                0.
            };
            label(
                cr,
                heading,
                (x + inset + extra, heading_y),
                30. * u,
                500,
                ON_PANEL,
                Align::Left,
            );
            super::super::native::short_label(
                cr,
                &title,
                (x + inset, text_y),
                w - inset * 2.,
                if expanded { 41. * u } else { 35. * u },
                600,
            );
            if expanded {
                super::super::native::short_label(
                    cr,
                    &detail,
                    (x + inset, text_y + layout.y(52.)),
                    w - inset * 2.,
                    29. * u,
                    400,
                );
            }
            if focused {
                let button_h = layout.y(84.);
                let top = y + h - button_h - layout.y(34.);
                super::super::rounded(cr, x + inset, top, w - 2. * inset, button_h, button_h * 0.5);
                cr.set_source_rgb(0.94, 0.95, 0.98);
                cr.fill()?;
                label(
                    cr,
                    action,
                    (x + w / 2., top + button_h / 2. + 11. * u),
                    32. * u,
                    600,
                    ON_WHITE,
                    Align::Center,
                );
            }
            cr.restore()?;
            if focused {
                super::super::focus_sheen::mark(cr, rect, 30.);
                self.focus_ring(cr, Rect(x - 7., y - 7., w + 14., h + 14.), 37., 4., 1.)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_row_remembers_dock_and_unwinds_details_before_returning() {
        let mut home = Home::new_before_catalog();
        home.control = 1;
        home.control_game = Some("123".into());
        home.services.media = Some(Default::default());
        home.recording_manual = true;
        home.press_control(Keysym::Up);
        assert_eq!(home.live_focus(), Some(Game));
        home.press_control(Keysym::Left);
        assert_eq!(home.live_focus(), Some(Game));
        home.press_control(Keysym::Right);
        home.press_control(Keysym::Return);
        assert_eq!(home.control_panel, Some(Panel::Music));
        home.press_control(Keysym::Escape);
        assert_eq!(home.live_focus(), Some(Music));
        for _ in 0..2 {
            home.press_control(Keysym::Right);
        }
        assert_eq!(home.live_focus(), Some(Recording));
        assert!(matches!(
            home.press_control(Keysym::Return),
            HomeAction::Recording(crate::recording::RecordingAction::Manual)
        ));
        home.press_control(Keysym::Down);
        assert_eq!(home.live_focus(), None);
        assert_eq!(home.control, 1);
        assert!(matches!(
            home.press_control(Keysym::Escape),
            HomeAction::ToggleControl
        ));
    }

    #[test]
    fn losing_the_player_never_activates_the_next_card() {
        let mut home = Home::new_before_catalog();
        home.services.media = Some(Default::default());
        home.recording_manual = true;
        home.press_control(Keysym::Up);
        assert_eq!(home.live_focus(), Some(Music));
        home.services.media = None;
        assert!(matches!(home.press_control(Keysym::Return), HomeAction::None));
        assert_eq!(home.live_focus(), None);
        assert!(home.recording_manual);
    }

    #[test]
    fn expanded_cards_fit_the_compositor_strip_and_share_a_baseline() {
        let mut home = Home::new_before_catalog();
        home.control_game = Some("123".into());
        home.services.media = Some(Default::default());
        home.recording_manual = true;
        for height in [1215., 1620., 1800.] {
            let layout = Layout { height };
            for focus in [None, Some(Game), Some(Music), Some(Recording)] {
                home.live_card = focus;
                let mut last = 480.;
                for (_, Rect(x, y, w, h)) in home.live_rects(layout) {
                    assert!(x - 10. >= last && x + w + 10. <= 2340.);
                    assert!(y - 10. >= home.live_top(layout));
                    assert!((y + h - layout.y(1560.)).abs() < 0.01);
                    last = x + w;
                }
            }
        }
    }
}
