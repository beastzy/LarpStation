//! The lower part of the selected game's Home page. The same displacement is
//! used by the renderer, pointer picking, and the static preview.
use super::*;
use crate::home::{
    native::{game_summary, short_label},
    rounded,
    visual::DESIGN_WIDTH,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

const FIRST: usize = 3; // 0 = carousel, 1 = Play, 2 = Options
const COUNT: usize = 4;
const TRAVEL: f64 = 714.;
const HEADING: f64 = 1700.;
const TOP: f64 = 1810.;
const HEIGHT: f64 = 580.;
const LEFT: f64 = 258.;
const GAP: f64 = 36.;
const WIDTH: f64 = (DESIGN_WIDTH - 2. * LEFT - (COUNT - 1) as f64 * GAP) / COUNT as f64;

#[derive(Debug, Default)]
pub(super) struct Activities {
    slide: Option<(Instant, f64)>,
    scroll: f64,
    revision: u32,
    news: BTreeMap<u32, Option<Headline>>,
    requests: Option<Sender<u32>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct GameData {
    pub(super) minutes: Option<u64>,
    played: Option<String>,
    developer: Option<String>,
    header: Option<PathBuf>,
}

fn date(timestamp: u64) -> Option<String> {
    if timestamp == 0 {
        return None;
    }
    let at = chrono::DateTime::from_timestamp(timestamp.try_into().ok()?, 0)?;
    Some(at.with_timezone(&chrono::Local).format("%b %-d, %Y").to_string())
}

pub(super) fn game_data(steam: &Path, id: &str) -> Option<GameData> {
    let app = id.parse::<u32>().ok()?;
    let account = steam_account(steam)?;
    let config = account_config(steam, account)?;
    let fields = section(&config, "apps").and_then(|apps| section(apps, id));
    let read = |key| {
        fields?
            .lines()
            .find_map(|line| crate::home::field(line, key))?
            .parse()
            .ok()
    };
    let path = steam.join(format!("userdata/{account}/config/librarycache/{app}.json"));
    let developer = crate::home::steam_record(&path, "associations").and_then(|data| {
        let name = data.pointer("/rgDevelopers/0/strName")?.as_str()?.trim();
        (!name.is_empty()).then(|| name.chars().take(120).collect())
    });
    let cache = steam.join("appcache/librarycache");
    let header = crate::home::steam_art(&cache, id, "library_header.jpg")
        .or_else(|| crate::home::steam_art(&cache, id, "header.jpg"));
    Some(GameData {
        minutes: read("Playtime"),
        played: read("LastPlayed").and_then(date),
        developer,
        header,
    })
}

#[derive(Debug, PartialEq, Eq)]
struct Headline {
    gid: u64,
    title: String,
    published: String,
}

fn headline(app: u32, bytes: &[u8]) -> Option<Headline> {
    let data: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let news = data.get("appnews")?;
    if news.get("appid")?.as_u64()? != u64::from(app) {
        return None;
    }
    news.get("newsitems")?.as_array()?.iter().find_map(|item| {
        if item.get("feedname")?.as_str()? != "steam_community_announcements" {
            return None;
        }
        let title = item
            .get("title")?
            .as_str()?
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if title.is_empty() {
            return None;
        }
        Some(Headline {
            gid: item.get("gid")?.as_str()?.parse().ok()?,
            title: title.chars().take(250).collect(),
            published: date(item.get("date")?.as_u64()?)?,
        })
    })
}

fn news_file(root: &Path, app: u32) -> PathBuf {
    root.join("state/steam-news").join(format!("{app}.json"))
}

fn cached_news(file: &Path, app: u32) -> Option<Headline> {
    if file.metadata().ok()?.len() > 131072 {
        return None;
    }
    headline(app, &fs::read(file).ok()?)
}

// Only the numeric app ID is sent, and only on entering Activities. Never use
// URLs from the feed for navigation. Keep the last good headline when offline.
fn fetch_news(file: &Path, app: u32) -> Option<Headline> {
    let url = format!("https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={app}&count=3&maxlength=150&feeds=steam_community_announcements");
    let result = std::process::Command::new("curl")
        .args([
            "-q",
            "-fsS",
            "--proto",
            "=https",
            "--connect-timeout",
            "3",
            "--max-time",
            "6",
            "--max-filesize",
            "131072",
            "--url",
            &url,
        ])
        .output()
        .ok()?;
    if !result.status.success() {
        return None;
    }
    let item = headline(app, &result.stdout)?;
    if let Some(dir) = file.parent() {
        let tmp = file.with_extension("tmp");
        if fs::create_dir_all(dir)
            .and_then(|_| fs::write(&tmp, &result.stdout))
            .is_ok()
        {
            let _ = fs::rename(&tmp, file);
        }
    }
    Some(item)
}

pub(super) fn install<B: Backend + 'static>(state: &mut AnvilState<B>) {
    let (send, receive) = channel::<(u32, Option<Headline>)>();
    if state
        .handle
        .insert_source(receive, |event, _, state| {
            if let Event::Msg((app, result)) = event {
                let news = &mut state.home.hubs.activities.news;
                if news.get(&app) != Some(&result) {
                    news.insert(app, result);
                    state.home.invalidate_activities();
                    if state.home.activity_app() == Some(app) {
                        state.home.changed();
                    }
                }
            }
        })
        .is_err()
    {
        return;
    }
    let (requests, jobs) = mpsc::channel();
    state.home.hubs.activities.requests = Some(requests);
    let root = state.home.root.clone();
    std::thread::spawn(move || {
        let mut checked = BTreeMap::<u32, Instant>::new();
        for app in jobs {
            if checked
                .get(&app)
                .is_some_and(|t| t.elapsed() < Duration::from_secs(300))
            {
                continue;
            }
            checked.insert(app, Instant::now());
            let path = news_file(&root, app);
            let cached = cached_news(&path, app);
            let found = cached.is_some();
            if found {
                if send.send((app, cached)).is_err() {
                    break;
                }
                if path
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|m| m.elapsed().ok())
                    .is_some_and(|age| age < Duration::from_secs(3600))
                {
                    continue;
                }
            }
            let result = fetch_news(&path, app);
            if (result.is_some() || !found) && send.send((app, result)).is_err() {
                break;
            }
        }
    });
}

