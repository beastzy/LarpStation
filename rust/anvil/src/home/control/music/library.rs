//! Spotify library navigation and shared pointer / controller geometry.
use super::*;
use crate::home::{
    native::ellipsized,
    spotify_library::{valid_client, Library, Request as Job, Row, View, LIMIT, REDIRECT},
};

const ACTION: Rect = Rect(1100., 43., 336., 78.);
const REFRESH: Rect = Rect(818., 43., 248., 78.);
const SIGN_IN: Rect = Rect(70., 435., 417., 90.);
const EXTERNAL: Rect = Rect(530., 435., 336., 90.);
const ADVANCED: Rect = Rect(908., 435., 310., 90.);
const HEX: &[u8] = b"0123456789abcdef";
const BACK_PAGE: Rect = Rect(1070., 575., 78., 68.);
const NEXT_PAGE: Rect = Rect(1364., 575., 78., 68.);

fn key(i: usize) -> Rect {
    match i {
        16 => Rect(68., 494., 430., 76.),
        17 => Rect(534., 494., 350., 76.),
        18 => Rect(920., 494., 514., 76.),
        19 => ACTION,
        _ => Rect(
            68. + 174. * (i % 8) as f64,
            304. + 91. * (i / 8) as f64,
            146.,
            67.,
        ),
    }
}
fn row(i: usize) -> Rect {
    Rect(59., 146. + 84. * i as f64, 1382., 76.)
}

impl Library {
    fn setup_key(&mut self, sym: Keysym) -> HomeAction {
        let i = self.keypad;
        self.message = None;
        match sym {
            Keysym::Down if i == 19 => self.keypad = 7,
            Keysym::Up if i < 8 && self.has_personal() => self.keypad = 19,
            Keysym::Left if (17..=18).contains(&i) || i < 16 && i % 8 > 0 => self.keypad -= 1,
            Keysym::Right if (16..18).contains(&i) || i < 16 && i % 8 < 7 => self.keypad += 1,
            Keysym::Up if (16..=18).contains(&i) => self.keypad = [9, 11, 14][i - 16],
            Keysym::Up if (8..16).contains(&i) => self.keypad -= 8,
            Keysym::Down if i < 8 => self.keypad += 8,
            Keysym::Down if i < 16 => {
                self.keypad = match i {
                    8..=10 => 16,
                    11..=12 => 17,
                    _ => 18,
                }
            }
            Keysym::BackSpace => {
                self.draft.pop();
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space => match i {
                16 => {
                    return HomeAction::Command {
                        program: "xdg-open".into(),
                        arguments: vec!["https://developer.spotify.com/dashboard".into()],
                        hide_home: true,
                    }
                }
                17 => {
                    self.draft.pop();
                }
                19 => self.start(Job::Reset),
                18 if valid_client(&self.draft) => self.start(Job::PersonalLogin),
                18 => self.message = Some("Enter the 32 characters of your public Client ID."),
                _ if self.draft.len() < 32 => self.draft.push(HEX[i] as char),
                _ => (),
            },
            _ => {
                if let Some(c) = sym.key_char().filter(|c| c.is_ascii_hexdigit()) {
                    if self.draft.len() < 32 {
                        self.draft.push(c.to_ascii_lowercase());
                    }
                }
            }
        }
        if self.draft.len() == 32
            && i < 16
            && !matches!(sym, Keysym::Left | Keysym::Right | Keysym::Down | Keysym::Up)
        {
            self.keypad = 18;
        }
        HomeAction::None
    }

    fn browse(&mut self, sym: Keysym) {
        let tracks = self.view == View::Tracks;
        let page = self.page();
        let pos = page.focus;
        let offset = page.offset;
        let id = if tracks {
            self.playlist().map(|p| p.id.clone()).unwrap_or_default()
        } else {
            String::new()
        };
        self.message = None;
        match sym {
            Keysym::Up if pos > 0 => {
                self.sign_out_focus = false;
                self.page_mut().focus -= 1;
            }
            Keysym::Left | Keysym::Right if !tracks && pos == 0 => self.sign_out_focus = sym == Keysym::Right,
            Keysym::Down if pos < self.page().rows.len() => self.page_mut().focus += 1,
            Keysym::Left | Keysym::ISO_Left_Tab if offset >= LIMIT => self.load(id, offset - LIMIT),
            Keysym::Right | Keysym::Tab | Keysym::Down if offset + LIMIT < self.page().total => {
                self.load(id, offset + LIMIT)
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                if pos == 0 && !tracks {
                    if self.sign_out_focus {
                        self.start(Job::SignOut);
                    } else {
                        self.load(String::new(), 0);
                    }
                } else if tracks {
                    let position = pos
                        .checked_sub(1)
                        .and_then(|i| self.tracks.rows.get(i))
                        .map(|r| r.position);
                    self.start(Job::Play { id, position });
                } else if let Some(list) = self.playlist() {
                    self.load(list.id.clone(), 0);
                }
            }
            _ => (),
        }
    }
}

impl Home {
    pub(in crate::home) fn preview_spotify_library(&mut self, view: &str) {
        let lib = &mut self.spotify_library;
        lib.view = match view {
            "music-setup" => View::Setup,
            "music-connect" => View::Connect,
            "music-library" => View::Lists,
            "music-tracks" => View::Tracks,
            _ => return,
        };
        lib.saved = true;
        lib.lists.total = 13;
        lib.lists.focus = 1;
        lib.tracks.focus = 2;
        lib.tracks.total = 36;
        for (i, (playlist, track, artist)) in [
            ("Midnight Drive", "After Hours", "Satellite Club"),
            ("On Repeat", "Coastline", "Mae Carter"),
            ("Focus Mode", "Keep It Moving", "The Avenue"),
            ("Weekend Rotation", "Second Sun", "Northbound"),
            ("Late Night Jazz", "Full Circle", "Eighty Eight"),
        ]
        .iter()
        .enumerate()
        {
            lib.lists.rows.push(Row {
                title: playlist.to_string(),
                detail: if i == 1 { "Spotify" } else { "LarpStation" }.into(),
                extra: format!("{} tracks", 36 + i * 8),
                position: i,
                ..Default::default()
            });
            lib.tracks.rows.push(Row {
                title: track.to_string(),
                detail: artist.to_string(),
                extra: format!("3:{:02}", 12 + i * 7),
                position: i,
                ..Default::default()
            });
        }
    }

