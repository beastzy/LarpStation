use super::{Game, Home, Job, Overlay, Page, LIMITS};
use crate::home::{
    native::{label, short_label, Align},
    visual::{settings_highlight, Layout, Rect, DESIGN_WIDTH},
};
use smithay::input::keyboard::Keysym;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub(super) enum Menu {
    Settings,
    Games,
    Game(Game),
    Clear,
}

const SETTINGS: [&str; 9] = [
    "Game Theme Music",
    "Automatic Theme Discovery",
    "Online Sources",
    "Theme Volume",
    "Crossfade Duration",
    "Cache Limit",
    "Manage Game Themes",
    "Rescan Music",
    "Clear Theme Cache",
];
const HELP: [&str; 9] = [
    "Play a game’s theme after resting on its tile. Home music continues when no track is available.",
    "Match Steam soundtracks and local music to installed games.",
    "Search YouTube once per new Steam game, or only on first focus.",
    "Adjust theme volume relative to Home music.",
    "Set how long it takes to blend between tracks.",
    "The oldest generated previews are removed first. Your original music is kept.",
    "Choose a track for each game or use Home music instead.",
    "Check local music and retry missing online previews once.",
    "Remove generated previews. Original tracks and your choices will stay in place.",
];
const VISIBLE: usize = SETTINGS.len();

fn row(layout: Layout, index: usize) -> Rect {
    Rect(444., layout.y(260. + 139. * index as f64), 1992., layout.y(136.))
}

impl Home {
    pub(in crate::home) fn theme_menu_open(&self) -> bool {
        self.overlay == Overlay::More && self.themes.menu.is_some()
    }

    pub(in crate::home) fn open_theme_settings(&mut self) {
        self.show_theme_menu(Menu::Settings, 0);
    }

    pub(in crate::home) fn choose_game_theme(&mut self) {
        if let Some(e) = self.favorite_entry() {
            self.show_theme_menu(Menu::Game((e.id.clone(), e.label.clone())), 0);
        }
    }

    fn show_theme_menu(&mut self, menu: Menu, cursor: usize) {
        let t = &mut self.themes;
        t.cursor = cursor;
        t.error = None;
        t.tracks.clear();
        t.loading = matches!(menu, Menu::Game(_));
        if let Menu::Game(game) = &menu {
            t.send(Job::Browse(game.clone()));
        }
        t.menu = Some(menu);
        self.overlay = Overlay::More;
        self.notice = None;
        self.changed();
    }

    fn theme_rows(&self) -> usize {
        match self.themes.menu {
            Some(Menu::Settings) => SETTINGS.len(),
            Some(Menu::Games) => self.games.len(),
            Some(Menu::Game(_)) => self.themes.tracks.len() + 2,
            Some(Menu::Clear) => 2,
            None => 0,
        }
    }

    fn theme_start(&self) -> usize {
        self.themes.cursor.saturating_sub(VISIBLE - 1)
    }

    fn theme_back(&mut self) {
        match self.themes.menu.take() {
            Some(Menu::Settings) => {
                self.overlay = Overlay::None;
                self.changed();
            }
            Some(Menu::Clear) => self.show_theme_menu(Menu::Settings, 8),
            Some(Menu::Games) => self.show_theme_menu(Menu::Settings, 6),
            Some(Menu::Game((id, _))) if self.page == Page::Settings => {
                let index = self.games.iter().position(|g| g.id == id).unwrap_or(0);
                self.show_theme_menu(Menu::Games, index);
            }
            _ => self.close_overlay(),
        }
        self.themes.tracks.clear();
    }

    pub(in crate::home) fn click_theme(&mut self, x: f64, y: f64) {
        let layout = Layout {
            height: self.view_height,
        };
        let (x, y) = (x * DESIGN_WIDTH, y * layout.height);
        let start = self.theme_start();
        if layout.settings_back().contains(x, y) {
            self.theme_back();
            return;
        }
        for i in 0..self.theme_rows().saturating_sub(start).min(VISIBLE) {
            let rect = row(layout, i);
            if rect.contains(x, y) {
                self.themes.cursor = start + i;
                self.press_theme(
                    if x < rect.0 + rect.2 - 160.
                        && matches!(self.themes.menu, Some(Menu::Settings))
                        && matches!(start + i, 2..=5)
                    {
                        Keysym::Left
                    } else {
                        Keysym::Return
                    },
                );
                break;
            }
        }
    }