fn card(layout: Layout, i: usize) -> Rect {
    Rect(
        LEFT + i as f64 * (WIDTH + GAP),
        layout.y(TOP),
        WIDTH,
        layout.y(HEIGHT),
    )
}

impl Home {
    pub(super) fn invalidate_activities(&mut self) {
        let state = &mut self.hubs.activities;
        state.revision = state.revision.wrapping_add(1);
    }

    pub(in crate::home) fn activity_revision(&self) -> u64 {
        u64::from(self.hubs.activities.revision) << 32 | u64::from(self.activity_app().unwrap_or_default())
    }

    fn activity_app(&self) -> Option<u32> {
        if self.page != Page::Games || self.library.open || self.overlay == Overlay::Search {
            return None;
        }
        if self.game == 0 {
            return None;
        }
        self.carousel_entry(self.game)?
            .id
            .parse()
            .ok()
            .filter(|&app| app != 0)
    }

    pub(in crate::home) fn in_activities(&self) -> bool {
        self.action_focus >= FIRST
    }

    pub(in crate::home) fn activity_row(&self, now: Instant) -> bool {
        self.activity_app().is_some() && (self.action_focus > 0 || self.activity_moving(now))
    }

    pub(in crate::home) fn reset_activities(&mut self) {
        self.hubs.activities.slide = None;
        self.hubs.activities.scroll = 0.;
        if self.action_focus >= FIRST {
            self.action_focus = 0;
        }
    }

    fn progress(&self, now: Instant) -> f64 {
        let target = if self.action_focus >= FIRST { 1. } else { 0. };
        let Some((start, from)) = self.hubs.activities.slide else {
            return target;
        };
        if self.reduced_motion {
            return target;
        }
        let elapsed = now.saturating_duration_since(start).as_secs_f64();
        let duration = 0.46 * (target - from).abs().sqrt().max(0.3);
        let t = (elapsed / duration).min(1.);
        let eased = t * t * (3. - 2. * t);
        from + (target - from) * eased
    }

    pub(in crate::home) fn activity_moving(&self, now: Instant) -> bool {
        let target = if self.action_focus >= FIRST { 1. } else { 0. };
        self.hubs.activities.slide.is_some() && (self.progress(now) - target).abs() > 1e-6
    }

    pub(in crate::home) fn activity_offset(&self, layout: Layout, now: Instant) -> f64 {
        if self.activity_row(now) {
            -layout.y(TRAVEL) * self.progress(now)
        } else {
            0.
        }
    }

