//! Check and install updates outside the compositor event loop.
mod installer;
pub(super) mod password;
mod review;
use review::Review;
use std::{process::Command, thread, time::Duration};

use cairo::{Context, LinearGradient};

use super::{
    channel,
    native::{label, Align},
    rounded,
    visual::Rect,
    AnvilState, Backend, Cue, Event, Home, HomeAction, Keysym, Layout, Overlay, Page, DESIGN_WIDTH,
};

pub(super) fn install<B: Backend + 'static>(state: &mut AnvilState<B>) {
    let root = &state.home.root;
    if std::env::var("CONSOLE_DE_WAYLAND_MODE").as_deref() != Ok("native")
        || !root.join("state/update-source.json").is_file()
    {
        return;
    }
    let helper = root.join("bin/ps5-wc-updates");
    let (send, receive) = channel::<String>();
    if state
        .handle
        .insert_source(receive, |event, _, state| {
            if let Event::Msg(message) = event {
                state.home.notify(&message, super::Cue::Interactive);
            }
        })
        .is_err()
    {
        return;
    }
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(30));
        let mut last_notice = String::new();
        loop {
            let result = Command::new(&helper).args(["check", "--quiet"]).output();
            let success = result.as_ref().is_ok_and(|out| out.status.success());
            if let Ok(out) = result {
                if success {
                    let message = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                    if !message.is_empty() && message != last_notice && send.send(message.clone()).is_err() {
                        break;
                    }
                    last_notice = message;
                }
            }
            // Retry a transient network failure without polling on the frame path.
            thread::sleep(Duration::from_secs(if success { 6 * 3600 } else { 15 * 60 }));
        }
    });
}

#[derive(Debug)]
pub(super) enum Screen {
    Checking(u64),
    Current,
    Options { items: Vec<Component>, cursor: usize, online: bool },
    Confirm { item: Component, install: bool },
    Complete(&'static str),
    Available {
        review: Review,
        install: bool,
    },
    Running {
        component: Option<Component>,
        progress: u8,
        password: Option<password::Password>,
    },
    Installed {
        login_screen: bool,
        cursor: usize,
    },
    Failed(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Component { LarpIn, Steam, Spotify, Enable, Restore }

#[derive(Clone, Copy)]
enum Finish {
    Later,
    LogOut,
    Restart,
}

impl Finish {
    fn choices(login_screen: bool) -> &'static [Self] {
        if login_screen {
            &[Self::Later, Self::Restart]
        } else {
            &[Self::Later, Self::LogOut, Self::Restart]
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Later => "Later",
            Self::LogOut => "Log Out",
            Self::Restart => "Restart",
        }
    }

    fn action(self) -> HomeAction {
        match self {
            Self::Later => HomeAction::None,
            Self::LogOut => HomeAction::Quit,
            Self::Restart => HomeAction::run("systemctl", &["reboot"]),
        }
    }
}

impl Component {
    fn details(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::LarpIn => ("larp-in", "Install Larp-In", "Add a separate SDDM login screen and keep the current default."),
            Self::Steam => ("steam", "Install Steam", "Install Steam from Flathub for this user."),
            Self::Spotify => ("spotify", "Install Spotify", "Install Spotify from Flathub for this user."),
            Self::Enable => ("enable", "Use Larp-In", "Use Larp-In at the next boot. You can switch back at sign-in."),
            Self::Restore => ("restore", "Restore original login screen", "Use the system login manager at the next boot."),
        }
    }
}

impl Screen {
    pub(super) fn optional(status: &str, online: bool) -> Self {
        let installed = |value| status.lines().any(|s| s == value);
        let mut items = vec![if !installed("larp-in") {
            Component::LarpIn
        } else if installed("selected") {
            Component::Restore
        } else {
            Component::Enable
        }];
        if !installed("steam") { items.push(Component::Steam); }
        if !installed("spotify") { items.push(Component::Spotify); }
        Self::Options { items, cursor: 0, online }
    }