    pub(super) fn press_library_panel(&mut self, sym: Keysym) -> HomeAction {
        let lib = &mut self.spotify_library;
        let mut action = HomeAction::None;
        if sym == Keysym::Escape {
            if matches!(lib.pending, Some(Job::SignOut | Job::Reset)) {
                return action;
            }
            if lib.pending.is_some() {
                lib.cancel();
            } else {
                lib.message = None;
                lib.view = match lib.view {
                    View::Tracks => View::Lists,
                    View::Setup if lib.configured() => {
                        lib.keypad = 2;
                        View::Connect
                    }
                    _ => View::Player,
                };
                if !lib.open() {
                    self.control_row = PRIMARY;
                }
            }
        } else if lib.pending.is_none() {
            match lib.view {
                View::Setup => action = lib.setup_key(sym),
                View::Connect => match sym {
                    Keysym::Left => lib.keypad = lib.keypad.saturating_sub(1),
                    Keysym::Right => lib.keypad = (lib.keypad + 1).min(2),
                    Keysym::Return | Keysym::KP_Enter | Keysym::space => match lib.keypad {
                        0 => lib.start(Job::Login),
                        1 => return self.open_spotify(),
                        _ => lib.advanced(),
                    },
                    _ => (),
                },
                View::Lists | View::Tracks => lib.browse(sym),
                View::Player => (),
            }
        }
        self.changed();
        action
    }

    pub(super) fn click_library_panel(&mut self, x: f64, y: f64) -> HomeAction {
        let lib = &mut self.spotify_library;
        if lib.pending.is_some() {
            return HomeAction::None;
        }
        let inside = |r: Rect| r.contains(x, y);
        match lib.view {
            View::Setup => {
                if let Some(i) = (0..if lib.has_personal() { 20 } else { 19 }).find(|&i| inside(key(i))) {
                    lib.keypad = i;
                } else {
                    return HomeAction::None;
                }
            }
            View::Connect if inside(SIGN_IN) => lib.keypad = 0,
            View::Connect if inside(EXTERNAL) => lib.keypad = 1,
            View::Connect if inside(ADVANCED) => lib.keypad = 2,
            View::Tracks | View::Lists => {
                if inside(BACK_PAGE) {
                    return self.press_library_panel(Keysym::ISO_Left_Tab);
                }
                if inside(NEXT_PAGE) {
                    return self.press_library_panel(Keysym::Tab);
                }
                if inside(ACTION) || lib.view == View::Lists && inside(REFRESH) {
                    lib.sign_out_focus = inside(ACTION);
                    lib.page_mut().focus = 0;
                } else if let Some(i) = (0..lib.page().rows.len()).find(|&i| inside(row(i))) {
                    lib.page_mut().focus = i + 1;
                } else {
                    return HomeAction::None;
                }
            }
            _ => return HomeAction::None,
        }
        self.press_library_panel(Keysym::Return)
    }