    fn slide_activities(&mut self, open: bool, now: Instant) {
        let Some(app) = self.activity_app() else {
            return;
        };
        let current = self.progress(now);
        self.action_focus = if open { FIRST } else { 1 };
        self.hubs.activities.slide = Some((now, current));
        if open {
            self.refresh_welcome();
            if let Some(requests) = &self.hubs.requests {
                let _ = requests.send(Request::Game(app.to_string()));
            }
            if !self
                .hubs
                .activities
                .requests
                .as_ref()
                .is_some_and(|requests| requests.send(app).is_ok())
            {
                self.hubs.activities.news.entry(app).or_insert(None);
            }
        }
        self.changed();
    }

    pub(in crate::home) fn press_activities(&mut self, key: Keysym) -> Option<HomeAction> {
        if self.activity_app().is_none() {
            return None;
        }
        if self.action_focus < FIRST {
            if key != Keysym::Down || self.action_focus == 0 {
                return None;
            }
            self.slide_activities(true, Instant::now());
        } else {
            match key {
                Keysym::Up | Keysym::Escape => self.slide_activities(false, Instant::now()),
                Keysym::Left | Keysym::Right => {
                    let next = FIRST
                        + bounded(
                            self.action_focus - FIRST,
                            if key == Keysym::Left { -1 } else { 1 },
                            COUNT,
                        );
                    if next != self.action_focus {
                        self.action_focus = next;
                        self.changed();
                    }
                }
                Keysym::Return | Keysym::KP_Enter | Keysym::space => return Some(self.activate_activity()),
                Keysym::Down => (),
                _ => return None,
            }
        }
        Some(HomeAction::None)
    }

    pub(crate) fn scroll_activities(&mut self, amount: f64) -> bool {
        if !self.visible
            || !self.intro.done
            || self.notice.is_some()
            || self.overlay != Overlay::None
            || self.header_focus.is_some()
            || self.launch.is_some()
            || self.activity_app().is_none()
            || amount == 0.
        {
            return false;
        }
        let open = amount > 0.;
        if open == (self.action_focus >= FIRST) {
            self.hubs.activities.scroll = 0.;
            return true;
        }
        self.hubs.activities.scroll += amount;
        if self.hubs.activities.scroll.abs() >= 0.75 {
            self.hubs.activities.scroll = 0.;
            self.slide_activities(open, Instant::now());
        }
        true
    }

    pub(in crate::home) fn click_activity(
        &mut self,
        layout: Layout,
        x: f64,
        y: f64,
        now: Instant,
    ) -> Option<HomeAction> {
        if self.overlay != Overlay::None || !self.activity_row(now) {
            return None;
        }
        let offset = self.activity_offset(layout, now);
        if self.action_focus > 0 && Rect(LEFT, layout.y(HEADING - 72.), 510., layout.y(105.)).contains(x, y) {
            self.slide_activities(self.action_focus < FIRST, now);
            return Some(HomeAction::None);
        }
        if offset < 0. {
            if let Some(i) = (0..COUNT).find(|&i| card(layout, i).contains(x, y)) {
                if self.action_focus < FIRST {
                    self.slide_activities(true, now);
                }
                self.action_focus = FIRST + i;
                self.changed();
                return Some(self.activate_activity());
            }
        }
        None
    }

    fn activate_activity(&mut self) -> HomeAction {
        let Some(entry) = self.carousel_entry(self.game).cloned() else {
            return HomeAction::None;
        };
        match self.action_focus - FIRST {
            0 => self.game_hub(entry),
            1 => self.open_goals(entry),
            2 => {
                let Some(app) = self.activity_app() else {
                    return HomeAction::None;
                };
                let mut url = format!("steam://openurl/https://store.steampowered.com/news/app/{app}");
                if let Some(Some(item)) = self.hubs.activities.news.get(&app) {
                    url.push_str(&format!("/view/{}", item.gid));
                }
                return HomeAction::SteamPage(url);
            }
            _ => self.open_hub(View::Gallery(Some(format!("Steam-{}", entry.id)))),
        }
        HomeAction::None
    }