    pub(super) fn login_choice() -> Self {
        Self::Confirm { item: Component::Enable, install: false }
    }

    pub(super) fn content_half_height(&self) -> f64 {
        match self {
            Self::Options { .. } | Self::Running { password: Some(_), .. } => 420.,
            Self::Available { review, .. } => review.half_height(),
            _ => 170.,
        }
    }

    fn selection(&self) -> usize {
        match self {
            Self::Options { cursor, .. } | Self::Installed { cursor, .. } => *cursor,
            Self::Confirm { install, .. } | Self::Available { install, .. } => usize::from(*install),
            _ => 0,
        }
    }
}

impl Home {
    fn report_update(&mut self, screen: Screen) {
        if self.update_screen_visible() {
            match &screen {
                Screen::Confirm { .. } | Screen::Available { .. } | Screen::Installed { .. } => self.cue(Cue::Dialog),
                Screen::Failed(_) => self.cue(Cue::ErrorDialog),
                _ => {}
            }
        }
        self.update_screen = Some(screen);
        self.changed();
    }
}

pub(crate) fn check<B: Backend + 'static>(state: &mut AnvilState<B>) {
    let Some(Screen::Checking(request)) = state.home.update_screen else {
        return;
    };
    let root = &state.home.root;
    if !root.join("state/update-source.json").is_file() {
        state.home.report_update(Screen::Failed("No update branch is configured."));
        return;
    }

    let helper = root.join("bin/ps5-wc-updates");
    let (send, receive) = channel();
    if state
        .handle
        .insert_source(receive, move |event, _, state| {
            if let Event::Msg(result) = event {
                if !matches!(state.home.update_screen, Some(Screen::Checking(id)) if id == request) {
                    return;
                }
                state.home.report_update(result);
            }
        })
        .is_err()
    {
        state.home.report_update(Screen::Failed("Could not start the update check."));
        return;
    }

    thread::spawn(move || {
        let result = Command::new(&helper).args(["check", "--review"]).output();
        // Discovery can spawn Flatpak and Snap. Keep it off the frame thread.
        let options = |online| {
            let script = helper.parent()?.parent()?.join("install.sh");
            let status = Command::new(script).args(["--component", "status"]).output().ok()?;
            status.status.success().then(|| Screen::optional(&String::from_utf8_lossy(&status.stdout), online))
        };
        let dialog = match result {
            Ok(output) if output.status.success() => {
                if output.stdout.is_empty() {
                    options(true).unwrap_or(Screen::Current)
                } else if let Some(review) = Review::parse(&output.stdout) {
                    Screen::Available { review, install: false }
                } else {
                    Screen::Failed("Could not read the changelog. Check for updates again.")
                }
            }
            Ok(output) if output.status.code() == Some(3) => {
                Screen::Failed("Could not load the changelog. Check for updates again.")
            }
            _ => options(false).unwrap_or(Screen::Failed("Could not check for updates. Try again.")),
        };
        let _ = send.send(dialog);
    });
}

pub(crate) fn apply<B: Backend + 'static>(state: &mut AnvilState<B>, revision: String, component: bool) {
    let (send, receive) = channel();
    if state
        .handle
        .insert_source(receive, |event, _, state| {
            let Event::Msg(message) = event else { return };
            let Some(Screen::Running { progress, password, component: task }) = &mut state.home.update_screen else {
                return;
            };
            match message {
                installer::Event::Progress(value) => *progress = (*progress).max(value),
                installer::Event::Password(connection, canceled) => {
                    *password = Some(password::Password::new(connection, canceled));
                    if state.home.update_screen_visible() { state.home.cue(Cue::Keyboard); }
                }
                installer::Event::Finished(true, _) => {
                    let finished = match task {
                        Some(Component::LarpIn) => Screen::Confirm { item: Component::Enable, install: false },
                        Some(Component::Steam) => Screen::Complete("Steam installed"),
                        Some(Component::Spotify) => Screen::Complete("Spotify installed"),
                        _ => Screen::Installed { login_screen: task.is_some(), cursor: 0 },
                    };
                    return state.home.report_update(finished);
                }
                installer::Event::Finished(false, true) => {
                    state.home.update_screen = Some(Screen::Failed("Update canceled."));
                }
                installer::Event::Finished(false, false) => {
                    return state.home.report_update(Screen::Failed("Update failed. See state/update.log."));
                }
            }
            state.home.changed();
        })
        .is_err()
    {
        state.home.report_update(Screen::Failed("Could not start the updater."));
        return;
    }
    installer::run(state.home.root.clone(), revision, component, send);
}

