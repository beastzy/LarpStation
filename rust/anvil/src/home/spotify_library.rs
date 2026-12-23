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
    SignOut,
    Load { id: String, offset: usize },
    Play { id: String, position: Option<usize> },
}
enum Reply {
    Browser(String),
    LoggedIn,
    SignedOut,
    Loaded(Page),
    Playing,
    Error(&'static str),
}

#[derive(Default, Debug)]
pub(super) struct Library {
    pub view: View,
    pub client: String,
    pub draft: String,
    pub keypad: usize,
    pub lists: Page,
    pub tracks: Page,
    pub pending: Option<Request>,
    pub message: Option<&'static str>,
    pub connected: bool,
    pub saved: bool,
    pub sign_out_focus: bool,
    generation: Arc<AtomicU64>,
    tx: Option<mpsc::Sender<(u64, String, Request)>>,
}

pub(super) fn valid_client(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Library {
    pub fn open(&self) -> bool {
        self.view != View::Player
    }
    pub fn start(&mut self, req: Request) {
        if self.pending.is_some() {
            return;
        }
        if !valid_client(&self.client) {
            self.view = View::Setup;
            return;
        }
        let id = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.message = None;
        if self
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send((id, self.client.clone(), req.clone())).is_ok())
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
    pub fn enter(&mut self) {
        self.message = None;
        if !valid_client(&self.client) {
            self.view = View::Setup;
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
        self.saved = saved;
        self.sign_out_focus = false;
        self.message = None;
        match reply {
            Reply::LoggedIn => {
                self.connected = true;
                self.view = View::Lists;
                self.load(String::new(), 0);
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
                    self.view = View::Lists;
                } else {
                    self.tracks = page;
                    self.view = View::Tracks;
                }
            }
            Reply::Playing => self.message = Some("Playing on your active Spotify device."),
            Reply::Error(msg) => {
                if api::needs_login(msg) {
                    self.lists = Page::default();
                    self.tracks = Page::default();
                    self.connected = false;
                    self.view = View::Connect;
                    self.keypad = 0;
                }
                self.message = Some(msg);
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
    let client = fs::read_to_string(&file)
        .ok()
        .or_else(|| std::env::var("LARPSTATION_SPOTIFY_CLIENT_ID").ok())
        .unwrap_or_default();
    if valid_client(client.trim()) {
        state.home.spotify_library.client = client.trim().to_owned();
    }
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
                || matches!(lib.pending, Some(Request::Login))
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
                Request::Login => {
                    let open = |url| {
                        let _ = send.send((id, Reply::Browser(url), false));
                    };
                    account.connect(&client, open, cancelled).map(|_| {
                        if fs::create_dir_all(file.parent().unwrap())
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

    #[test]
    fn controller_setup_paging_play_and_back() {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.swap_confirm = false;
        home.toggle_control();
        home.preview_music(false);
        let (tx, rx) = mpsc::channel();
        home.spotify_library.tx = Some(tx);
        for key in [Keysym::Left, Keysym::Return] {
            home.press_gamepad(key);
        }
        assert_eq!(home.spotify_library.view, View::Setup);
        home.press_gamepad(Keysym::Right);
        for _ in 0..32 {
            home.press_gamepad(Keysym::Return);
        }
        home.press_gamepad(Keysym::Return);
        let (_, client, req) = rx.try_recv().unwrap();
        assert!(matches!(req, Request::Login));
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
            client: "a".repeat(32),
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
