//! The keyboard and its hit targets use the same 1280 × 720 content coordinates.
use super::{
    bounded,
    native::{label, short_label, Align},
    visual::Rect,
    Home, HomeAction, Overlay,
};
use cairo::Context;
use smithay::input::keyboard::Keysym;

pub(super) const PANEL: Rect = Rect(115., 133., 582., 292.);
pub(super) const RESULTS_SHIFT: f64 = 294.;
const LETTERS: [&str; 4] = ["1234567890@", "qwertyuiop#", "asdfghjkl'/", "zxcvbnm,.?!"];
const SYMBOLS: [&str; 4] = ["1234567890=", "!@#$%^&*()_", "+-[]{}<>|~:", ".,?/;'\"\\`•…"];
const ACCENTS: [&str; 4] = ["àáâäãåæçèéê", "ëìíîïñòóôöõ", "øœùúûüýÿßšž", "¿¡€£¥©®™°µ×"];
const EXTRA: [&str; 4] = ["①②③④⑤⑥⑦⑧⑨⑩⓪", "←↑→↓↔↕↗↘↙↖↵", "★☆●○■□▲△◆◇♢", "♪♫♡♥✓✕±÷≈≠∞"];
const PAGES: [[&str; 4]; 4] = [LETTERS, SYMBOLS, ACCENTS, EXTRA];
const CONTROLS: [&str; 6] = ["⇧", "ABC", "@#:", "à", "␣", "⌫"];
const FOOTER: [&str; 5] = ["◀", "▶", "•••", "Clear", "Done"];
const WHITE: (f64, f64, f64) = (0.96, 0.97, 0.99);

#[derive(Clone, Copy, Debug)]
pub(super) struct SearchKeyboard {
    row: usize,
    column: usize,
    page: usize,
    upper: bool,
    // Number of Unicode characters to the right of the insertion point.
    tail: usize,
}

impl Default for SearchKeyboard {
    fn default() -> Self {
        Self {
            row: 2,
            column: 0,
            page: 0,
            upper: false,
            tail: 0,
        }
    }
}

fn rect(panel: Rect, row: usize, col: usize) -> Rect {
    let Rect(x, y, width, _) = panel;
    let (l, r, top, h) = match row {
        0 => (194. * col as f64, 194. * (col + 1) as f64, 0., 40.),
        1..=4 => {
            let left = 16. + col as f64 * 50.;
            (left, left + 50., 44. + (row - 1) as f64 * 43., 43.)
        }
        5 => {
            let edges = [0., 154., 232., 309., 388., 485., width];
            (edges[col], edges[col + 1], 218., 37.)
        }
        _ => {
            let edges = [0., 77., 155., 272., 388., width];
            (edges[col], edges[col + 1], 255., 37.)
        }
    };
    Rect(x + l, y + top, r - l, h)
}

impl SearchKeyboard {
    pub(super) fn layout(self) -> (usize, bool) {
        (self.page, self.upper)
    }

    pub(super) fn focused_rect(self, panel: Rect) -> Rect {
        rect(panel, self.row, self.column)
    }

    pub(super) fn paint_focus(self, cr: &Context, panel: Rect) -> Result<(), cairo::Error> {
        let key @ Rect(x, y, w, h) = self.focused_rect(panel);
        super::focus_sheen::mark(cr, key, 2.);
        super::rounded(cr, x + 1., y + 1., w - 2., h - 2., 2.);
        cr.set_source_rgba(1., 1., 1., 0.14);
        cr.fill_preserve()?;
        cr.set_source_rgba(1., 1., 1., 0.95);
        cr.set_line_width(1.4);
        cr.stroke()
    }

    fn character(self) -> String {
        let c = PAGES[self.page][self.row - 1].chars().nth(self.column).unwrap();
        if self.upper {
            c.to_uppercase().collect()
        } else {
            c.into()
        }
    }

    fn insertion(self, text: &str) -> usize {
        if self.tail == 0 {
            text.len()
        } else {
            text.char_indices().rev().nth(self.tail - 1).map_or(0, |(i, _)| i)
        }
    }
}

impl Home {
    fn keyboard_bounds(&self) -> Rect {
        if self.overlay == Overlay::Hubs {
            Rect(650., 210., PANEL.2, PANEL.3)
        } else {
            PANEL
        }
    }

    pub(super) fn open_search_keyboard(&mut self) {
        self.search_field = true;
        self.search_keyboard = Some(SearchKeyboard::default());
        self.changed();
    }