fn buttons(layout: Layout, dialog: &Screen) -> Vec<(Rect, &'static str)> {
    let center = DESIGN_WIDTH / 2.0;
    let offset = match dialog {
        Screen::Available { review, .. } => review.half_height() - 80.,
        _ => 52.,
    };
    let y = layout.height / 2.0 + layout.y(offset);
    let w = 252.;
    let h = layout.y(80.);
    if matches!(dialog, Screen::Running { .. }) {
        return Vec::new();
    }
    if let Screen::Options { items, .. } = dialog {
        return items.iter().map(|item| item.details().1).chain(["Done"])
            .enumerate().map(|(i, name)| {
                (Rect(center - 410., layout.height / 2. + layout.y(-112. + 104. * i as f64), 820., h), name)
            }).collect();
    }
    let actions = match dialog {
        Screen::Confirm { item: Component::Enable | Component::Restore, .. } => vec!["Cancel", "Switch"],
        Screen::Confirm { .. } => vec!["Cancel", "Install"],
        Screen::Available { .. } => vec!["Cancel", "Update"],
        Screen::Installed { login_screen, .. } => Finish::choices(*login_screen).iter().map(|item| item.label()).collect(),
        Screen::Checking(_) => vec!["Cancel"],
        _ => vec!["OK"],
    };
    let step = w + 24.;
    let left = center - (actions.len() as f64 * step - 24.) / 2.;
    actions.into_iter().enumerate().map(|(i, name)| (Rect(left + step * i as f64, y, w, h), name)).collect()
}

pub(super) fn progress_bar(layout: Layout) -> Rect {
    let width = 860.;
    Rect((DESIGN_WIDTH - width) / 2., layout.height / 2. + layout.y(78.) - 2., width, 4.)
}

pub(super) fn paint_progress_sheen(
    cr: &Context,
    Rect(x, y, width, height): Rect,
    phase: f64,
) -> Result<(), cairo::Error> {
    let half_width = (width * 0.25).clamp(12., 116.);
    let center = x - half_width + phase * (width + 2. * half_width);
    let sheen = LinearGradient::new(center - half_width, y, center + half_width, y);
    sheen.add_color_stop_rgba(0., 1., 1., 1., 0.);
    sheen.add_color_stop_rgba(0.33, 1., 1., 1., 0.18);
    sheen.add_color_stop_rgba(0.56, 1., 1., 1., 1.);
    sheen.add_color_stop_rgba(1., 1., 1., 1., 0.);
    rounded(cr, x, y, width, height, height / 2.);
    cr.set_source(sheen)?;
    cr.fill()
}

impl Home {
    pub(super) fn update_screen_visible(&self) -> bool {
        self.page == Page::Settings && self.overlay == Overlay::None && self.update_screen.is_some()
    }

    pub(super) fn update_sheen_progress(&self) -> Option<u8> {
        if self.reduced_motion || !self.update_screen_visible() {
            return None;
        }
        match self.update_screen.as_ref()? {
            Screen::Running { progress, password: None, .. } if *progress > 0 => Some(*progress),
            _ => None,
        }
    }

