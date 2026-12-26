//! Steam goals use the same account snapshot as the Welcome Hub counters.
use super::*;
use crate::home::{
    native::{bounded_label, short_label},
    steam_achievements::Achievement,
};

impl Hubs {
    pub(super) fn goals(&self, game: &str) -> &[Achievement] {
        game.parse()
            .ok()
            .and_then(|app| self.details.get(&app))
            .map_or(&[], |items| items.as_ref())
    }

    pub(super) fn pin(&self, game: &str) -> Option<&str> {
        self.pins
            .get(&(self.account?, game.parse().ok()?))
            .map(String::as_str)
    }

    fn goal_row(&self, account: Option<u32>, game: &str, items: &[Achievement]) -> usize {
        account
            .zip(game.parse().ok())
            .and_then(|id| self.pins.get(&id))
            .and_then(|key| items.iter().position(|item| item.key == *key))
            .or_else(|| items.iter().position(|item| item.earned == Some(false)))
            .unwrap_or(0)
    }

    pub(super) fn restore_goal_focus(&mut self, next: &WelcomeSnapshot) {
        let Some(View::Achievements(entry)) = self.view() else {
            return;
        };
        let items = entry
            .id
            .parse()
            .ok()
            .and_then(|id| next.details.get(&id))
            .map_or(&[][..], |list| list.as_ref());
        self.row = self
            .goals(&entry.id)
            .get(self.row)
            .filter(|_| self.account == next.account)
            .and_then(|old| items.iter().position(|item| item.key == old.key))
            .unwrap_or_else(|| self.goal_row(next.account, &entry.id, items));
    }
}

impl WelcomeSnapshot {
    pub(super) fn unlock_message(&self, previous: &Hubs) -> String {
        for (app, items) in &self.details {
            let Some(old) = previous.details.get(app) else {
                continue;
            };
            if std::sync::Arc::ptr_eq(items, old) {
                continue;
            }
            let locked: std::collections::HashSet<_> = old
                .iter()
                .filter(|item| item.earned == Some(false))
                .map(|item| item.key.as_str())
                .collect();
            let pinned = previous
                .account
                .and_then(|account| previous.pins.get(&(account, *app)));
            if let Some(item) = items
                .iter()
                .filter(|item| item.earned == Some(true) && locked.contains(item.key.as_str()))
                .max_by_key(|item| (pinned == Some(&item.key), item.timestamp))
            {
                return format!("Achievement unlocked · {}", item.title);
            }
        }
        "New Steam achievements earned".into()
    }
}

impl Home {
    pub(in crate::home) fn preview_goal(&mut self) {
        let Some(game) = self.control_game.as_deref() else {
            return;
        };
        if let (Some(account), Ok(app), Some(item)) = (
            self.hubs.account,
            game.parse(),
            self.hubs.goals(game).iter().find(|a| a.earned == Some(false)),
        ) {
            let key = item.key.clone();
            self.hubs.pins.entry((account, app)).or_insert(key);
        }
    }

    pub(super) fn open_goals(&mut self, entry: Entry) {
        let items = self.hubs.goals(&entry.id);
        let row = self.hubs.goal_row(self.hubs.account, &entry.id, items);
        self.open_hub(View::Achievements(entry));
        self.hubs.row = row;
        self.refresh_welcome();
    }

    pub(super) fn toggle_pin(&mut self, game: &str, row: usize) {
        let (Some(account), Ok(app)) = (self.hubs.account, game.parse()) else {
            return;
        };
        let Some(item) = self.hubs.goals(game).get(row) else {
            return;
        };
        let id = (account, app);
        let old = if self.hubs.pin(game) == Some(item.key.as_str()) {
            self.hubs.pins.remove(&id)
        } else if item.earned == Some(false) {
            self.hubs.pins.insert(id, item.key.clone())
        } else {
            return;
        };
        if !self.save_hubs() {
            self.hubs.pins.remove(&id);
            if let Some(old) = old {
                self.hubs.pins.insert(id, old);
            }
            self.notice = Some("Could not save the achievement pin".into());
        } else {
            self.invalidate_activities();
        }
    }

