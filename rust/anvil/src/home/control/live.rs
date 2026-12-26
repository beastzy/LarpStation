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

    pub(in crate::home) fn showing_live_cards(&self) -> bool {
        self.control_power.is_none()
            && self.control_panel.is_none()
            && self.editing_dock.is_none()
            && self.sources().next().is_some()
    }

    fn live_growth(&self, now: Instant) -> [f64; 3] {
        let mut target = [0.; 3];
        if let Some(card) = self.live_focus() {
            target[card as usize] = 1.;
        }
        if let Some((start, from)) = self.live_motion.filter(|_| !self.reduced_motion) {
            let t = (now.saturating_duration_since(start).as_secs_f64() / 0.22).min(1.);
            for (growth, old) in target.iter_mut().zip(from) {
                *growth += (old - *growth) * (1. - t).powi(3);
            }
        }
        target
    }

    pub(in crate::home) fn live_moving(&self, now: Instant) -> bool {
        !self.reduced_motion
            && self.showing_live_cards()
            && self
                .live_motion
                .is_some_and(|(start, _)| now.saturating_duration_since(start).as_millis() < 220)
    }

    pub(super) fn select_live(&mut self, target: Option<LiveCard>) {
        if self.live_card != target {
            let now = Instant::now();
            self.live_motion = Some((now, self.live_growth(now)));
            self.live_card = target;
        }
    }

    pub(in crate::home) fn live_rects(
        &self,
        layout: Layout,
        now: Option<Instant>,
    ) -> impl Iterator<Item = (LiveCard, Rect)> {
        // Keep a common baseline. Only the selected card grows, displacing later cards.
        let growth = now.map(|t| self.live_growth(t));
        let active = self.live_focus();
        let mut left = 126.;
        self.sources().map(move |card| {
            let t = growth.map_or_else(|| f64::from(active == Some(card)), |g| g[card as usize]);
            let width = 547.5 + 121.5 * t;
            let height = layout.y(675. + 130. * (5. / 3.) * t);
            let rect = Rect(left, layout.y(1512.) - height, width, height);
            left += width + 27.;
            (card, rect)
        })
    }

    pub(super) fn live_top(&self, layout: Layout) -> f64 {
        self.live_rects(layout, None)
            .map(|(_, r)| r.1 - 14.)
            .fold(layout.height, f64::min)
    }

    pub(super) fn click_live(&mut self, layout: Layout, x: f64, y: f64) -> Option<HomeAction> {
        let (card, _) = self
            .live_rects(layout, Some(Instant::now()))
            .find(|(_, rect)| rect.contains(x, y))?;
        if self.live_focus() == Some(card) {
            return Some(self.activate_live(card));
        }
        self.select_live(Some(card));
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
        let x = layout.control_center(self.control, self.dock_count()).0;
        let next = self
            .live_rects(layout, None)
            .min_by_key(|(_, r)| (x - (r.0 + r.2 * 0.5)).abs() as u32)
            .map(|(card, _)| card);
        self.select_live(next);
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
            self.select_live(next);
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
        if self.control_panel == Some(Panel::Music) {
            return self.services.media.as_ref().and_then(|m| m.spotify.as_ref())
                .map_or(0, |track| track.position);
        }
        if self.control_panel.is_some() || self.editing_dock.is_some() {
            return 0;
        }
        self.recording_since.map_or(0, |start| start.elapsed().as_secs())
    }

    pub(super) fn paint_live(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let cards: Vec<_> = self.live_rects(layout, None).collect();
        for (card, rect) in cards {
            self.paint_live_card(cr, layout, card, rect, false)?;
        }
        Ok(())
    }

    pub(in crate::home) fn paint_live_card(
        &mut self,
        cr: &Context,
        layout: Layout,
        card: LiveCard,
        Rect(x, y, w, h): Rect,
        preview: bool,
    ) -> Result<(), cairo::Error> {
        let active = self.live_focus();
        let u = (layout.height / 1800.).min(1.);
        let focused = active == Some(card);
        let (heading, title, detail, action, icon) = match card {
            Game => {
                let game = self
                    .games
                    .iter()
                    .find(|e| Some(&e.id) == self.control_game.as_ref());
                let name = game.map_or("Current game", |g| g.label.as_str());
                if let Some(goal) = self.control_goal() {
                    (
                        if goal.earned == Some(true) {
                            "Goal achieved"
                        } else {
                            "Pinned achievement"
                        },
                        goal.title.clone(),
                        goal.description.clone(),
                        "Return to game",
                        Control::Accessories.icon(),
                    )
                } else {
                    (
                        "Playing",
                        name.to_owned(),
                        self.control_achievements().unwrap_or_default(),
                        "Return to game",
                        Control::Accessories.icon(),
                    )
                }
            }
            Music => {
                let Some(media) = &self.services.media else {
                    return Ok(());
                };
                (
                    match (media.spotify.is_some(), media.playing) {
                        (true, true) => "Spotify",
                        (true, false) => "Spotify · Paused",
                        (false, true) => "Now Playing",
                        (false, false) => "Paused",
                    },
                    media.title.clone(),
                    media.artist.clone(),
                    "Playback controls",
                    Control::Music.icon(),
                )
            }
            Recording => {
                let t = self.live_second();
                (
                    "Recording",
                    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60),
                    "Screen capture".into(),
                    "Stop and save",
                    CAPTURE_ICON,
                )
            }
        };
        self.paint_card(cr, x, y, w, h)?;
        cr.save()?;
        super::super::rounded(cr, x, y, w, h, 30.);
        cr.clip();
        let cover = match card {
            Game if preview => None,
            Game => self
                .games
                .iter()
                .find(|e| Some(&e.id) == self.control_game.as_ref())
                .and_then(|g| g.hero.clone().or_else(|| g.image.clone()))
                .and_then(|path| self.art(&path)),
            Music => self.album_cover.clone(),
            Recording => None,
        };
        let artwork = cover.is_some();
        if let Some(art) = cover {
            super::super::image(cr, &art, (x, y, w, h), true)?;
        }
        {
            let gradient = LinearGradient::new(x, y, x, y + h);
            let tint = match card {
                Game => (0.1, 0.32, 0.28),
                Recording => (0.43, 0.08, 0.13),
                Music => {let (r,g,b)=self.music_accent();(r*0.45,g*0.45,b*0.45)},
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
            if !artwork && !preview {
                if let Some(art) = self.art(&self.asset(icon)) {
                    let side = h * 0.26;
                    super::super::image(cr, &art, (x + (w - side) * 0.5, y + h * 0.23, side, side), false)?;
                }
            }
        }
        let inset = 32.;
        let goal = card == Game && self.control_goal().is_some();
        let text_y = y + h * if goal && focused {
            0.59
        } else if focused {
            0.68
        } else {
            0.93
        };
        if goal {
            cr.set_source_rgb(1., 1., 1.);
            super::super::hubs::paint_goal_icon(cr, x + inset, y + layout.y(30.), 52. * u)?;
            if let Some(counts) = self.control_achievements() {
                label(
                    cr,
                    &counts,
                    (x + w - inset, y + layout.y(68.)),
                    28. * u,
                    500,
                    ON_PANEL,
                    Align::Right,
                );
            }
        }
        let heading_y = text_y - layout.y(70.);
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
        super::super::native::short_label(cr, &title, (x + inset, text_y), w - inset * 2., 43. * u, 600);
        if focused {
            if goal {
                super::super::native::bounded_label(
                    cr,
                    &detail,
                    (x + w / 2., y + h * 0.72),
                    w - inset * 2.,
                    29. * u,
                    3,
                );
            } else {
                super::super::native::short_label(
                    cr,
                    &detail,
                    (x + inset, text_y + layout.y(52.)),
                    w - inset * 2.,
                    29. * u,
                    400,
                );
            }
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
            self.focus_ring(cr, Rect(x - 7., y - 7., w + 14., h + 14.), 37.)?;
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
        // The second dock control is closest to the second card on the left-aligned row.
        assert_eq!(home.live_focus(), Some(Music));
        home.press_control(Keysym::Left);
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
    fn focus_animation_keeps_the_card_bottom_fixed_at_every_refresh() {
        let mut home = Home::new_before_catalog();
        home.control_game = Some("123".into());
        home.services.media = Some(Default::default());
        home.reduced_motion = false;
        home.select_live(Some(Game));
        let start = home.live_motion.unwrap().0;
        let layout = Layout { height: 1620. };
        for hz in [60, 90, 120, 144, 240] {
            let mut last = 0.;
            for i in 0..=hz / 4 {
                let now = start + std::time::Duration::from_secs_f64(i as f64 / hz as f64);
                let mut row = home.live_rects(layout, Some(now));
                let Rect(x, y, w, h) = row.next().unwrap().1;
                let peer = row.next().unwrap().1;
                assert!(h >= last);
                assert!((y + h - 1360.8).abs() < 0.01);
                assert!((peer.0 - x - w - 27.).abs() < 0.01);
                last = h;
            }
            assert!((last / 1.5 - 535.).abs() < 0.01);
        }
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
                let mut last = 0.;
                for (_, Rect(x, y, w, h)) in home.live_rects(layout, None) {
                    assert!(x - 10. >= last && x + w + 10. <= 2340.);
                    assert!(y - 10. >= home.live_top(layout));
                    assert!((y + h - layout.y(1512.)).abs() < 0.01);
                    last = x + w;
                }
            }
        }
    }
}