    pub(in crate::home) fn preview_game_data(&mut self) {
        let Some(id) = self.carousel_entry(self.game).map(|g| g.id.clone()) else {
            return;
        };
        if let Some(info) = crate::home::steam_directory().and_then(|dir| game_data(&dir, &id)) {
            self.hubs.game_data.insert(id, info);
        }
    }

    pub(in crate::home) fn preview_activities(&mut self) {
        let Some(app) = self.activity_app() else {
            return;
        };
        self.preview_game_data();
        let cached = cached_news(&news_file(&self.root, app), app);
        self.hubs.activities.news.insert(app, cached);
        self.action_focus = FIRST;
    }
}

impl Home {
    pub(in crate::home) fn activity_bounds(layout: Layout) -> Rect {
        Rect(LEFT, layout.y(TOP), DESIGN_WIDTH - 2. * LEFT, layout.y(HEIGHT))
    }

    pub(in crate::home) fn activity_focus(&self, layout: Layout) -> Option<Rect> {
        self.action_focus
            .checked_sub(FIRST)
            .filter(|&i| i < COUNT)
            .map(|i| card(layout, i))
    }

    pub(in crate::home) fn paint_activity_heading(
        &self,
        cr: &Context,
        layout: Layout,
    ) -> Result<(), cairo::Error> {
        let baseline = layout.y(HEADING);
        let size = layout.font(50.);
        label(
            cr,
            "Activities",
            (LEFT, baseline),
            size,
            460,
            (1., 1., 1.),
            Align::Left,
        );
        let x = LEFT + size * 4.95;
        let y = baseline - size * 0.32;
        let d = if self.action_focus >= FIRST { -1. } else { 1. };
        cr.set_source_rgba(1., 1., 1., 0.84);
        cr.set_line_width(size * 0.074);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.move_to(x - size * 0.26, y - d * size * 0.12);
        cr.line_to(x, y + d * size * 0.12);
        cr.line_to(x + size * 0.26, y - d * size * 0.12);
        cr.stroke()
    }