    pub(super) fn suggestions(&self) -> Vec<String> {
        if self.overlay != Overlay::Search || self.search.trim().is_empty() {
            return vec![];
        }
        self.search_indices()
            .into_iter()
            .take(3)
            .map(|i| self.search_result(i).0)
            .collect()
    }

    fn key_count(&self, row: usize) -> usize {
        match row {
            0 => self.suggestions().len(),
            5 => CONTROLS.len(),
            6 => FOOTER.len(),
            _ => 11,
        }
    }

    fn edit_text(&mut self, cursor: &mut SearchKeyboard, insert: Option<&str>) {
        let index = cursor.insertion(&self.search);
        let limit = if self.overlay == Overlay::Hubs { 32 } else { 48 };
        if let Some(text) = insert {
            if self.search.chars().count() + text.chars().count() <= limit {
                self.search.insert_str(index, text);
            }
        } else if let Some((prior, _)) = self.search[..index].char_indices().next_back() {
            self.search.remove(prior);
        }
        if cursor.row == 0 {
            cursor.row = 1;
        }
        if self.overlay == Overlay::Search {
            self.query_changed();
        } else {
            self.changed();
        }
    }

    pub(super) fn press_search_keyboard(&mut self, sym: Keysym) -> Option<HomeAction> {
        let mut cursor = self.search_keyboard?;
        match sym {
            Keysym::Return | Keysym::KP_Enter => {
                self.choose_search_key(cursor);
                return Some(HomeAction::None);
            }
            Keysym::Escape | Keysym::Menu | Keysym::F24 => {
                self.close_keyboard(sym != Keysym::Escape);
                return Some(HomeAction::None);
            }
            Keysym::Up | Keysym::Down => {
                let delta = if sym == Keysym::Up { -1 } else { 1 };
                let panel = self.keyboard_bounds();
                let Rect(x, _, w, _) = rect(panel, cursor.row, cursor.column);
                let row = bounded(cursor.row, delta, 7);
                let count = self.key_count(row);
                if count > 0 {
                    cursor.row = row;
                    cursor.column = (0..count)
                        .min_by(|&a, &b| {
                            let distance = |col| {
                                let Rect(left, _, width, _) = rect(panel, row, col);
                                (x + w / 2. - left - width / 2.).abs()
                            };
                            distance(a).total_cmp(&distance(b))
                        })
                        .unwrap();
                }
            }
            Keysym::Left | Keysym::Right => {
                let delta = if sym == Keysym::Left { -1 } else { 1 };
                cursor.column = bounded(cursor.column, delta, self.key_count(cursor.row));
            }
            Keysym::ISO_Left_Tab => cursor.tail = (cursor.tail + 1).min(self.search.chars().count()),
            Keysym::Tab => cursor.tail = cursor.tail.saturating_sub(1),
            Keysym::F8 | Keysym::BackSpace => self.edit_text(&mut cursor, None),
            Keysym::F6 => self.edit_text(&mut cursor, Some(" ")),
            Keysym::F10 => cursor.page = (cursor.page + 1) % 3,
            Keysym::F23 => cursor.upper = !cursor.upper,
            Keysym::Delete => {
                self.search.clear();
                cursor.tail = 0;
                cursor.row = 2;
                cursor.column = 0;
                if self.overlay == Overlay::Search {
                    self.query_changed();
                }
            }
            _ => {
                let ch = sym.key_char().filter(|ch| !ch.is_control())?;
                self.edit_text(&mut cursor, Some(&ch.to_string()));
            }
        }
        self.search_keyboard = Some(cursor);
        self.changed();
        Some(HomeAction::None)
    }

    fn close_keyboard(&mut self, done: bool) {
        self.search_keyboard = None;
        if self.overlay == Overlay::Search {
            self.search_field = !done || self.search_indices().is_empty();
        }
        self.changed();
    }

    fn choose_search_key(&mut self, mut cursor: SearchKeyboard) {
        match (cursor.row, cursor.column) {
            (0, col) => {
                if let Some(title) = self.suggestions().get(col) {
                    self.search = title.trim_start_matches("▶  ").chars().take(48).collect();
                    self.query_changed();
                    self.close_keyboard(true);
                }
                return;
            }
            (1..=4, _) => {
                let text = cursor.character();
                self.edit_text(&mut cursor, Some(&text));
            }
            (5, 0) => cursor.upper = !cursor.upper,
            (5, col @ 1..=3) => cursor.page = col - 1,
            (5, 4) => self.edit_text(&mut cursor, Some(" ")),
            (5, 5) => self.edit_text(&mut cursor, None),
            (6, 0) => cursor.tail = (cursor.tail + 1).min(self.search.chars().count()),
            (6, 1) => cursor.tail = cursor.tail.saturating_sub(1),
            (6, 2) => cursor.page = if cursor.page == 3 { 0 } else { 3 },
            (6, 3) => {
                self.search.clear();
                cursor.tail = 0;
                if self.overlay == Overlay::Search {
                    self.query_changed();
                }
            }
            (6, 4) => {
                self.close_keyboard(true);
                return;
            }
            _ => return,
        }
        self.search_keyboard = Some(cursor);
        self.changed();
    }