    pub(super) fn press_update_password(&mut self, sym: Keysym, controller: bool) -> Option<HomeAction> {
        if !self.update_screen_visible() {
            return None;
        }
        let Some(Screen::Running {
            password: Some(password),
            ..
        }) = &mut self.update_screen
        else {
            return None;
        };
        let action = password.keyboard.press(
            sym,
            controller,
            Layout {
                height: self.view_height,
            },
        );
        self.password_action(action);
        Some(HomeAction::None)
    }

    fn password_action(&mut self, action: password::Action) {
        if let Some(Screen::Running { password, .. }) = &mut self.update_screen {
            match action {
                password::Action::Cancel | password::Action::Unlock => {
                    if let Some(prompt) = password.take() {
                        prompt.finish(matches!(action, password::Action::Cancel));
                    }
                }
                password::Action::Typed => self.cue(Cue::Typing),
                password::Action::Deleted => self.cue(Cue::Backspace),
                password::Action::Edit => {}
                password::Action::Ignore => return,
            }
            self.changed();
        }
    }

    fn turn_changelog(&mut self, forward: bool) {
        if let Some(Screen::Available { review, install }) = &mut self.update_screen {
            review.scroll = 0.;
            if review.turn(forward) {
                *install = false;
                self.changed();
            }
        }
    }

    pub(crate) fn scroll_changelog(&mut self, steps: f64) -> bool {
        if !self.update_screen_visible() {
            return false;
        }
        let Some(Screen::Available { review, .. }) = &mut self.update_screen else {
            return false;
        };
        if steps.signum() != review.scroll.signum() {
            review.scroll = 0.;
        }
        review.scroll += steps;
        if review.scroll.abs() >= 1. {
            self.turn_changelog(steps > 0.);
        }
        true
    }