    pub(in crate::home) fn control_goal(&self) -> Option<&Achievement> {
        let game = self.control_game.as_deref()?;
        let key = self.hubs.pin(game)?;
        self.hubs
            .goals(game)
            .iter()
            .find(|a| a.key == key && a.earned.is_some())
    }

    pub(super) fn paint_goals(&self, cr: &Context, entry: &Entry) -> Result<(), cairo::Error> {
        label(cr, "‹ Back", (72., 76.), 22., 500, GREY, Align::Left);
        label(
            cr,
            "Steam Achievements",
            (188., 76.),
            31.,
            350,
            WHITE,
            Align::Left,
        );
        short_label(cr, &entry.label, (72., 154.), 1136., 40., 600);
        let stats = self.achievement_progress(entry);
        label(
            cr,
            &achievement_counts(stats),
            (72., 198.),
            21.,
            400,
            GREY,
            Align::Left,
        );
        let items = self.hubs.goals(&entry.id);
        let Some(current) = items.get(self.hubs.row) else {
            let message = if self.hubs.welcome_pending {
                "Checking Steam…"
            } else if stats.total == Some(0) {
                "No Steam achievements for this game"
            } else {
                "Achievement details unavailable. Launch this game in Steam to sync its local data."
            };
            label(cr, message, (72., 272.), 21., 400, GREY, Align::Left);
            return Ok(());
        };
        let pin = self.hubs.pin(&entry.id);
        let first = self.hubs.row.saturating_sub(6);
        for (offset, item) in items.iter().skip(first).take(7).enumerate() {
            let status = if pin == Some(&item.key) {
                "Pinned"
            } else {
                match item.earned {
                    Some(true) => "Earned",
                    Some(false) => "Locked",
                    None => "Unknown",
                }
            };
            paint_pill(
                cr,
                row_rect(offset),
                &item.title,
                status,
                first + offset == self.hubs.row,
                (item.earned == Some(true)).then_some(WelcomeCard::Achievements),
            )?;
        }
        label(
            cr,
            &format!("{} / {}", self.hubs.row + 1, items.len()),
            (656., 197.),
            18.,
            400,
            GREY,
            Align::Right,
        );
        let panel = Rect(706., 230., 502., 412.);
        paint_hub_panel(cr, panel, 20.)?;
        let earned = current.earned == Some(true);
        if earned {
            cr.set_source_rgb(0.3, 0.95, 0.65);
        } else {
            cr.set_source_rgb(0.92, 0.94, 1.);
        }
        paint_card_icon(cr, WelcomeCard::Achievements, 925., 252., 64.)?;
        bounded_label(cr, &current.title, (957., 365.), 442., 24., 2);
        bounded_label(cr, &current.description, (957., 467.), 434., 18., 4);
        let date = current
            .timestamp
            .and_then(|t| chrono::DateTime::from_timestamp(t.try_into().ok()?, 0));
        let state = match current.earned {
            Some(true) => date
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format("Earned %b %-d, %Y")
                        .to_string()
                })
                .unwrap_or_else(|| "Earned".into()),
            Some(false) => "Locked".into(),
            None => "Waiting for Steam player data".into(),
        };
        label(cr, &state, (957., 555.), 18., 400, GREY, Align::Center);
        let hint = if pin == Some(&current.key) {
            "Select to unpin"
        } else if current.earned != Some(false) {
            ""
        } else if pin.is_some() {
            "Select to replace pinned goal"
        } else {
            "Select to pin in Control Center"
        };
        label(cr, hint, (957., 604.), 21., 600, WHITE, Align::Center);
        if let Some(notice) = &self.notice {
            pill(cr, Rect(72., 655., 1136., 48.), notice, "", false)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(account: u32, earned: bool) -> WelcomeSnapshot {
        let mut state = welcome_snapshot(None, &mut WelcomeCache::default());
        state.account = Some(account);
        state.achievements.insert(
            42,
            GameProgress {
                unlocked: Some(earned as usize),
                total: Some(2),
            },
        );
        let goal = |name: &str, value| Achievement {
            key: name.into(),
            title: name.into(),
            description: String::new(),
            earned: Some(value),
            timestamp: None,
        };
        state.details.insert(
            42,
            vec![goal("First Win", earned), goal("Explorer", false)].into(),
        );
        state
    }

    #[test]
    fn pinned_goal_follows_the_game_and_account_and_returns_to_play() {
        let mut home = Home::new_before_catalog();
        home.root = std::env::temp_dir().join(format!(
            "larpstation-goal-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        home.hubs = Hubs::load(&home.root);
        home.apply_welcome_snapshot(snapshot(7, false));
        home.game_hub(Entry {
            id: "42".into(),
            label: "Game".into(),
            image: None,
            hero: None,
            logo: None,
            description: None,
        });
        for key in [Keysym::Down, Keysym::Down, Keysym::Return] {
            home.press_hubs(key);
        }
        assert!(matches!(home.hubs.view(), Some(View::Achievements(_))));
        home.press_hubs(Keysym::Return);
        assert_eq!(home.hubs.pin("42"), Some("First Win"));
        home.press_hubs(Keysym::Down);
        home.press_hubs(Keysym::Return);
        home.press_hubs(Keysym::Escape);
        assert_eq!(home.hubs.row, 2);
        home.press_hubs(Keysym::Return);
        assert_eq!(home.hubs.row, 1);
        home.press_hubs(Keysym::Escape);
        home.press_hubs(Keysym::Escape);
        home.hubs = Hubs::load(&home.root);
        assert_eq!(home.hubs.pins.len(), 1);
        home.control_game = Some("42".into());
        home.apply_welcome_snapshot(snapshot(8, false));
        assert!(home.control_goal().is_none());
        home.apply_welcome_snapshot(snapshot(7, false));
        assert_eq!(home.control_goal().unwrap().title, "Explorer");
        home.visible = false;
        home.toggle_control();
        home.press_control(Keysym::Up);
        assert!(matches!(
            home.press_control(Keysym::Return),
            HomeAction::ToggleControl
        ));
        assert!(matches!(home.toggle_control(), HomeAction::ResumeControl));
        assert!(!home.visible);
        home.control_game = Some("43".into());
        assert!(home.control_goal().is_none());
        home.toggle_pin("42", 1);
        assert!(Hubs::load(&home.root).pins.is_empty());
        fs::remove_dir_all(&home.root).unwrap();
    }

    #[test]
    fn late_data_restores_the_pin_and_a_reorder_keeps_focus() {
        let mut home = Home::new_before_catalog();
        home.hubs = Hubs::default();
        home.hubs.pins.insert((7, 42), "Explorer".into());
        home.open_goals(Entry {
            id: "42".into(),
            label: "Game".into(),
            image: None,
            hero: None,
            logo: None,
            description: None,
        });
        home.apply_welcome_snapshot(snapshot(7, false));
        assert_eq!(home.hubs.row, 1);
        let mut reordered = snapshot(7, false);
        std::sync::Arc::make_mut(reordered.details.get_mut(&42).unwrap()).reverse();
        home.apply_welcome_snapshot(reordered);
        assert_eq!(home.hubs.row, 0);
        home.apply_welcome_snapshot(snapshot(8, false));
        assert_eq!(home.hubs.row, 0);
        assert!(home.hubs.pin("42").is_none());
    }

    #[test]
    fn only_a_new_unlock_for_the_same_account_is_announced() {
        let mut home = Home::new_before_catalog();
        home.hubs = Hubs::default();
        home.intro.done = true;
        home.do_not_disturb = true;
        home.apply_welcome_snapshot(snapshot(7, true));
        home.apply_welcome_snapshot(snapshot(8, false));
        assert!(home.notifications.is_empty());
        home.apply_welcome_snapshot(snapshot(8, true));
        assert_eq!(
            home.notifications.front().unwrap().text,
            "Achievement unlocked · First Win"
        );
        home.notifications.clear();
        home.apply_welcome_snapshot(snapshot(8, true));
        assert!(home.notifications.is_empty());
    }
}
