//! A search result focuses the existing Settings row. Opening a match must
//! never activate actions such as Suspend, Log Out or installing an update.
use super::{Home, Page, SETTINGS};
use std::sync::OnceLock;

struct ResultRow {
    category: usize,
    row: usize,
    terms: String,
}

fn rows() -> &'static [ResultRow] {
    static INDEX: OnceLock<Vec<ResultRow>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut results = Vec::new();
        for (category, (name, options)) in SETTINGS.iter().enumerate() {
            for (row, title) in options.iter().enumerate() {
                let aliases = match *title {
                    "Wi-Fi" => "wifi wireless internet",
                    "Output Device" => "speakers headphones audio",
                    "Microphone" => "mic input voice",
                    "Home Music" | "Sound Effects" => "volume",
                    "Screen and Video" => "refresh rate resolution monitor",
                    "Customize Welcome Hub" => "widgets wallpaper background",
                    "Media Gallery" => "screenshots recordings favorites",
                    "Controller Confirm Button" => "swap buttons",
                    "Bluetooth Accessories" => "pair devices",
                    "Reduced Motion" => "animations",
                    "Storage" => "disk drive space",
                    "Shut Down" => "power off",
                    _ => "",
                };
                results.push(ResultRow {
                    category,
                    row,
                    terms: format!("{name} {title} {aliases}").to_lowercase(),
                });
            }
        }
        results
    })
}

pub(super) fn matches(query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    rows()
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            query
                .split_whitespace()
                .all(|term| row.terms.contains(term))
                .then_some(i)
        })
        .collect()
}

pub(super) fn location(index: usize) -> (usize, usize) {
    let entry = &rows()[index];
    (entry.category, entry.row)
}

impl Home {
    pub(super) fn open_setting_result(&mut self, index: usize) {
        let (category, row) = location(index);
        self.remember_search();
        self.open_page(Page::Settings);
        self.select_category(category);
        self.setting = row;
        self.settings_options = true;
        self.return_search = true;
        self.changed();
    }
}

#[test]
fn search_focuses_settings_without_activating_them_and_returns_to_query() {
    use super::{HomeAction, Keysym, Overlay, SearchTab};
    let mut home = Home::new_before_catalog();
    home.intro.done = true;
    home.swap_confirm = false;
    home.open_search();
    home.press_gamepad(Keysym::Tab);
    home.press_gamepad(Keysym::Tab);
    assert_eq!(home.search_page, SearchTab::Settings);
    for (query, expected) in [
        ("power off", (1, 1)),
        ("update", (1, 4)),
        ("wifi", (8, 1)),
        ("wallpaper", (5, 1)),
    ] {
        home.search = query.into();
        home.query_changed();
        assert_eq!(home.search_indices().len(), 1);
        assert!(matches!(home.press_gamepad(Keysym::Return), HomeAction::None));
        assert_eq!(home.page, Page::Settings);
        assert!(home.settings_options);
        assert_eq!((home.category, home.setting), expected);
        assert!(!home.update_screen_visible());
        home.press_gamepad(Keysym::Escape);
        assert_eq!(home.overlay, Overlay::Search);
        assert_eq!(home.search, query);
        assert_eq!(home.search_page, SearchTab::Settings);
    }
}