    pub(super) fn click_search_keyboard(&mut self, x: f64, y: f64) -> bool {
        if self.overlay == Overlay::Search && Rect(113., 75., 1054., 54.).contains(x, y) {
            self.open_search_keyboard();
            return true;
        }
        let Some(mut cursor) = self.search_keyboard else {
            return false;
        };
        let panel = self.keyboard_bounds();
        if !panel.contains(x, y) {
            return false;
        }
        for row in 0..7 {
            if let Some(col) = (0..self.key_count(row)).find(|&col| rect(panel, row, col).contains(x, y)) {
                cursor.row = row;
                cursor.column = col;
                self.choose_search_key(cursor);
                break;
            }
        }
        true
    }

    pub(super) fn query_with_caret(&self) -> String {
        let mut text = self.search.clone();
        if let Some(cursor) = self.search_keyboard {
            text.insert(cursor.insertion(&text), '│');
        }
        text
    }

    pub(super) fn paint_search_keyboard(&self, cr: &Context) -> Result<(), cairo::Error> {
        let Some(cursor) = self.search_keyboard else {
            return Ok(());
        };
        self.paint_key_grid(cr, &self.suggestions())?;
        cursor.paint_focus(cr, self.keyboard_bounds())
    }

    pub(super) fn paint_key_grid(&self, cr: &Context, suggestions: &[String]) -> Result<(), cairo::Error> {
        let Some(cursor) = self.search_keyboard else {
            return Ok(());
        };
        let panel @ Rect(x, y, w, _) = self.keyboard_bounds();
        panel.fill(cr, 1., (0.06, 0.08, 0.115, 0.38))?;
        Rect(x, y, w, 40.).fill(cr, 0., (1., 1., 1., 0.045))?;
        let hints = [["L2", "", "", "R3", "△", "□"], ["L1", "R1", "", "", "R2", ""]];
        for row in 0..7 {
            let count = if row == 0 {
                suggestions.len()
            } else {
                self.key_count(row)
            };
            for col in 0..count {
                let Rect(left, top, width, height) = rect(panel, row, col);
                if row >= 5 {
                    let active = row == 5 && (col == cursor.page + 1 && col < 4 || col == 0 && cursor.upper);
                    Rect(left + 0.5, top + 0.5, width - 1., height - 1.).fill(
                        cr,
                        0.,
                        (1., 1., 1., if active { 0.18 } else { 0.075 }),
                    )?;
                    if active {
                        Rect(left, top + height - 2., width, 2.).fill(cr, 0., (1., 1., 1., 0.88))?;
                    }
                }
                if row == 0 {
                    short_label(
                        cr,
                        &suggestions[col],
                        (left + 11., top + 27.),
                        width - 21.,
                        17.,
                        350,
                    );
                    continue;
                }
                let glyph = match row {
                    5 => CONTROLS[col].to_owned(),
                    6 if col == 4 && self.overlay == Overlay::Hubs => "Save".into(),
                    6 => FOOTER[col].to_owned(),
                    _ => SearchKeyboard {
                        row,
                        column: col,
                        ..cursor
                    }
                    .character(),
                };
                let size = if row < 5 || row == 6 && col == 4 { 20. } else { 16. };
                let (cx, cy) = (left + width / 2., top + height / 2.);
                if row == 5 && col == 4 {
                    cr.set_source_rgb(1., 1., 1.);
                    cr.move_to(cx - 11., cy - 3.);
                    cr.rel_line_to(0., 5.);
                    cr.rel_line_to(22., 0.);
                    cr.rel_line_to(0., -5.);
                    cr.set_line_width(2.);
                    cr.stroke()?;
                } else if row == 5 && col == 5 {
                    cr.set_source_rgb(1., 1., 1.);
                    cr.move_to(cx - 12., cy);
                    cr.rel_line_to(6., -6.);
                    cr.rel_line_to(16., 0.);
                    cr.rel_line_to(0., 12.);
                    cr.rel_line_to(-16., 0.);
                    cr.fill()?;
                    cr.set_source_rgb(0.12, 0.13, 0.15);
                    cr.move_to(cx - 1., cy - 3.);
                    cr.rel_line_to(6., 6.);
                    cr.move_to(cx - 1., cy + 3.);
                    cr.rel_line_to(6., -6.);
                    cr.set_line_width(1.6);
                    cr.stroke()?;
                } else {
                    label(
                        cr,
                        &glyph,
                        (cx, cy + size * 0.35),
                        size,
                        if row >= 5 { 550 } else { 350 },
                        WHITE,
                        Align::Center,
                    );
                }
                if row >= 5 {
                    label(
                        cr,
                        hints[row - 5][col],
                        (left + width - 3., top + 10.),
                        9.,
                        450,
                        (0.82, 0.83, 0.85),
                        Align::Right,
                    );
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search() -> Home {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.intro.notices = false;
        home.swap_confirm = false;
        home.view_height = 1620.;
        let mut game = home.welcome_tile.clone();
        game.id = "42".into();
        game.label = "Quest".into();
        home.games = vec![game];
        home.open_search();
        home
    }

    #[test]
    fn every_key_fits_and_has_a_character() {
        for page in PAGES {
            for row in page {
                assert_eq!(row.chars().count(), 11);
            }
        }
        for (row, count) in [3, 11, 11, 11, 11, 6, 5].into_iter().enumerate() {
            let mut right = PANEL.0;
            for col in 0..count {
                let Rect(x, y, w, h) = rect(PANEL, row, col);
                assert!(x >= right && y >= PANEL.1);
                assert!(x + w <= PANEL.0 + PANEL.2 && y + h <= PANEL.1 + PANEL.3);
                right = x + w;
            }
        }
    }

    #[test]
    fn dpad_opens_field_and_done_returns_to_matching_game() {
        let mut home = search();
        assert!(!home.search_field && !home.text_keyboard_open());
        home.press_gamepad(Keysym::Up);
        assert!(home.search_field && !home.text_keyboard_open());
        home.press_gamepad(Keysym::Return);
        assert!(home.text_keyboard_open());
        home.press_gamepad(Keysym::F23);
        home.press_gamepad(Keysym::Return);
        assert_eq!(home.search, "Q");
        for _ in 0..4 {
            home.press_gamepad(Keysym::Down);
        }
        for _ in 0..4 {
            home.press_gamepad(Keysym::Right);
        }
        home.press_gamepad(Keysym::Return);
        assert!(!home.search_field && !home.text_keyboard_open());
        assert_eq!(home.search_indices(), [0]);
        assert_eq!(home.overlay, Overlay::Search);
    }

    #[test]
    fn physical_keyboard_pointer_and_dpad_can_alternate() {
        let mut home = search();
        home.press(Keysym::Up);
        home.press(Keysym::KP_Enter);
        assert!(home.text_keyboard_open());
        home.press(Keysym::q);
        home.press(Keysym::e);
        home.press_gamepad(Keysym::ISO_Left_Tab);
        home.press(Keysym::u);
        assert_eq!(home.query_with_caret(), "qu│e");
        home.press_gamepad(Keysym::F8);
        assert_eq!(home.search, "qe");
        home.press_gamepad(Keysym::Escape);
        assert!(home.search_field && !home.text_keyboard_open());
        home.click(420. / 1280., 100. / 720.);
        assert!(home.text_keyboard_open());
        home.press(Keysym::Delete);
        let Rect(x, y, w, h) = rect(PANEL, 2, 0);
        home.click((x + w / 2.) / 1280., (y + h / 2.) / 720.);
        assert_eq!(home.search, "q");
        home.press_gamepad(Keysym::F24);
        assert!(!home.search_field && !home.text_keyboard_open());
    }

    #[test]
    fn empty_search_stays_editable_and_suggestions_do_not_launch() {
        let mut home = search();
        home.press(Keysym::x);
        home.press(Keysym::Return);
        assert!(home.text_keyboard_open());
        home.press(Keysym::BackSpace);
        home.press(Keysym::q);
        home.press(Keysym::Up);
        home.press(Keysym::Up);
        home.press(Keysym::Return);
        assert_eq!(home.search, "Quest");
        assert_eq!(home.overlay, Overlay::Search);
        assert!(!home.search_field && !home.text_keyboard_open());
    }
}
