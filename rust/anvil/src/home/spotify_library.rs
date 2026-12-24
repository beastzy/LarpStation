//! Music library state is compositor-owned. The worker alone owns credentials.
mod api;
use super::{channel, AnvilState, Backend, Event, HomeAction};
pub(super) use api::REDIRECT;
use std::{
    fs,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    thread,
};

pub(super) const LIMIT: usize = 5;
#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum View {
    #[default]
    Player,
    Setup,
    Connect,
    Lists,
    Tracks,
}

#[derive(Default, Debug)]
pub(super) struct Row {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub extra: String,
    pub position: usize,
}
#[derive(Default, Debug)]
pub(super) struct Page {
    pub offset: usize,
    pub total: usize,
    pub rows: Vec<Row>,
    pub focus: usize,
}
#[derive(Debug, Clone)]
pub(super) enum Request {
    Login,
    PersonalLogin,
    Reset,
    SignOut,
    Load { id: String, offset: usize },
    Play { id: String, position: Option<usize> },
}
enum Reply {
    Browser(String),
    LoggedIn,
    SignedOut,
    Reset,
    Loaded(Page),
    Playing,
    Error(&'static str),
}

#[derive(Default, Debug)]
pub(super) struct Library {
    pub view: View,
    // Personal overrides are separate from a distributor's public OAuth ID.
    personal: String,
    shared: String,
    pub draft: String,
    pub keypad: usize,
    pub lists: Page,
    pub tracks: Page,
    pub pending: Option<Request>,
    pub message: Option<&'static str>,
    pub connected: bool,
    pub saved: bool,
    refreshed: Option<std::time::Instant>,
    pub sign_out_focus: bool,
    generation: Arc<AtomicU64>,
    tx: Option<mpsc::Sender<(u64, String, Request)>>,
}

pub(super) fn valid_client(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Library {
    fn configure(&mut self, personal: &str, shared: &str) {
        self.personal = personal.trim().to_owned();
        self.shared = shared.trim().to_owned();
        if !valid_client(&self.personal) {
            self.personal.clear();
        }
        if !valid_client(&self.shared) {
            self.shared.clear();
        }
    }

    pub fn configured(&self) -> bool {
        self.has_personal() || !self.shared.is_empty()
    }

    pub fn has_personal(&self) -> bool {
        !self.personal.is_empty()
    }

    pub fn advanced(&mut self) {
        self.view = View::Setup;
        self.message = None;
        self.draft.clone_from(&self.personal);
        self.keypad = if self.has_personal() { 17 } else { 0 };
    }

    pub fn open(&self) -> bool {
        self.view != View::Player
    }
    pub fn start(&mut self, req: Request) {
        if self.pending.is_some() {
            return;
        }
        let client = match req {
            Request::PersonalLogin => &self.draft,
            _ if self.has_personal() => &self.personal,
            _ => &self.shared,
        };
        if !valid_client(client) {
            self.view = View::Player;
            return;
        }
        let id = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.message = None;
        if self
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send((id, client.clone(), req.clone())).is_ok())
        {
            self.pending = Some(req);
        } else {
            self.message = Some("Music service unavailable. Try again after signing in to LarpStation.");
        }
    }
    pub fn cancel(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.pending = None;
        self.message = None;
    }
    pub fn page(&self) -> &Page {
        if self.view == View::Tracks {
            &self.tracks
        } else {
            &self.lists
        }
    }
    pub fn page_mut(&mut self) -> &mut Page {
        if self.view == View::Tracks {
            &mut self.tracks
        } else {
            &mut self.lists
        }
    }
    pub fn playlist(&self) -> Option<&Row> {
        self.lists.rows.get(self.lists.focus.checked_sub(1)?)
    }
    pub fn load(&mut self, id: String, offset: usize) {
        self.start(Request::Load { id, offset });
    }
    // Only a previously configured account may be restored silently. No
    // authorization page is opened unless the user explicitly selects it.
    pub fn preview_playlists(&mut self) {
        if self.configured()
            && !self.open()
            && self.pending.is_none()
            && self.refreshed.is_none_or(|at| at.elapsed().as_secs() >= 60)
        {
            self.refreshed = Some(std::time::Instant::now());
            self.load(String::new(), 0);
        }
    }
    pub fn enter(&mut self) {
        self.message = None;
        if !self.configured() {
            self.view = View::Player;
        } else if self.connected {
            self.view = View::Lists;
        } else {
            self.view = View::Connect;
            self.keypad = 0;
            self.load(String::new(), 0);
        }
    }
    fn complete(&mut self, reply: Reply, saved: bool) {
        let req = self.pending.take();
        let preview = self.view == View::Player && matches!(&req,Some(Request::Load{id,..}) if id.is_empty());
        self.saved = saved;
        self.sign_out_focus = false;
        self.message = None;
        match reply {
            Reply::LoggedIn => {
                if matches!(req, Some(Request::PersonalLogin)) {
                    self.personal = std::mem::take(&mut self.draft);
                }
                self.connected = true;
                self.view = View::Lists;
                self.load(String::new(), 0);
            }
            Reply::Reset => {
                self.personal.clear();
                self.draft.clear();
                self.lists = Page::default();
                self.tracks = Page::default();
                self.connected = false;
                self.view = View::Player;
            }
            Reply::SignedOut => {
                self.lists = Page::default();
                self.tracks = Page::default();
                self.connected = false;
                self.view = View::Connect;
                self.keypad = 0;
                self.message = Some("Signed out of LarpStation.");
            }
            Reply::Loaded(mut page) => {
                let Some(Request::Load { id, .. }) = req else {
                    return;
                };
                self.connected = true;
                page.focus = usize::from(!page.rows.is_empty());
                if id.is_empty() {
                    self.lists = page;
                    self.tracks = Page::default();
                    if !preview {
                        self.view = View::Lists;
                    }
                } else {
                    self.tracks = page;
                    self.view = View::Tracks;
                }
            }
            Reply::Playing => self.message = Some("Playing on your active Spotify device."),
            Reply::Error(msg) if preview => {
                if matches!(msg, api::AUTH | api::DENIED) {
                    self.lists = Page::default();
                    self.tracks = Page::default();
                    self.connected = false;
                }
            }
            Reply::Error(msg) => {
                if matches!(req, Some(Request::PersonalLogin)) {
                    self.view = View::Setup;
                } else if msg == api::AUTH
                    || msg == api::DENIED
                        && matches!(req, Some(Request::Load { ref id, .. }) if id.is_empty())
                {
                    self.lists = Page::default();
                    self.tracks = Page::default();
                    self.connected = false;
                    self.view = View::Connect;
                    self.keypad = 0;
                }
                self.message = if msg == api::DENIED {
                    self.keypad = 1;
                    Some("Spotify denied library access. Open Spotify to browse there.")
                } else {
                    Some(msg)
                };
            }
            Reply::Browser(_) => unreachable!(),
        }
    }
}

pub(super) fn install<B: Backend + 'static>(state: &mut AnvilState<B>) {
    if state.home.spotify_library.tx.is_some() {
        return;
    }
    let file = gio::glib::user_config_dir().join("larpstation/spotify-client-id");
    let personal = fs::read_to_string(&file).unwrap_or_default();
    let shared = std::env::var("LARPSTATION_SPOTIFY_CLIENT_ID")
        .ok()
        .filter(|id| valid_client(id.trim()))
        .unwrap_or_else(|| {
            option_env!("LARPSTATION_SPOTIFY_SHARED_CLIENT_ID")
                .unwrap_or_default()
                .into()
        });
    state.home.spotify_library.configure(&personal, &shared);
    let (tx, rx) = mpsc::channel::<(u64, String, Request)>();
    let (send, receive) = channel::<(u64, Reply, bool)>();
    if state
        .handle
        .insert_source(receive, |event, _, state| {
            let Event::Msg((id, reply, saved)) = event else {
                return;
            };
            let lib = &mut state.home.spotify_library;
            if id != lib.generation.load(Ordering::Relaxed) {
                return;
            }
            if let Reply::Browser(url) = reply {
                state.apply_home_action(HomeAction::Command {
                    program: "xdg-open".into(),
                    arguments: vec![url],
                    hide_home: true,
                });
                return;
            }
            let return_from_browser = matches!(reply, Reply::LoggedIn)
                || matches!(lib.pending, Some(Request::Login | Request::PersonalLogin))
                    && matches!(reply, Reply::Error("Spotify sign-in cancelled."));
            lib.complete(reply, saved);
            if return_from_browser && state.home.launch.is_none() {
                if !state.home.control_open() {
                    state.apply_home_action(HomeAction::ToggleControl);
                }
                if state.home.control_open() {
                    state.home.return_to_music();
                }
            }
            state.home.refresh_music_focus(false);
            state.home.changed();
        })
        .is_err()
    {
        return;
    }
    let generation = state.home.spotify_library.generation.clone();
    state.home.spotify_library.tx = Some(tx);
    thread::spawn(move || {
        let mut account = api::Account::default();
        for (id, client, req) in rx {
            let cancelled = || id != generation.load(Ordering::Relaxed);
            if cancelled() {
                continue;
            }
            let result = match req {
                Request::Reset => account.disconnect().and_then(|_| match fs::remove_file(&file) {
                    Ok(()) => Ok(Reply::Reset),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Reply::Reset),
                    Err(_) => Err("Couldn’t remove personal settings. Check file permissions."),
                }),
                Request::Login | Request::PersonalLogin => {
                    let personal = matches!(req, Request::PersonalLogin);
                    let open = |url| {
                        let _ = send.send((id, Reply::Browser(url), false));
                    };
                    account.connect(&client, open, cancelled).map(|_| {
                        if personal
                            && fs::create_dir_all(file.parent().unwrap())
                                .and_then(|_| fs::write(&file, &client))
                                .is_err()
                        {
                            tracing::warn!("Could not save the Spotify Client ID");
                        }
                        Reply::LoggedIn
                    })
                }
                Request::SignOut => account.disconnect().map(|_| Reply::SignedOut),
                Request::Load { id, offset } => account.load(&client, &id, offset).map(Reply::Loaded),
                Request::Play { id, position } => {
                    account.play(&client, &id, position).map(|_| Reply::Playing)
                }
            };
            if send
                .send((id, result.unwrap_or_else(Reply::Error), account.saved()))
                .is_err()
            {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::{Home, Keysym};

    fn music() -> Home {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.swap_confirm = false;
        home.apps.clear();
        home.toggle_control();
        home.preview_music(false);
        home.press_gamepad(Keysym::Up);
        home
    }

    #[test]
    fn default_sign_in_uses_the_web_player_without_an_api_request() {
        let mut home = music();
        let (tx, rx) = mpsc::channel();
        home.spotify_library.tx = Some(tx);
        assert!(matches!(home.press_gamepad(Keysym::Return),
            HomeAction::Command {program,arguments,hide_home:true}
            if program=="xdg-open" && arguments==["https://open.spotify.com/"]));
        assert_eq!(home.spotify_library.view, View::Player);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn shared_sign_in_does_not_request_or_save_a_personal_id() {
        let mut home = music();
        let (tx, rx) = mpsc::channel();
        home.spotify_library.tx = Some(tx);
        let shared = "b".repeat(32);
        home.spotify_library.configure("invalid", &shared);
        home.press_gamepad(Keysym::Return);
        assert!(matches!(rx.try_recv(),Ok((_,id, Request::Load{..})) if id==shared));
        home.spotify_library.complete(Reply::Error(api::AUTH), false);
        assert_eq!(home.spotify_library.view, View::Connect);
        home.press_gamepad(Keysym::Return);
        assert!(matches!(rx.try_recv(),Ok((_,id, Request::Login)) if id==shared));
        home.spotify_library.complete(Reply::LoggedIn, true);
        assert!(!home.spotify_library.has_personal());
        assert!(matches!(rx.try_recv(),Ok((_,id, Request::Load{..})) if id==shared));
        home.spotify_library.complete(Reply::Error(api::DENIED), true);
        assert_eq!(home.spotify_library.view, View::Connect);
        assert_eq!(home.spotify_library.keypad, 1);
        assert!(matches!(
            home.press_gamepad(Keysym::Return),
            HomeAction::Command { .. }
        ));
        assert_eq!(home.spotify_library.view, View::Player);
    }

    #[test]
    fn personal_override_can_be_removed_from_advanced() {
        let mut home = music();
        let (tx, rx) = mpsc::channel();
        home.spotify_library.tx = Some(tx);
        let personal = "c".repeat(32);
        home.spotify_library.configure(&personal, "");
        home.press_gamepad(Keysym::Return);
        assert!(matches!(rx.try_recv(),Ok((_,id,Request::Load{..})) if id==personal));
        home.spotify_library.complete(Reply::Error(api::AUTH), false);
        for key in [Keysym::Right, Keysym::Right, Keysym::Return] {
            home.press_gamepad(key);
        }
        assert_eq!(home.spotify_library.view, View::Setup);
        assert_eq!(home.spotify_library.draft, personal);
        for key in [Keysym::Up, Keysym::Up, Keysym::Up, Keysym::Return] {
            home.press_gamepad(key);
        }
        assert!(matches!(rx.try_recv(),Ok((_,id,Request::Reset)) if id==personal));
        home.spotify_library.complete(Reply::Reset, false);
        assert_eq!(home.spotify_library.view, View::Player);
        assert!(!home.spotify_library.configured());
    }

    #[test]
    fn controller_setup_paging_play_and_back() {
        let mut home = music();
        let (tx, rx) = mpsc::channel();
        home.spotify_library.tx = Some(tx);
        for key in [Keysym::Right, Keysym::Return] {
            home.press_gamepad(key);
        }
        assert_eq!(home.spotify_library.view, View::Setup);
        home.press_gamepad(Keysym::Right);
        for _ in 0..32 {
            home.press_gamepad(Keysym::Return);
        }
        home.press_gamepad(Keysym::Return);
        let (_, client, req) = rx.try_recv().unwrap();
        assert!(matches!(req, Request::PersonalLogin));
        assert_eq!(client, "1".repeat(32));
        home.spotify_library.complete(Reply::LoggedIn, true);
        assert!(matches!(
            rx.try_recv(),
            Ok((_, _, Request::Load { offset: 0, .. }))
        ));
        home.spotify_library.complete(
            Reply::Loaded(Page {
                rows: vec![Row::default()],
                total: 9,
                ..Default::default()
            }),
            true,
        );
        home.press_gamepad(Keysym::Right);
        assert!(matches!(
            rx.try_recv(),
            Ok((_, _, Request::Load { offset: 5, .. }))
        ));
        home.spotify_library.complete(
            Reply::Loaded(Page {
                rows: vec![
                    Row::default(),
                    Row {
                        id: "PL".into(),
                        ..Default::default()
                    },
                ],
                total: 9,
                offset: 5,
                ..Default::default()
            }),
            true,
        );
        home.press_gamepad(Keysym::Down);
        home.press_gamepad(Keysym::Return);
        assert!(matches!(rx.try_recv(),Ok((_,_,Request::Load{id,offset:0})) if id=="PL"));
        home.spotify_library.complete(
            Reply::Loaded(Page {
                rows: vec![Row {
                    position: 3,
                    ..Default::default()
                }],
                total: 4,
                ..Default::default()
            }),
            true,
        );
        home.press_gamepad(Keysym::Return);
        assert!(matches!(rx.try_recv(),Ok((_,_,Request::Play{id,position:Some(3)})) if id=="PL"));
        home.spotify_library.complete(Reply::Playing, true);
        home.press_gamepad(Keysym::Escape);
        assert_eq!(home.spotify_library.view, View::Lists);
        assert_eq!(home.spotify_library.lists.focus, 2);
        assert_eq!(home.spotify_library.lists.offset, 5);
        home.press_gamepad(Keysym::Escape);
        assert!(!home.spotify_library.open());
        home.press_gamepad(Keysym::Escape);
        assert!(home.control_panel.is_none());
    }

    #[test]
    fn cancelled_load_cannot_replace_new_view() {
        let (tx, rx) = mpsc::channel();
        let mut lib = Library {
            shared: "a".repeat(32),
            tx: Some(tx),
            ..Default::default()
        };
        lib.enter();
        let (id, _, _) = rx.try_recv().unwrap();
        lib.cancel();
        assert_ne!(id, lib.generation.load(Ordering::Relaxed));
        assert!(lib.pending.is_none());
    }
}