    pub(super) fn press_update(&mut self, sym: Keysym) -> HomeAction {
        if let Some(action) = self.press_update_password(sym, false) {
            return action;
        }
        if matches!(self.update_screen, Some(Screen::Running { .. })) {
            return HomeAction::None;
        }
        if let Some(Screen::Options { cursor, items, .. }) = &mut self.update_screen {
            match sym {
                Keysym::Up => *cursor = cursor.saturating_sub(1),
                Keysym::Down => *cursor = (*cursor + 1).min(items.len()),
                Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                    let index = *cursor;
                    return self.choose_component(index);
                }
                Keysym::Escape => return self.dismiss_update(0),
                _ => return HomeAction::None,
            }
            self.changed();
            return HomeAction::None;
        }
        match sym {
            Keysym::Escape => self.dismiss_update(0),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                self.dismiss_update(self.update_screen.as_ref().map_or(0, Screen::selection))
            }
            Keysym::Up | Keysym::Down | Keysym::Page_Up | Keysym::Page_Down => {
                self.turn_changelog(matches!(sym, Keysym::Down | Keysym::Page_Down));
                HomeAction::None
            }
            Keysym::Left | Keysym::Right => {
                match &mut self.update_screen {
                    Some(Screen::Confirm { install, .. } | Screen::Available { install, .. }) => {
                        *install = sym == Keysym::Right;
                    }
                    Some(Screen::Installed { cursor, login_screen }) => {
                        let last = Finish::choices(*login_screen).len() - 1;
                        *cursor = if sym == Keysym::Left { cursor.saturating_sub(1) } else { (*cursor + 1).min(last) };
                    }
                    _ => return HomeAction::None,
                }
                self.changed();
                HomeAction::None
            }
            _ => HomeAction::None,
        }
    }

    pub(super) fn click_update(&mut self, x: f64, y: f64) -> HomeAction {
        let layout = Layout {
            height: self.view_height,
        };
        let (x, y) = (x * DESIGN_WIDTH, y * layout.height);
        if let Some(Screen::Running {
            password: Some(password),
            ..
        }) = &mut self.update_screen
        {
            let action = password.keyboard.click(layout, x, y);
            self.password_action(action);
            return HomeAction::None;
        }
        let Some(dialog) = &self.update_screen else {
            return HomeAction::None;
        };
        if let Screen::Available { review, .. } = dialog {
            for (index, (rect, enabled)) in review.arrows(layout).into_iter().enumerate() {
                if enabled && rect.contains(x, y) {
                    self.turn_changelog(index == 1);
                    return HomeAction::None;
                }
            }
        }
        let selected = buttons(layout, dialog)
            .iter()
            .position(|(rect, _)| rect.contains(x, y));
        match selected {
            Some(index) if matches!(dialog, Screen::Options { .. }) => self.choose_component(index),
            Some(index) => self.dismiss_update(index),
            None => HomeAction::None,
        }
    }

    fn choose_component(&mut self, index: usize) -> HomeAction {
        let Some(Screen::Options { items, .. }) = &self.update_screen else { return HomeAction::None };
        let Some(&item) = items.get(index) else { return self.dismiss_update(0) };
        self.report_update(Screen::Confirm { item, install: false });
        HomeAction::None
    }

    fn dismiss_update(&mut self, choice: usize) -> HomeAction {
        let dialog = self.update_screen.take();
        if matches!(dialog, Some(Screen::Available { .. } | Screen::Confirm { .. } | Screen::Installed { .. })) {
            self.cue(if choice != 0 { Cue::Yes } else { Cue::No });
        }
        self.changed();
        match dialog.filter(|_| choice != 0) {
            Some(Screen::Confirm { item, .. }) => {
                self.update_screen = Some(Screen::Running { component: Some(item), progress: 0, password: None });
                HomeAction::InstallComponent(item.details().0)
            }
            Some(Screen::Available { review, .. }) => {
                self.update_screen = Some(Screen::Running {
                    component: None,
                    progress: 0,
                    password: None,
                });
                HomeAction::InstallUpdate(review.revision)
            }
            Some(Screen::Installed { login_screen, .. }) => {
                Finish::choices(login_screen).get(choice).copied().unwrap_or(Finish::Later).action()
            }
            _ => HomeAction::None,
        }
    }

    pub(super) fn paint_update_screen(&self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let Some(dialog) = &self.update_screen else {
            return Ok(());
        };
        let center = DESIGN_WIDTH / 2.;
        let mid = layout.height / 2.;
        let (title, subtitle) = match dialog {
            Screen::Options { online, .. } => (
                if *online { "Your system is up to date" } else { "Could not check for updates" },
                Some("Optional components"),
            ),
            Screen::Confirm { item, .. } => (item.details().1, Some(item.details().2)),
            Screen::Complete(message) => (*message, None),
            Screen::Running { component: Some(item), .. } => (item.details().1, Some("Applying changes…")),
            Screen::Checking(_) => ("Checking for updates…", None),
            Screen::Current => ("Your system is up to date", None),
            Screen::Available { .. } => ("What’s new in LarpStation", None),
            Screen::Running { progress, .. } => {
                let status = match progress {
                    0..=21 => "Checking the installed branch",
                    22..=41 => "Downloading the update",
                    42..=64 => "Installing dependencies",
                    65..=89 => "Building LarpStation",
                    _ => "Finishing installation",
                };
                ("Updating", Some(status))
            }
            Screen::Installed { login_screen: true, .. } => ("Login screen changed", Some("Restart to use the new login screen.")),
            Screen::Installed { .. } => ("Update installed", Some("Log out or restart to use the new version.")),
            Screen::Failed(message) => (*message, None),
        };
        if let Screen::Running {
            password: Some(password),
            ..
        } = dialog
        {
            return password.keyboard.paint(cr, layout, None);
        }
        let heading_y = match dialog {
            Screen::Options { .. } => mid - layout.y(220.),
            Screen::Available { review, .. } => {
                review.paint(cr, layout)?;
                mid - layout.y(review.half_height() - 92.)
            }
            _ => mid,
        };
        let scale = (layout.height / 1620.).min(1.);
        label(
            cr,
            title,
            (center, heading_y - layout.y(46.)),
            48. * scale,
            600,
            (1., 1., 1.),
            Align::Center,
        );
        if let Some(subtitle) = subtitle {
            label(
                cr,
                subtitle,
                (center, heading_y + layout.y(13.)),
                34. * scale,
                400,
                (0.81, 0.84, 0.9),
                Align::Center,
            );
        }
        if let Screen::Running { progress, .. } = dialog {
            let Rect(x, y, width, height) = progress_bar(layout);
            rounded(cr, x, y, width, height, height / 2.);
            cr.set_source_rgba(1., 1., 1., 0.21);
            cr.fill()?;
            if *progress > 0 {
                let filled = width * f64::from(*progress) / 100.;
                rounded(cr, x, y, filled, height, height / 2.);
                let alpha = if self.reduced_motion { 1. } else { 0.76 };
                cr.set_source_rgba(1., 1., 1., alpha);
                cr.fill()?;
            }
            label(
                cr,
                &format!("{progress}%"),
                (x + width, y + height + 36.),
                29.,
                500,
                (0.94, 0.95, 0.98),
                Align::Right,
            );
        }
        let selection = dialog.selection();
        for (index, (Rect(x, y, w, h), caption)) in buttons(layout, dialog).into_iter().enumerate() {
            rounded(cr, x, y, w, h, h / 2.);
            let (fill, ink) = if index == selection {
                super::focus_sheen::mark(cr, Rect(x, y, w, h), h / 2.);
                ((0.94, 0.95, 0.98), (0.1, 0.12, 0.17))
            } else {
                ((0.21, 0.23, 0.29), (1., 1., 1.))
            };
            cr.set_source_rgb(fill.0, fill.1, fill.2);
            cr.fill()?;
            label(
                cr,
                caption,
                (x + w / 2., y + h / 2. + 12. * scale),
                34. * scale,
                600,
                ink,
                Align::Center,
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_review() -> Review {
        let data = serde_json::json!({
            "revision": "55afb3e12ecc7a2de4481868aa4bf3d752d4d7af", "branch": "beta", "truncated": false,
            "changes": ["Allow amplified output up to GNOME’s 153% limit across Sound and volume keys",
                        "Add the controller-first LarpStation AppImage installer for Linux",
                        "Offer Larp-In, Steam and Spotify through Updates and preserve the system login screen",
                        "Enlarge recent Switcher artwork and harden installation and native startup across Linux configurations",
                        "Bundle the Bibata cursor and offer missing Steam, Spotify and LarpStation greeter components"]
        });
        Review::parse(&serde_json::to_vec(&data).unwrap()).unwrap()
    }

    #[test]
    fn changelog_pages_keep_update_opt_in_and_reject_invalid_responses() {
        for data in [
            serde_json::json!({"revision": "z".repeat(40), "branch": "beta", "truncated": false, "changes": ["New"]}),
            serde_json::json!({"revision": "a".repeat(40), "branch": "beta", "truncated": false, "changes": []}),
        ] {
            assert!(Review::parse(&serde_json::to_vec(&data).unwrap()).is_none());
        }
        let mut home = Home::new();
        home.page = Page::Settings;
        let layout = Layout { height: home.view_height };
        let review = test_review();
        let Rect(x, y, w, h) = review.arrows(layout)[1].0;
        home.update_screen = Some(Screen::Available { review, install: true });
        home.click_update((x + w / 2.) / DESIGN_WIDTH, (y + h / 2.) / layout.height);
        assert_eq!(home.update_screen.as_ref().unwrap().selection(), 0);
        home.press_update(Keysym::Right);
        home.press_update(Keysym::Down); // No wrap past the last page.
        assert_eq!(home.update_screen.as_ref().unwrap().selection(), 1);
        home.press_update(Keysym::Up);
        assert_eq!(home.update_screen.as_ref().unwrap().selection(), 0);
        home.press_update(Keysym::Right);
        assert!(home.scroll_changelog(0.5));
        assert_eq!(home.update_screen.as_ref().unwrap().selection(), 1);
        assert!(home.scroll_changelog(0.5));
        assert!(matches!(home.press_update(Keysym::Return), HomeAction::None));
    }

    #[test]
    fn finishing_an_update_offers_later_logout_and_restart() {
        let mut home = Home::new();
        home.page = Page::Settings;
        let installed = || Screen::Installed { login_screen: false, cursor: 0 };
        let layout = Layout { height: home.view_height };
        let row = buttons(layout, &installed());
        assert_eq!(row.iter().map(|b| b.1).collect::<Vec<_>>(), ["Later", "Log Out", "Restart"]);
        home.update_screen = Some(installed());
        assert!(matches!(home.press_update(Keysym::Return), HomeAction::None));
        assert!(home.update_screen.is_none());
        home.update_screen = Some(installed());
        home.press_update(Keysym::Right);
        assert!(matches!(home.press_update(Keysym::Escape), HomeAction::None));
        home.update_screen = Some(installed());
        home.press_update(Keysym::Right);
        assert!(matches!(home.press_update(Keysym::Return), HomeAction::Quit));
        home.update_screen = Some(installed());
        let Rect(x, y, w, h) = row[1].0;
        assert!(matches!(home.click_update((x + w / 2.) / DESIGN_WIDTH, (y + h / 2.) / layout.height), HomeAction::Quit));
        for login_screen in [false, true] {
            home.update_screen = Some(Screen::Installed { login_screen, cursor: 0 });
            home.press_update(Keysym::Right);
            if !login_screen { home.press_update(Keysym::Right); }
            assert!(matches!(home.press_update(Keysym::Return), HomeAction::Command { program, arguments, .. }
                if program == "systemctl" && arguments == ["reboot"]));
        }
    }

    #[test]
    fn render_update_screens() {
        let mut home = Home::new();
        for (name, screen) in [
            ("review", Screen::Available { review: test_review(), install: false }),
            ("complete", Screen::Installed { login_screen: false, cursor: 1 }),
        ] {
            home.update_screen = Some(screen);
            for height in [360, 720, 800] {
                let scale = 1280. / DESIGN_WIDTH;
                let layout = Layout { height: f64::from(height) / scale };
                let image = cairo::ImageSurface::create(cairo::Format::ARgb32, 1280, height).unwrap();
                let cr = Context::new(&image).unwrap();
                cr.scale(scale, scale);
                let bounds = home.update_screen.as_ref().unwrap().content_half_height();
                let Rect(x, y, w, h) = buttons(layout, home.update_screen.as_ref().unwrap())[0].0;
                assert!(x > DESIGN_WIDTH / 2. - 720. && x + w < DESIGN_WIDTH / 2. + 720.);
                assert!(y + h <= layout.height / 2. + layout.y(bounds) + 1.);
                home.paint_warm_gradient(&cr, layout).unwrap();
                home.paint_update_screen(&cr, layout).unwrap();
                if let Ok(dir) = std::env::var("LARP_TEST_PREVIEWS") {
                    image.write_to_png(&mut std::fs::File::create(format!("{dir}/{name}-{height}.png")).unwrap()).unwrap();
                }
            }
        }
    }

    #[test]
    fn optional_installs_are_individual_and_require_confirmation() {
        let mut home = Home::new();
        home.page = Page::Settings;
        home.update_screen = Some(Screen::optional("steam\n", true));
        let rows = buttons(Layout { height: 1800. }, home.update_screen.as_ref().unwrap());
        assert_eq!(rows.iter().map(|row| row.1).collect::<Vec<_>>(),
                   ["Install Larp-In", "Install Spotify", "Done"]);
        home.press_update(Keysym::Down);
        home.press_update(Keysym::Return);
        assert!(matches!(home.press_update(Keysym::Return), HomeAction::None));
        home.update_screen = Some(Screen::optional("steam\n", true));
        home.press_update(Keysym::Down);
        home.press_update(Keysym::Return);
        home.press_update(Keysym::Right);
        assert!(matches!(home.press_update(Keysym::Return), HomeAction::InstallComponent("spotify")));
        for (state, expected) in [("", "larp-in"), ("larp-in", "enable"), ("larp-in\nselected", "restore")] {
            home.update_screen = Some(Screen::optional(state, false));
            home.press_update(Keysym::Return);
            home.press_update(Keysym::Right);
            assert!(matches!(home.press_update(Keysym::Return), HomeAction::InstallComponent(id) if id == expected));
        }
    }

    #[test]
    fn progress_is_a_thin_white_line_over_a_transparent_screen() {
        let mut home = Home::new();
        home.update_screen = Some(Screen::Running { component: None, progress: 65, password: None });
        home.reduced_motion = true;
        let mut image = cairo::ImageSurface::create(cairo::Format::ARgb32, 2880, 1800).unwrap();
        let layout = Layout { height: 1800. };
        {
            let cr = Context::new(&image).unwrap();
            home.paint_update_screen(&cr, layout).unwrap();
        }
        let stride = image.stride() as usize;
        let data = image.data().unwrap();
        let pixel = |x: usize, y: usize| {
            let start = y * stride + x * 4;
            u32::from_ne_bytes(data[start..start + 4].try_into().unwrap())
        };
        assert_eq!(pixel(900, 820), 0);
        assert_eq!(pixel(1200, 978), 0xffff_ffff);
        assert_eq!(pixel(1200, 974), 0);
        assert!((1..255).contains(&(pixel(1700, 978) >> 24)));
        assert!((985..1018).any(|y| (1780..1870).any(|x| pixel(x, y) != 0)));
    }

    #[test]
    fn sheen_sweeps_right_and_stays_inside_the_filled_bar() {
        let render = |phase| {
            let mut image = cairo::ImageSurface::create(cairo::Format::ARgb32, 220, 16).unwrap();
            {
                let cr = Context::new(&image).unwrap();
                paint_progress_sheen(&cr, Rect(20., 6., 160., 4.), phase).unwrap();
            }
            let stride = image.stride() as usize;
            let data = image.data().unwrap();
            let alpha = |x: usize, y: usize| {
                let start = y * stride + x * 4;
                (u32::from_ne_bytes(data[start..start + 4].try_into().unwrap()) >> 24) as u8
            };
            [alpha(44, 7), alpha(164, 7), alpha(182, 7), alpha(44, 5)]
        };

        let early = render(0.25);
        let late = render(0.75);
        assert!(early[0] > 200 && early[1] == 0);
        assert!(late[1] > 200 && late[0] == 0);
        assert_eq!(&early[2..], &[0, 0]);
        assert_eq!(&late[2..], &[0, 0]);
    }

    #[test]
    fn update_prompt_checks_and_requires_explicit_confirmation() {
        let mut home = Home::new();
        home.category = 1;
        home.setting = 4;
        assert!(matches!(home.activate_setting(1), HomeAction::CheckUpdates));
        assert!(matches!(home.update_screen, Some(Screen::Checking(_))));
        assert!(matches!(home.press_update(Keysym::Escape), HomeAction::None));
        assert!(home.update_screen.is_none());

        let available = || Screen::Available {
            review: test_review(),
            install: false,
        };
        home.update_screen = Some(available());
        assert!(matches!(home.press_update(Keysym::Return), HomeAction::None));
        assert!(home.update_screen.is_none());

        home.update_screen = Some(available());
        assert!(matches!(home.press_update(Keysym::Right), HomeAction::None));
        let HomeAction::InstallUpdate(revision) = home.press_update(Keysym::Return) else {
            panic!("confirming Update should launch the installer");
        };
        assert_eq!(revision, test_review().revision);

        home.update_screen = Some(Screen::Current);
        assert!(matches!(home.press_update(Keysym::Return), HomeAction::None));
        assert!(home.update_screen.is_none());
    }
}