    pub(in crate::home) fn paint_activity_cards(
        &mut self,
        cr: &Context,
        layout: Layout,
    ) -> Result<(), cairo::Error> {
        let Some(app) = self.activity_app() else {
            return Ok(());
        };
        let Some(entry) = self.carousel_entry(self.game).cloned() else {
            return Ok(());
        };
        let group = format!("Steam-{app}");
        let captures = self.hubs.media(Some(&group)).count();
        let photo = self
            .hubs
            .media(Some(&group))
            .find(|item| !item.video)
            .map(|item| item.path.clone());
        let hero = entry.hero.as_deref().or(entry.image.as_deref());
        let header = self
            .hubs
            .game_data
            .get(&entry.id)
            .and_then(|info| info.header.clone());
        let paths = [
            hero,
            None,
            header.as_deref().or(entry.image.as_deref()).or(hero),
            photo.as_deref(),
        ];
        for (i, path) in paths.into_iter().enumerate() {
            let rect @ Rect(x, y, w, h) = card(layout, i);
            let art = path.and_then(|p| self.art(p));
            cr.save()?;
            paint_hub_panel(cr, rect, 24.)?;
            rounded(cr, x, y, w, h, 24.);
            cr.clip();
            let v = |dy| y + layout.y(dy);
            let size = |n| layout.font(n);
            let left = x + 34.;
            let width = w - 68.;
            if let Some(art) = art {
                image(cr, &art, (x, y, w, layout.y(392.)), true)?;
            } else {
                let glow = cairo::RadialGradient::new(x + w / 2., v(210.), 0., x + w / 2., v(210.), w * 0.68);
                let (r, g, b) = if i == 1 {
                    (0.77, 0.50, 0.19)
                } else {
                    (0.20, 0.43, 0.71)
                };
                glow.add_color_stop_rgba(0., r, g, b, 0.52);
                glow.add_color_stop_rgba(1., r, g, b, 0.);
                cr.set_source(&glow)?;
                cr.paint()?;
                let icon = match i {
                    0 => WelcomeCard::Recent,
                    1 => WelcomeCard::Achievements,
                    2 => WelcomeCard::Library,
                    _ => WelcomeCard::Captures,
                };
                let extent = size(164.);
                if i == 1 {
                    cr.set_source_rgb(1., 0.85, 0.55);
                } else {
                    cr.set_source_rgb(0.82, 0.90, 1.);
                }
                paint_card_icon(cr, icon, x + (w - extent) / 2., v(207.) - extent / 2., extent)?;
            }
            let shade = cairo::LinearGradient::new(x, y, x, y + h);
            for (at, alpha) in [(0., 0.85), (0.29, 0.05), (0.43, 0.09), (0.675, 1.), (1., 1.)] {
                shade.add_color_stop_rgba(at, 0.065, 0.075, 0.093, alpha);
            }
            cr.set_source(&shade)?;
            cr.paint()?;
            let small = |text: &str, dy| short_label(cr, text, (left, v(dy)), width, size(31.), 360);
            let big = |text: &str| short_label(cr, text, (left, v(450.)), width, size(48.), 550);
            let title = ["Game Hub", "Achievements", "Official News", "Media Gallery"][i];
            short_label(cr, title, (left, v(68.)), width, size(36.), 600);
            let data = self.hubs.game_data.get(&entry.id);
            match i {
                0 => {
                    small(
                        data.and_then(|g| g.developer.as_deref()).unwrap_or(&entry.label),
                        378.,
                    );
                    let minutes = data.and_then(|g| g.minutes).or_else(|| {
                        self.hubs
                            .recent
                            .iter()
                            .find(|(id, _)| id == &entry.id)
                            .map(|(_, m)| *m)
                    });
                    if let Some(m) = minutes {
                        big(&format!("{} h {} min", m / 60, m % 60));
                    } else {
                        big("Game details");
                    }
                    if let Some(day) = data.and_then(|g| g.played.as_deref()) {
                        small(&format!("Last played {day}"), 526.);
                    } else {
                        small("View game options", 526.);
                    }
                }
                1 => {
                    let progress = self.achievement_progress(&entry);
                    let goals = self.hubs.goals(&entry.id);
                    let pin = self.hubs.pin(&entry.id);
                    let mut locked = goals.iter().filter(|item| item.earned == Some(false));
                    if let Some(goal) = locked.clone().find(|item| Some(item.key.as_str()) == pin) {
                        small(&format!("Pinned · {}", goal.title), 378.);
                    } else if let Some(goal) = locked.next() {
                        small(&format!("Locked · {}", goal.title), 378.);
                    } else if !goals.is_empty() && goals.iter().all(|item| item.earned == Some(true)) {
                        small("All achievements earned", 378.);
                    }
                    if let (Some(done), Some(total)) = (progress.unlocked, progress.total.filter(|&n| n > 0))
                    {
                        big(&format!("{done} / {total} earned"));
                        let ratio = (done as f64 / total as f64).clamp(0., 1.);
                        for (fraction, color) in [(1., (0.24, 0.26, 0.31)), (ratio, (0.23, 0.88, 0.63))] {
                            if fraction == 0. {
                                continue;
                            }
                            cr.set_source_rgb(color.0, color.1, color.2);
                            rounded(
                                cr,
                                left,
                                v(503.),
                                width * fraction,
                                size(10.),
                                size(5.).min(width * fraction / 2.),
                            );
                            cr.fill()?;
                        }
                    } else {
                        big("Steam achievements");
                        small("Progress unavailable", 526.);
                    }
                }
                2 => {
                    if let Some(Some(item)) = self.hubs.activities.news.get(&app) {
                        small(&item.published, 378.);
                        game_summary(cr, &item.title, (left, v(403.)), width, size(43.));
                    } else {
                        big("View news on Steam");
                        small(
                            if self.hubs.activities.news.contains_key(&app) {
                                "Game announcements"
                            } else {
                                "Checking for news…"
                            },
                            526.,
                        );
                    }
                }
                _ => {
                    big(&format!(
                        "{} capture{}",
                        captures,
                        if captures == 1 { "" } else { "s" }
                    ));
                    small("Screenshots and recordings", 526.);
                }
            }
            cr.restore()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Home {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.intro.notices = false;
        home.reduced_motion = false;
        home.hubs = Hubs::default();
        home.games = vec![Entry {
            id: "42".into(),
            label: "Sample".into(),
            image: None,
            hero: None,
            logo: None,
            description: None,
        }];
        home.game = 1;
        home
    }

    #[test]
    fn activities_are_inline_and_back_restores_the_same_game() {
        let mut home = game();
        let (send, rx) = mpsc::channel();
        home.hubs.activities.requests = Some(send);
        home.press_inner(Keysym::Down);
        assert_eq!(home.action_focus, 1);
        assert!(rx.try_recv().is_err());
        home.press_inner(Keysym::Down);
        assert_eq!(rx.try_recv().unwrap(), 42);
        assert_eq!(home.overlay, Overlay::None);
        home.press_inner(Keysym::Left);
        assert_eq!(home.action_focus, FIRST);
        home.press_inner(Keysym::Right);
        home.press_inner(Keysym::Return);
        assert!(matches!(home.hubs.view(),Some(View::Achievements(game)) if game.id=="42"));
        home.press_inner(Keysym::Escape);
        assert_eq!(home.action_focus, FIRST + 1);
        for _ in 0..4 {
            home.press_inner(Keysym::Right);
        }
        assert_eq!(home.action_focus, FIRST + COUNT - 1);
        home.press_inner(Keysym::Return);
        assert!(matches!(home.hubs.view(),Some(View::Gallery(Some(group))) if group=="Steam-42"));
        home.press_inner(Keysym::Escape);
        home.press_inner(Keysym::Up);
        assert_eq!(home.action_focus, 1);
        home.press_inner(Keysym::Down);
        home.press_inner(Keysym::Escape);
        assert_eq!(home.action_focus, 1);
        assert_eq!(home.overlay, Overlay::None);
        assert!(matches!(home.press_inner(Keysym::Return),HomeAction::LaunchGame {id,..} if id=="42"));
    }

    #[test]
    fn reverse_in_place_and_pick_scrolled_coordinates() {
        let mut home = game();
        let start = Instant::now();
        let layout = Layout { height: 1620. };
        home.view_height = layout.height;
        home.slide_activities(true, start);
        let mid = start + Duration::from_millis(230);
        assert!(home.activity_moving(start));
        let y = home.activity_offset(layout, mid);
        assert!((y + layout.y(TRAVEL) / 2.).abs() < 0.001);
        home.slide_activities(false, mid);
        assert_eq!(home.activity_offset(layout, mid), y);
        assert_eq!(home.activity_offset(layout, mid + Duration::from_secs(1)), 0.);
        home.reduced_motion = true;
        assert!(home.scroll_activities(1.));
        assert!(!home.activity_moving(mid));
        let Rect(x, y, w, h) = card(layout, 2);
        let click = home.click_inner(
            (x + w / 2.) / DESIGN_WIDTH,
            (y + h / 2. - layout.y(TRAVEL)) / layout.height,
            mid,
        );
        assert!(matches!(click,HomeAction::SteamPage(uri) if uri.ends_with("/app/42")));
        assert!(home.scroll_activities(-1.));
        assert_eq!(home.action_focus, 1);
        assert_eq!(home.activity_offset(layout, mid), 0.);
    }

    #[test]
    fn returning_to_the_carousel_does_not_cut_off_the_scroll() {
        let mut home = game();
        let layout = Layout { height: 1800. };
        let start = Instant::now();
        home.slide_activities(true, start);
        let settled = start + Duration::from_secs(1);
        home.slide_activities(false, settled);
        home.press_inner(Keysym::Up);
        assert_eq!(home.action_focus, 0);
        let at = settled + Duration::from_millis(230);
        assert!((home.activity_offset(layout, at) + TRAVEL / 2.).abs() < 0.001);
        assert!(!home.activity_row(settled + Duration::from_secs(1)));
    }

    #[test]
    fn welcome_apps_and_library_do_not_fetch_steam_news() {
        let mut home = game();
        let (send, rx) = mpsc::channel();
        home.hubs.activities.requests = Some(send);
        for (page, game) in [(Page::Games, 0), (Page::Games, 2), (Page::Apps, 1)] {
            home.game = game;
            home.page = page;
            home.action_focus = 1;
            assert!(home.press_activities(Keysym::Down).is_none());
            assert!(!home.scroll_activities(1.));
        }
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn only_match_official_announcements_for_this_game() {
        let data=br#"{"appnews":{"appid":42,"newsitems":[
          {"feedname":"other","title":"Wrong feed","gid":"99","date":100},
          {"feedname":"steam_community_announcements","title":"Patch   notes","gid":"123","date":200,"url":"ignored"}]}}"#;
        assert!(headline(43, data).is_none());
        assert!(headline(42, b"bad data").is_none());
        let item = headline(42, data).unwrap();
        assert_eq!(item.title, "Patch notes");
        assert_eq!(item.gid, 123);
    }
}