    pub(super) fn music_pill(&self, cr: &Context, r: Rect, text: &str, focused: bool) -> Result<(), Error> {
        let Rect(x, y, w, h) = r;
        rounded(cr, x, y, w, h, h / 2.);
        if focused {
            let (r, g, b) = self.music_accent();
            cr.set_source_rgb(r, g, b);
        } else {
            cr.set_source_rgba(1., 1., 1., 0.11);
        }
        cr.fill()?;
        tab_label(
            cr,
            text,
            (x + w / 2., y + h / 2.),
            34.,
            700,
            if focused { (0., 0., 0.) } else { WHITE },
        );
        if focused {
            self.focus_ring(cr, Rect(x - 7., y - 7., w + 14., h + 14.), h / 2. + 7.)?;
        }
        Ok(())
    }

    pub(super) fn paint_library_panel(&self, cr: &Context) -> Result<(), Error> {
        let lib = &self.spotify_library;
        let busy = lib.pending.is_some();
        let hint = match lib.view {
            View::Setup => {
                label(cr, "Advanced", (425., 98.), 46., 700, WHITE, Align::Left);
                label(
                    cr,
                    "Create a Web API app in the developer dashboard. Register this redirect URI",
                    (70., 165.),
                    31.,
                    450,
                    MUTED,
                    Align::Left,
                );
                label(cr, REDIRECT, (70., 209.), 34., 650, GREEN, Align::Left);
                let id = format!("Client ID    {}{}", lib.draft, "·".repeat(32 - lib.draft.len()));
                label(cr, &id, (70., 268.), 36., 600, WHITE, Align::Left);
                label(
                    cr,
                    &format!("{}/32", lib.draft.len()),
                    (1428., 268.),
                    30.,
                    450,
                    MUTED,
                    Align::Right,
                );
                if lib.has_personal() {
                    self.music_pill(cr, key(19), "Use default", !busy && lib.keypad == 19)?;
                }
                for i in 0..19 {
                    let text = match i {
                        16 => "Developer dashboard".into(),
                        17 => "Delete".into(),
                        18 => "Sign in with Spotify".into(),
                        _ => (HEX[i] as char).to_string(),
                    };
                    self.music_pill(cr, key(i), &text, !busy && i == lib.keypad)?;
                }
                "Use only the public Client ID. Never enter a client secret."
            }
            View::Connect => {
                label(cr, "Your Library", (70., 234.), 66., 800, WHITE, Align::Left);
                label(
                    cr,
                    "Browse your playlists and play music on an active Spotify device.",
                    (70., 308.),
                    38.,
                    500,
                    WHITE,
                    Align::Left,
                );
                label(
                    cr,
                    "Spotify will ask for permission in your browser.",
                    (70., 368.),
                    36.,
                    450,
                    MUTED,
                    Align::Left,
                );
                self.music_pill(cr, SIGN_IN, "Sign in with Spotify", !busy && lib.keypad == 0)?;
                self.music_pill(cr, EXTERNAL, self.spotify_destination(), !busy && lib.keypad == 1)?;
                self.music_pill(cr, ADVANCED, "Advanced", !busy && lib.keypad == 2)?;
                "Back to player"
            }
            View::Lists | View::Tracks => {
                let tracks = lib.view == View::Tracks;
                let title = if tracks {
                    lib.playlist().map(|p| p.title.as_str()).unwrap_or("Tracks")
                } else {
                    "Your playlists"
                };
                short_label(cr, title, (405., 99.), if tracks { 650. } else { 388. }, 45., 700);
                let page = lib.page();
                self.music_pill(
                    cr,
                    ACTION,
                    if tracks { "Play all" } else { "Sign out" },
                    !busy && page.focus == 0 && (tracks || lib.sign_out_focus),
                )?;
                if !tracks {
                    self.music_pill(
                        cr,
                        REFRESH,
                        "Refresh",
                        !busy && page.focus == 0 && !lib.sign_out_focus,
                    )?;
                }
                if page.rows.is_empty() && !busy {
                    tab_label(
                        cr,
                        if tracks {
                            "No playable tracks on this page"
                        } else {
                            "No playlists here yet"
                        },
                        (750., 350.),
                        42.,
                        600,
                        MUTED,
                    );
                }
                for (i, item) in page.rows.iter().enumerate() {
                    let Rect(x, y, w, h) = row(i);
                    let selected = page.focus == i + 1;
                    let ink = if selected { GREEN } else { MUTED };
                    rounded(cr, x, y, w, h, 17.);
                    if selected {
                        cr.set_source_rgba(0.24, 0.82, 0.46, 0.17);
                    } else {
                        cr.set_source_rgba(1., 1., 1., 0.04);
                    }
                    cr.fill()?;
                    if selected {
                        self.focus_ring(cr, row(i), 17.)?;
                    }
                    if tracks {
                        tab_label(
                            cr,
                            &(item.position + 1).to_string(),
                            (x + 57., y + h / 2.),
                            31.,
                            600,
                            ink,
                        );
                    } else {
                        cr.set_source_rgb(ink.0, ink.1, ink.2);
                        for (dx, dy, a, b) in [(35., 23., 5., 30.), (48., 23., 5., 30.), (62., 23., 12., 30.)]
                        {
                            cr.move_to(x + dx, y + dy);
                            cr.rel_line_to(a - 5., b);
                        }
                        cr.set_line_width(5.);
                        cr.stroke()?;
                    }
                    short_label(cr, &item.title, (x + 109., y + 51.), 614., 36., 650);
                    ellipsized(cr, &item.detail, (x + 752., y + 50.), 331., 31., 450, 0.74);
                    label(
                        cr,
                        &item.extra,
                        (x + w - 91., y + 50.),
                        30.,
                        500,
                        ink,
                        Align::Right,
                    );
                    cr.save()?;
                    cr.translate(x + w - 48., y + 38.);
                    cr.set_source_rgb(ink.0, ink.1, ink.2);
                    if tracks {
                        cr.scale(0.49, 0.49);
                        glyph(cr, PLAY, false)?;
                    } else {
                        cr.move_to(-6., -12.);
                        cr.line_to(6., 0.);
                        cr.line_to(-6., 12.);
                        cr.stroke()?;
                    }
                    cr.restore()?;
                }
                if page.total > LIMIT {
                    for (rect, sign, enabled) in [
                        (BACK_PAGE, "‹", page.offset > 0),
                        (NEXT_PAGE, "›", page.offset + LIMIT < page.total),
                    ] {
                        let Rect(x, y, w, h) = rect;
                        tab_label(
                            cr,
                            sign,
                            (x + w / 2., y + h / 2.),
                            54.,
                            600,
                            if enabled { WHITE } else { (0.3, 0.3, 0.3) },
                        );
                    }
                    tab_label(
                        cr,
                        &format!("{} / {}", page.offset / LIMIT + 1, page.total.div_ceil(LIMIT)),
                        (1256., 611.),
                        30.,
                        550,
                        MUTED,
                    );
                }
                if tracks {
                    "Select to play    ·    Back to playlists"
                } else if !lib.saved {
                    "Session only    ·    Select to browse    ·    Back to player"
                } else {
                    "Select to browse    ·    Left / Right to turn pages"
                }
            }
            View::Player => return Ok(()),
        };
        let status = match lib.pending {
            Some(Job::Reset) => "Restoring the default Spotify connection…",
            Some(Job::Login | Job::PersonalLogin) => {
                "Finish signing in with Spotify in your browser. Back cancels."
            }
            Some(Job::Load { .. }) => "Loading your library…",
            Some(Job::SignOut) => "Signing out…",
            Some(Job::Play { .. }) => "Starting playback…",
            None => lib.message.unwrap_or(hint),
        };
        ellipsized(
            cr,
            status,
            (70., 622.),
            if lib.page().total > LIMIT && matches!(lib.view, View::Lists | View::Tracks) {
                980.
            } else {
                1350.
            },
            30.,
            500,
            if busy || lib.message.is_some() { 1. } else { 0.73 },
        );
        Ok(())
    }
}
