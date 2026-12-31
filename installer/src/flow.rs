use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
};

pub const APPS: [&str; 3] = ["Steam", "Spotify", "Red"];
pub const IDS: [&str; 3] = ["steam", "spotify", "red"];
pub const AVATARS: [&str; 3] = ["Aurora", "Solar", "Lunar"];

#[derive(Default, Debug)]
pub struct System {
    pub system: String,
    pub space: String,
    pub existing: bool,
    pub beta: bool,
    pub beta_only: bool,
    pub accounts: bool,
    pub older: bool,
    pub profile: bool,
    pub login: bool,
    pub apps: [bool; 3],
}

impl System {
    fn from_scan(scan: &str) -> Self {
        let get = |key: &str| {
            scan.lines()
                .find_map(|s| s.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
                .unwrap_or("")
        };
        Self {
            system: get("system").into(),
            space: get("space").into(),
            existing: !get("existing").is_empty(),
            beta: get("beta") == "yes",
            beta_only: get("beta_only") == "yes",
            accounts: get("accounts") == "yes",
            older: get("older") == "yes",
            profile: get("profile") == "yes",
            login: get("login") == "yes",
            apps: IDS.map(|id| get(id) == "yes"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Welcome,
    Channel,
    Profile,
    Login,
    App(usize),
    Review,
    Working,
    Sign(usize),
    Finish,
    Failed,
}
use Page::*;

pub enum Msg {
    Scan(Result<String, String>),
    Line(String),
    Finished(bool),
    Opened(bool),
}

fn engine(action: &str) -> Command {
    let mut c = Command::new("python3");
    c.args(["-I", "-u", "engine.py", action])
        .stdin(Stdio::null());
    c
}

pub struct Flow {
    pub page: Page,
    pub cursor: usize,
    pub history: Vec<Page>,
    pub ready: bool,
    pub preview: bool,
    pub machine: System,
    pub beta: bool,
    pub avatar: Option<usize>,
    pub login: bool,
    pub apps: [bool; 3],
    pub progress: f32,
    pub stage: String,
    pub opened: bool,
    pub opening: bool,
    pub error: String,
    pub log: VecDeque<String>,
    pub scroll: usize,
    pub details: bool,
    pub receiver: Receiver<Msg>,
    send: SyncSender<Msg>,
}

impl Flow {
    pub fn new(preview: bool) -> Self {
        let (send, receiver) = mpsc::sync_channel(512);
        let mut f = Self {
            page: Welcome,
            cursor: 0,
            history: vec![],
            ready: false,
            preview,
            machine: System::default(),
            beta: true,
            avatar: None,
            login: false,
            apps: [false; 3],
            progress: 0.,
            stage: String::new(),
            opened: false,
            opening: false,
            error: String::new(),
            log: VecDeque::new(),
            scroll: 0,
            details: false,
            receiver,
            send,
        };
        f.line("LarpStation Setup    /    x86_64".into());
        f.scan();
        f
    }
    pub fn line(&mut self, text: String) {
        for row in text.split('\r') {
            let row: String = row.chars().filter(|c| !c.is_control()).take(4096).collect();
            let mut chars = row.chars().peekable();
            while chars.peek().is_some() {
                self.log.push_back(chars.by_ref().take(118).collect());
                if self.scroll > 0 {
                    self.scroll += 1;
                }
                if self.log.len() > 1500 {
                    self.log.pop_front();
                }
            }
        }
    }
    fn scan(&mut self) {
        self.ready = false;
        self.line("Checking your system and installed applications…".into());
        let tx = self.send.clone();
        let preview = self.preview;
        thread::spawn(move || {
            let out = engine("scan")
                .output()
                .map_err(|e| format!("Python 3 is required. {e}"))
                .and_then(|out| {
                    if out.status.success() {
                        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
                    } else {
                        Err(String::from_utf8_lossy(&out.stderr).into_owned())
                    }
                })
                .map(|s| {
                    if preview {
                        s.lines()
                            .filter(|l| l.starts_with("system=") || l.starts_with("space="))
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        s
                    }
                });
            let _ = tx.send(Msg::Scan(out));
        });
    }
    pub fn pages(&self) -> Vec<Page> {
        let mut pages = vec![Channel, Profile];
        if self.beta && !self.machine.login {
            pages.push(Login)
        }
        pages.extend((0..3).map(App));
        pages.push(Review);
        pages
    }
    pub fn choices(&self) -> Vec<&'static str> {
        match self.page {
            Welcome => vec![if self.ready {
                "Get started"
            } else {
                "Checking system…"
            }],
            Channel if self.machine.existing => vec!["Keep my installation"],
            Channel if self.machine.beta_only => vec!["Beta"],
            Channel => vec!["Beta", "Main"],
            Profile if self.machine.profile && self.machine.accounts => {
                vec!["Keep my profile", "Add a Linux user…"]
            }
            Profile if self.machine.profile => vec!["Keep my profile"],
            Profile => {
                let mut items = vec!["Use Linux profile", "Aurora", "Solar", "Lunar"];
                if self.machine.accounts {
                    items.push("Add a Linux user…");
                }
                items
            }
            Login => vec!["Add Larp-In", "Skip"],
            App(i) if self.machine.apps[i] => vec!["Offer sign-in", "Skip"],
            App(i) => vec![
                ["Install Steam", "Install Spotify", "Install Red"][i],
                "Skip",
            ],
            Review => vec![
                if self.preview {
                    "Preview installation"
                } else if self.machine.existing {
                    "Apply choices"
                } else {
                    "Install LarpStation"
                },
                "Change choices",
            ],
            Sign(_) if self.opened => vec!["Continue", "Open again"],
            Sign(i) => vec![["Open Steam", "Open Spotify", "Open Red"][i], "Skip"],
            Working => vec!["View installation log"],
            Failed => vec!["Review setup", "View installation log", "Close"],
            Finish => vec!["Finish", "View installation log"],
        }
    }
    pub fn select(&mut self, page: Page) {
        self.page = page;
        self.opened = false;
        self.error.clear();
        self.cursor = match page {
            Channel if !self.machine.existing => usize::from(!self.beta),
            Profile if !self.machine.profile => self.avatar.map_or(0, |n| n + 1),
            App(i) => usize::from(!self.apps[i]),
            Login => usize::from(!self.login),
            _ => 0,
        };
    }
    pub fn back(&mut self) {
        if self.details {
            self.details = false;
            return;
        }
        if self.opening {
            return;
        }
        match self.page {
            Welcome | Working | Finish => {}
            Sign(i) => self.next_sign(i + 1),
            Failed => self.restart(),
            _ => {
                if let Some(p) = self.history.pop() {
                    self.select(p)
                }
            }
        }
    }
    fn restart(&mut self) {
        self.history.clear();
        self.select(Welcome);
        self.scan();
    }
    fn next_sign(&mut self, start: usize) {
        self.select((start..3).find(|i| self.apps[*i]).map_or(Finish, Sign))
    }
    pub fn toggle_log(&mut self) {
        self.details = !self.details;
        self.scroll = 0;
    }
    pub fn choose(&mut self) -> bool {
        if self.details {
            self.toggle_log();
            return false;
        }
        if self.opening || !self.ready {
            return false;
        }
        let pick = self.cursor;
        match self.page {
            Welcome => {}
            Channel if !self.machine.existing => {
                self.beta = pick == 0;
                if !self.beta {
                    self.login = false;
                }
            }
            Channel => {}
            Profile if self.choices()[pick] == "Add a Linux user…" => {
                self.opening = true;
                let tx = self.send.clone();
                thread::spawn(move || {
                    let ok = engine("accounts").status().is_ok_and(|s| s.success());
                    let _ = tx.send(Msg::Opened(ok));
                });
                return false;
            }
            Profile => self.avatar = pick.checked_sub(1),
            Login => self.login = pick == 0,
            App(i) => self.apps[i] = pick == 0,
            Review => {
                if pick == 1 {
                    self.history = vec![Welcome];
                    self.select(Channel);
                } else {
                    self.select(Working);
                    self.start();
                }
                return false;
            }
            Working => {
                self.toggle_log();
                return false;
            }
            Sign(i) => {
                if (pick == 0) == self.opened {
                    self.next_sign(i + 1);
                } else if self.preview {
                    self.opened = true;
                    self.cursor = 0;
                } else {
                    self.opening = true;
                    let tx = self.send.clone();
                    thread::spawn(move || {
                        let ok = engine("open")
                            .args(["--app", IDS[i]])
                            .status()
                            .is_ok_and(|s| s.success());
                        let _ = tx.send(Msg::Opened(ok));
                    });
                }
                return false;
            }
            Finish | Failed => {
                if pick == 1 {
                    self.toggle_log();
                } else if self.page == Failed && pick == 0 {
                    self.restart();
                } else {
                    return true;
                }
                return false;
            }
        }
        let pages = self.pages();
        let idx = pages
            .iter()
            .position(|p| *p == self.page)
            .map_or(0, |i| i + 1);
        self.history.push(self.page);
        self.select(pages[idx]);
        false
    }
    pub fn args(&self) -> Vec<String> {
        let mut args = vec![
            "--channel".into(),
            if self.beta {
                "beta".into()
            } else {
                "main".into()
            },
        ];
        if self.machine.existing {
            args.push("--existing".into());
        }
        if self.login {
            args.push("--login".into());
        }
        if let Some(n) = self.avatar {
            args.extend(["--avatar".into(), format!("ui/badge{n}.png")]);
        }
        for (i, id) in IDS.iter().enumerate() {
            if self.apps[i] && !self.machine.apps[i] {
                args.extend(["--app".into(), id.to_string()]);
            }
        }
        args
    }
    fn start(&mut self) {
        let tx = self.send.clone();
        let args = self.args();
        let preview = self.preview;
        self.progress = 0.;
        self.stage = "Preparing setup".into();
        self.line(format!(
            "> {}  {}",
            if preview { "Preview" } else { "Install" },
            args.join(" ")
        ));
        thread::spawn(move || {
            let run = || -> std::io::Result<bool> {
                let mut command = engine(if preview { "plan" } else { "install" });
                let (read, write) = std::io::pipe()?;
                let mut child = command
                    .args(args)
                    .stdout(write.try_clone()?)
                    .stderr(write)
                    .spawn()?;
                drop(command);
                for line in BufReader::new(read).split(b'\n') {
                    let Ok(bytes) = line else { break };
                    let _ = tx.send(Msg::Line(String::from_utf8_lossy(&bytes).into_owned()));
                }
                Ok(child.wait()?.success())
            };
            let success = run().unwrap_or_else(|e| {
                let _ = tx.send(Msg::Line(e.to_string()));
                false
            });
            let _ = tx.send(Msg::Finished(success));
        });
    }
    pub fn receive(&mut self, msg: Msg) {
        match msg {
            Msg::Scan(Ok(info)) => {
                for line in info.lines() {
                    self.line(line.into());
                }
                self.machine = System::from_scan(&info);
                if self.machine.existing {
                    self.beta = self.machine.beta;
                } else if self.machine.beta_only {
                    self.beta = true;
                }
                if self.machine.login || !self.beta {
                    self.login = false;
                }
                if self.machine.profile {
                    self.avatar = None;
                }
                self.ready = true;
            }
            Msg::Scan(Err(e)) => {
                self.ready = true;
                self.line(e);
                self.select(Failed);
            }
            Msg::Line(line) => {
                if let Some((p, t)) = line.strip_prefix("@step|").and_then(|s| s.split_once('|')) {
                    if let Ok(value) = p.parse::<f32>() {
                        self.progress = value.clamp(0., 100.);
                    }
                    self.stage = t.into();
                    self.line(format!("▶  {t}"));
                } else if let Some(p) = line.strip_prefix("PS5WC_PROGRESS ") {
                    let count = usize::from(self.login)
                        + usize::from(self.avatar.is_some())
                        + (0..3)
                            .filter(|i| self.apps[*i] && !self.machine.apps[*i])
                            .count()
                        + if self.machine.existing { 0 } else { 2 };
                    let step = if self.stage.contains("Larp-In") {
                        count.saturating_sub(
                            (0..3)
                                .filter(|i| self.apps[*i] && !self.machine.apps[*i])
                                .count()
                                + 1,
                        )
                    } else {
                        1
                    };
                    let fraction = p.parse::<f32>().unwrap_or(0.) / 100.;
                    self.progress = self
                        .progress
                        .max((4. + 94. * (step as f32 + fraction) / count.max(1) as f32).min(99.));
                } else {
                    self.line(line);
                }
            }
            Msg::Finished(ok) => {
                if ok {
                    self.progress = 100.;
                    self.line(
                        if self.preview {
                            "Plan complete. No changes made."
                        } else {
                            "Setup complete."
                        }
                        .into(),
                    );
                    self.next_sign(0);
                } else {
                    self.select(Failed);
                }
            }
            Msg::Opened(ok) => {
                self.opening = false;
                self.opened = ok;
                self.cursor = 0;
                if ok {
                    self.error.clear();
                } else {
                    self.error = "Couldn’t open the app. Try again or skip.".into();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn demo() -> Flow {
        let mut f = Flow::new(true);
        f.ready = true;
        f
    }

    #[test]
    fn skip_all_never_installs_apps_or_login() {
        let mut f = demo();
        while f.page != Review {
            assert!(!f.choose());
        }
        assert_eq!(f.args(), ["--channel", "beta"]);
        f.receive(Msg::Finished(true));
        assert_eq!(f.page, Finish);
    }

    #[test]
    fn existing_apps_offer_sign_in_without_installing_again() {
        let mut f = demo();
        f.receive(Msg::Scan(Ok(
            "existing=/home/test/desktop\nbeta=yes\nsteam=yes\nprofile=yes".into(),
        )));
        f.select(App(0));
        f.cursor = 0;
        f.choose();
        f.cursor = 1;
        f.choose();
        f.cursor = 0;
        f.choose();
        assert_eq!(
            f.args(),
            ["--channel", "beta", "--existing", "--app", "red"]
        );
        f.receive(Msg::Finished(true));
        assert_eq!(f.page, Sign(0));
        f.back();
        assert_eq!(f.page, Sign(2));
        f.back();
        assert_eq!(f.page, Finish);
    }

    #[test]
    fn changing_channel_removes_beta_only_choices() {
        let mut f = demo();
        f.select(Channel);
        f.choose();
        f.choose();
        assert_eq!(f.page, Login);
        f.cursor = 0;
        f.choose();
        assert!(f.login);
        f.back();
        f.back();
        f.back();
        f.cursor = 1;
        f.choose();
        f.choose();
        assert_eq!(f.page, App(0));
        assert_eq!(f.args(), ["--channel", "main"]);
    }

    #[test]
    fn log_is_bounded_and_work_continues_while_open() {
        let mut f = demo();
        f.select(Working);
        f.toggle_log();
        for i in 0..2300 {
            f.receive(Msg::Line(format!("line {i}")));
        }
        assert_eq!(f.log.len(), 1500);
        f.receive(Msg::Line("@step|68|Installing Steam".into()));
        assert_eq!(f.progress, 68.);
        f.back();
        assert!(!f.details);
        f.back();
        assert_eq!(f.page, Working);
    }
}