    pub(in crate::home) fn press_theme(&mut self, sym: Keysym) {
        let Some(menu) = self.themes.menu.clone() else {
            return;
        };
        let count = self.theme_rows();
        let t = &mut self.themes;
        let cursor = t.cursor;
        t.error = None;
        match sym {
            Keysym::Escape => {
                self.theme_back();
                return;
            }
            Keysym::Up | Keysym::Down | Keysym::Page_Up | Keysym::Page_Down => {
                let delta = match sym {
                    Keysym::Up => -1,
                    Keysym::Down => 1,
                    Keysym::Page_Up => -(VISIBLE as isize),
                    _ => VISIBLE as isize,
                };
                t.cursor = cursor.saturating_add_signed(delta).min(count.saturating_sub(1));
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space | Keysym::Left | Keysym::Right => {
                let arrow = matches!(sym, Keysym::Left | Keysym::Right);
                if arrow && (!matches!(menu, Menu::Settings) || cursor > 5) {
                    return;
                }
                let direction: isize = if sym == Keysym::Left { -1 } else { 1 };
                match menu {
                    Menu::Settings => {
                        let o = &mut t.options;
                        match cursor {
                            0 => o.enabled = !o.enabled,
                            1 => o.discover = !o.discover,
                            2 => {
                                let current = if !o.online {
                                    0
                                } else if o.search && o.prefetch {
                                    3
                                } else if o.search {
                                    2
                                } else {
                                    1
                                };
                                let mode = (current + direction).rem_euclid(4);
                                o.online = mode != 0;
                                o.search = mode >= 2;
                                o.prefetch = mode == 3;
                            }
                            3 => o.volume = (o.volume as isize + direction * 5).clamp(0, 100) as u8,
                            4 => o.fade_ms = (o.fade_ms as isize + direction * 250).clamp(500, 3000) as u64,
                            5 => o.limit = o.limit.saturating_add_signed(direction).min(LIMITS.len() - 1),
                            6 => return self.show_theme_menu(Menu::Games, 0),
                            7 => {
                                self.queue_themes(true);
                                self.themes.error = Some("Music rescan requested");
                                self.changed();
                                return;
                            }
                            8 => return self.show_theme_menu(Menu::Clear, 0),
                            _ => return,
                        }
                        t.send(Job::Configure(t.options.clone()));
                        let cue = match cursor {
                            0 => crate::home::Cue::switch(t.options.enabled),
                            1 => crate::home::Cue::switch(t.options.discover),
                            3 | 4 => crate::home::Cue::Slider,
                            _ => crate::home::Cue::Move,
                        };
                        self.cue(cue);
                        if cursor <= 2 {
                            self.scan_themes();
                        }
                        self.sync_theme(true);
                    }
                    Menu::Games => {
                        if let Some(e) = self.games.get(cursor) {
                            return self.show_theme_menu(Menu::Game((e.id.clone(), e.label.clone())), 0);
                        }
                    }
                    Menu::Game((id, _)) => {
                        if cursor == 0 {
                            t.options.choices.remove(&id);
                        } else {
                            let file = if cursor == 1 {
                                PathBuf::new()
                            } else {
                                let Some(path) = t.tracks.get(cursor - 2) else {
                                    return;
                                };
                                if path.to_str().is_none() {
                                    t.error = Some("Rename this file using UTF-8 text to use it as a theme.");
                                    self.changed();
                                    return;
                                }
                                path.clone()
                            };
                            t.options.choices.insert(id, file);
                        }
                        t.send(Job::Configure(t.options.clone()));
                        self.scan_themes();
                        self.theme_back();
                        self.sync_theme(true);
                        return;
                    }
                    Menu::Clear => {
                        if cursor == 1 {
                            t.send(Job::Clear);
                        }
                        self.theme_back();
                        return;
                    }
                }
            }
            _ => return,
        }
        self.changed();
    }

    fn theme_row(&self, menu: &Menu, i: usize) -> (String, String) {
        let t = &self.themes;
        let o = &t.options;
        let toggle = |value| if value { "On" } else { "Off" }.to_string();
        match menu {
            Menu::Settings => (
                SETTINGS[i].into(),
                match i {
                    0 => toggle(o.enabled),
                    1 => toggle(o.discover),
                    2 => if !o.online {
                        "‹   Off   ›"
                    } else if o.search && o.prefetch {
                        "‹   New games only   ›"
                    } else if o.search {
                        "‹   Search on focus   ›"
                    } else {
                        "‹   My links only   ›"
                    }
                    .into(),
                    3 => format!("‹    {} %    ›", o.volume),
                    4 => format!("‹    {:.2} s    ›", o.fade_ms as f64 / 1000.),
                    5 => format!("‹    {} MiB    ›", LIMITS[o.limit]),
                    6 if self.games.len() == 1 => "1 game  ›".into(),
                    6 => format!("{} games  ›", self.games.len()),
                    8 => format!("{:.1} MiB  ›", t.usage as f64 / 1048576.),
                    _ => "›".into(),
                },
            ),
            Menu::Games => {
                let e = &self.games[i];
                let mode = match o.choices.get(&e.id) {
                    Some(p) if p.as_os_str().is_empty() => "Home",
                    Some(_) => "Custom",
                    None => t.status.get(&e.id).copied().unwrap_or("Automatic"),
                };
                (e.label.clone(), format!("{mode}  ›"))
            }
            Menu::Game((id, _)) => {
                let choice = o.choices.get(id);
                let (name, active) = match i {
                    0 => ("Automatic".into(), choice.is_none()),
                    1 => (
                        "Home Music".into(),
                        choice.is_some_and(|p| p.as_os_str().is_empty()),
                    ),
                    _ => {
                        let path = &t.tracks[i - 2];
                        let album = path.parent().and_then(|p| p.file_name()).unwrap_or_default();
                        (
                            format!(
                                "{}   ·   {}",
                                path.file_name().unwrap_or_default().to_string_lossy(),
                                album.to_string_lossy()
                            ),
                            choice == Some(path),
                        )
                    }
                };
                (name, if active { "Selected".into() } else { String::new() })
            }
            Menu::Clear => (["Cancel", "Clear Generated Previews"][i].into(), String::new()),
        }
    }

    pub(in crate::home) fn paint_themes(
        &self,
        cr: &cairo::Context,
        layout: Layout,
    ) -> Result<(), cairo::Error> {
        let Some(menu) = &self.themes.menu else {
            return Ok(());
        };
        let (title, help) = match menu {
            Menu::Settings => ("Game Theme Music", HELP[self.themes.cursor]),
            Menu::Clear => (
                "Clear Theme Cache?",
                "Original tracks stay in place. Use Rescan Music to fetch missing themes again.",
            ),
            Menu::Games => (
                "Manage Game Themes",
                if self.games.is_empty() {
                    "No games installed."
                } else {
                    "Choose a game to change its theme."
                },
            ),
            Menu::Game((id, title)) => {
                (
                    title.as_str(),
                    if self.themes.loading {
                        "Finding local tracks…"
                    } else if self.themes.tracks.is_empty() {
                        match self.themes.status.get(id).copied(){
                        Some("No link supplied") => "No link in sources.json. Choose a search mode in Sound.",
                        Some("Install yt-dlp") => "Install yt-dlp, then rescan music.",
                        Some("Cache full") => "Increase Cache Limit or focus the game to replace an older preview.",
                        Some("No preview" | "Lookup skipped") => "Already checked or unavailable. Use Rescan Music to try again.",
                        Some("No matching theme") => "No suitable theme found. Choose a track from your Music folder.",
                        Some("Cached") => "An online preview is available offline.",
                        Some("Search failed" | "Audio unavailable") => "Online lookup failed. Check your connection and yt-dlp, then rescan.",
                        _ if self.themes.options.search_new_games() => "New games get one automatic theme lookup.",
                        _ if self.themes.options.online && self.themes.options.search => "Pause on this game on Home to search once.",
                        _ => "Add music to your Music folder, then reopen this page."
                    }
                    } else {
                        "Choose a local track or restore automatic matching."
                    },
                )
            }
        };
        let white = (1., 1., 1.);
        let muted = if self.high_contrast {
            white
        } else {
            (0.79, 0.82, 0.87)
        };
        label(
            cr,
            "‹",
            (95., layout.y(189.)),
            layout.font(92.),
            350,
            white,
            Align::Center,
        );
        short_label(cr, title, (145., layout.y(193.)), 2320., layout.font(73.), 350);
        let start = self.theme_start();
        let count = self.theme_rows();
        for i in start..count.min(start + VISIBLE) {
            let rect @ Rect(x, y, w, h) = row(layout, i - start);
            if i == self.themes.cursor {
                settings_highlight(cr, rect, self.high_contrast)?;
            }
            let (name, value) = self.theme_row(menu, i);
            short_label(
                cr,
                &name,
                (x + 146., y + h * 0.62),
                w - 555.,
                layout.font(47.),
                400,
            );
            if matches!(menu, Menu::Settings) && i < 2 {
                crate::home::visual::settings_toggle(cr, x + w - 60., y + h / 2., value == "On")?;
                continue;
            }
            label(
                cr,
                &value,
                (x + w - 60., y + h * 0.62),
                layout.font(42.),
                350,
                muted,
                Align::Right,
            );
        }
        short_label(
            cr,
            self.themes.error.unwrap_or(help),
            (460., layout.y(1620.)),
            1770.,
            layout.font(34.),
            350,
        );
        if count > VISIBLE {
            label(
                cr,
                &format!("{} / {}", self.themes.cursor + 1, count),
                (2390., layout.y(1620.)),
                layout.font(34.),
                350,
                muted,
                Align::Right,
            );
        }
        Ok(())
    }
}
