use crate::draw::*;
use crate::flow::{Flow, Page::*, APPS, AVATARS, IDS};

pub fn button_pos(f: &Flow, i: usize) -> (i32, i32) {
    match f.page {
        Welcome => (960, 835),
        Working => (960, 756),
        Profile if !f.machine.profile => (520, 429 + 114 * i as i32),
        _ => (520, 615 + 114 * i as i32),
    }
}

fn controller(a: &mut Art, x: i32, y: i32, width: u32, highlight_home: bool) {
    // Keep the emblem and light registered to the Home button at (798, 552)
    // in the 1596 × 986 artwork, including while the controller floats.
    let scaled = |n: u32| (n * width + 798) / 1596;
    let height = scaled(986);
    let home_y = y - (height / 2) as i32 + scaled(552) as i32;
    a.at("pad", x, y, width, height, 0xffffff, 255);
    if highlight_home {
        let pulse = (a.time * 2.5).cos() * 0.5 + 0.5;
        let halo = scaled(192);
        let rim = scaled(110);
        a.at("glow", x, home_y, halo, halo, 0x348aff, (80. * pulse) as u8);
        a.at(
            "ring",
            x,
            home_y,
            rim,
            rim,
            BLUE,
            (60. + 185. * pulse) as u8,
        );
    }
    a.at("home-mark", x, home_y, scaled(66), scaled(53), WHITE, 255);
}

fn hero(a: &mut Art, f: &Flow) {
    let x = 1390;
    let y = 523;
    let (key, color) = match f.page {
        App(i) | Sign(i) => (IDS[i], [0x178de2, 0x1fd568, 0xff301a][i]),
        Login => ("pad", 0x8c94fd),
        Profile if !f.machine.profile && (1..=3).contains(&f.cursor) => (
            ["badge0", "badge1", "badge2"][f.cursor - 1],
            [0x6674ff, 0xff7253, 0xd2e9ff][f.cursor - 1],
        ),
        Failed => ("mark", 0xe77251),
        _ => ("mark", 0x4388ea),
    };
    a.at("glow", x, y, 1010, 940, color, 70);
    let dy = (a.time * 1.15).sin() * 6.;
    let y = y + dy as i32;
    match key {
        "pad" => controller(a, x, y, 660, false),
        "steam" => {
            a.at("dot", x, y, 344, 344, 0x0b1c3a, 255);
            a.at("steam", x, y, 348, 348, WHITE, 255);
        }
        "red" => a.at(key, x, y, 412, 412, 0xffffff, 255),
        "spotify" => a.at(key, x, y, 390, 390, 0xffffff, 255),
        "mark" => {
            a.at("mark", x, y - 20, 326, 261, WHITE, 255);
            a.center("LarpStation", x, y + 157, 53, LIGHT, WHITE);
        }
        _ => a.at(key, x, y, 342, 342, 0xffffff, 255),
    }
}

fn description(a: &mut Art, title: &str, lines: &[&str]) {
    a.label(title, 232, 315, 69, LIGHT, WHITE, false, 855);
    for (i, line) in lines.iter().enumerate() {
        a.label(
            line,
            235,
            410 + 47 * i as i32,
            32,
            LIGHT,
            0xe0e6f0,
            false,
            825,
        );
    }
}

fn review(a: &mut Art, f: &Flow) {
    let install = if f.preview || f.machine.existing {
        "Review your choices"
    } else {
        "Ready to install?"
    };
    let description = if f.preview {
        vec![
            "Preview mode leaves this computer unchanged.",
            "Sign-in screens are previews too.",
        ]
    } else if f.machine.existing {
        vec![
            "Your existing desktop will stay in place.",
            "Only the additions you chose will be installed.",
        ]
    } else {
        vec![
            "Setup will add LarpStation to the session picker.",
            "System packages may need your password.",
            "Keep this window open during installation.",
        ]
    };
    self::description(a, install, &description);
    let desktop = if f.machine.existing {
        "Keep installed"
    } else if f.beta {
        "Beta"
    } else {
        "Main"
    };
    let mut rows = vec![
        ("LarpStation", desktop),
        ("Profile", f.avatar.map_or("Current user", |i| AVATARS[i])),
    ];
    if f.beta || f.machine.login {
        rows.push((
            "Larp-In",
            if f.login {
                "Install"
            } else if f.machine.login {
                "Installed"
            } else {
                "Skip"
            },
        ));
    }
    for (i, app) in APPS.iter().enumerate() {
        rows.push((
            *app,
            if f.machine.apps[i] && f.apps[i] {
                "Offer sign-in"
            } else if f.machine.apps[i] {
                "Installed"
            } else if f.apps[i] {
                "Install"
            } else {
                "Skip"
            },
        ));
    }
    for (i, (label, value)) in rows.iter().enumerate() {
        let y = 295 + i as i32 * 89;
        a.left(label, 1130, y, 31, NORMAL, WHITE);
        a.label(
            value,
            1494,
            y,
            28,
            LIGHT,
            if *value == "Install" { BLUE } else { DIM },
            false,
            248,
        );
        if i + 1 < rows.len() {
            a.fill(1130, y + 44, 590, 1, WHITE, 60);
        }
    }
}

fn detail(a: &mut Art, f: &Flow) {
    a.fill(0, 0, 1920, 1080, 0x01030b, 158);
    a.img("panel", 140, 119, 1640, 824, 0x090e19, 251);
    a.left("Installation log", 199, 182, 36, NORMAL, WHITE);
    a.left(
        if f.scroll == 0 {
            "Following output"
        } else {
            "Scroll to end to follow"
        },
        1295,
        182,
        23,
        NORMAL,
        BLUE,
    );
    a.center("Close", 1659, 182, 25, MEDIUM, WHITE);
    a.fill(195, 233, 1530, 1, WHITE, 65);
    let end = f.log.len().saturating_sub(f.scroll);
    for (i, line) in f
        .log
        .iter()
        .take(end)
        .skip(end.saturating_sub(23))
        .enumerate()
    {
        let c = if line.starts_with('$') || line.starts_with('>') {
            BLUE
        } else if line.to_lowercase().contains("error") || line.contains("stopped") {
            0xffab9a
        } else if line.starts_with('▶') {
            0xa3edc9
        } else {
            0xc7d4e4
        };
        a.label(line, 201, 270 + i as i32 * 28, 21, MONO, c, false, 1502);
    }
    let length = f.log.len().max(23) as u32;
    let height = (645 * 23 / length).max(15);
    a.fill(1735, 255, 3, 645, WHITE, 30);
    a.fill(
        1735,
        255 + ((645 - height) * end.saturating_sub(23) as u32 / (length - 23).max(1)) as i32,
        3,
        height,
        WHITE,
        182,
    );
    a.center(
        "Up / Down    Scroll                  End    Follow output                  Esc    Close",
        960,
        991,
        24,
        NORMAL,
        DIM,
    );
}

pub fn scene(a: &mut Art, f: &Flow, muted: bool, gamepad: bool) {
    let t = a.time;
    if f.page == Welcome {
        a.at("glow", 960, 501, 1350, 1010, 0x5a8dff, 38);
        a.at("mark", 766, 143, 77, 62, WHITE, 255);
        a.left("LarpStation", 825, 144, 48, NORMAL, WHITE);
        a.center("Welcome", 960, 265, 73, LIGHT, WHITE);
        let dy = (t * 1.25).sin() * 5.;
        controller(a, 960, 492 + dy as i32, 574, true);
        let subtitle = if gamepad {
            "Press the home button on your controller or select Get started."
        } else {
            "Connect a controller, press Enter or select Get started."
        };
        a.center(subtitle, 960, 721, 32, LIGHT, WHITE);
    } else {
        a.img("mark", 97, 67, 64, 52, WHITE, 250);
        a.left("LarpStation", 180, 94, 35, NORMAL, WHITE);
        if let Some(index) = f.pages().iter().position(|page| *page == f.page) {
            let count = f.pages().len();
            for i in 0..count {
                let x = 960 - count as i32 * 36 + i as i32 * 72;
                a.fill(
                    x,
                    93,
                    62,
                    4,
                    if i == index { BLUE } else { WHITE },
                    if i > index { 55 } else { 223 },
                );
            }
        }
        match f.page {
            Channel => {
                hero(a, f);
                let device = format!(
                    "{}    ·    {} GB available",
                    f.machine.system, f.machine.space
                );
                if f.machine.existing {
                    let note = if f.machine.older {
                        "For Larp-In, update Beta in Settings first."
                    } else {
                        "Choose apps and finish setting up your desktop."
                    };
                    description(
                        a,
                        "Welcome back",
                        &["LarpStation is already installed.", note, &device],
                    );
                } else if f.machine.beta_only {
                    description(
                        a,
                        "Your release",
                        &[
                            "Beta supports your display library.",
                            "Main needs an older libdisplay-info version.",
                            &device,
                        ],
                    );
                } else if f.cursor == 0 {
                    description(
                        a,
                        "Choose a release",
                        &[
                            "Beta includes Larp-In and the latest features.",
                            "Updates will follow the beta branch.",
                            &device,
                        ],
                    );
                } else {
                    description(
                        a,
                        "Choose a release",
                        &[
                            "Main includes the core desktop and builds locally.",
                            "Larp-In is available on Beta.",
                            &device,
                        ],
                    );
                }
            }
            Profile => {
                hero(a, f);
                if f.choices()[f.cursor] == "Add a Linux user…" {
                    a.left("Add a Linux user", 232, 204, 64, LIGHT, WHITE);
                    a.left(
                        "Open system settings to create an account.",
                        235,
                        282,
                        29,
                        LIGHT,
                        DIM,
                    );
                    a.left(
                        "Sign in as that user to set up their apps.",
                        235,
                        327,
                        29,
                        LIGHT,
                        DIM,
                    );
                } else if !f.error.is_empty() {
                    a.left(&f.error, 235, 297, 28, NORMAL, WHITE);
                } else if f.machine.profile {
                    description(
                        a,
                        "Your profile",
                        &[
                            "We found your profile picture.",
                            "LarpStation will keep using it.",
                        ],
                    );
                } else {
                    a.left("Choose your avatar", 232, 245, 64, LIGHT, WHITE);
                    a.left(
                        "Personalize your local LarpStation profile.",
                        235,
                        331,
                        31,
                        LIGHT,
                        DIM,
                    );
                }
            }
            Login => {
                hero(a, f);
                description(
                    a,
                    "Add Larp-In?",
                    &[
                        "Sign in with a controller on a separate SDDM",
                        "login screen. Your current login screen stays",
                        "the default until you switch.",
                    ],
                );
            }
            App(i) => {
                hero(a, f);
                let name = APPS[i];
                if f.machine.apps[i] {
                    description(
                        a,
                        &format!("Set up {name}?"),
                        &[
                            "Already installed. Choose whether to open",
                            "the app for sign-in after setup.",
                        ],
                    );
                } else {
                    let line = [
                        "Launch your PC games and browse your library.",
                        "Listen to your music and playlists as you play.",
                        "Watch YouTube through Red in TV mode.",
                    ][i];
                    description(
                        a,
                        &format!("Install {name}?"),
                        &[
                            line,
                            "Install from Flathub for this user.",
                            "You can sign in after installation.",
                        ],
                    );
                }
            }
            Review => review(a, f),
            Working => {
                a.at("mark", 960, 322, 152, 121, WHITE, 255);
                a.center(&f.stage, 960, 502, 58, LIGHT, WHITE);
                a.fill(409, 609, 1102, 4, WHITE, 52);
                let width = (11.02 * f.progress) as u32;
                a.fill(409, 609, width, 4, WHITE, 230);
                let x = 409 + ((t * 0.48).fract() * width as f32) as i32;
                a.at("glow", x, 611, 136, 27, WHITE, 125);
                a.center(
                    &format!("{}%", f.progress as u32),
                    960,
                    661,
                    31,
                    NORMAL,
                    DIM,
                );
            }
            Sign(i) => {
                hero(a, f);
                let text = if f.preview && f.opened {
                    [
                        "The app would open in its own window.",
                        "Return to setup and select Continue.",
                    ]
                } else if f.preview {
                    [
                        "This is a preview. No app will launch.",
                        "Select Skip to move to the next step.",
                    ]
                } else if f.opened {
                    [
                        "Finish signing in inside the app.",
                        "Return here and select Continue when ready.",
                    ]
                } else {
                    [
                        "Sign in securely in the app’s own window.",
                        "You can skip this and sign in later.",
                    ]
                };
                description(
                    a,
                    &format!("Sign in to {}", ["Steam", "Spotify", "YouTube"][i]),
                    &text,
                );
                if !f.error.is_empty() {
                    a.left(&f.error, 235, 511, 26, NORMAL, 0xffaf9e);
                }
            }
            Failed => {
                hero(a, f);
                description(
                    a,
                    "Setup stopped",
                    &[
                        "Open the installation log to see what happened.",
                        "Completed steps are kept when you try again.",
                    ],
                );
            }
            Finish => {
                hero(a, f);
                if f.preview {
                    description(
                        a,
                        "Preview complete",
                        &[
                            "No changes were made. Run the installer",
                            "without preview mode to install LarpStation.",
                        ],
                    );
                } else if f.login {
                    description(
                        a,
                        "You’re ready",
                        &[
                            "Sign out and choose LarpStation.",
                            "To switch to Larp-In, open Settings, then",
                            "System and Updates.",
                        ],
                    );
                } else {
                    description(
                        a,
                        "You’re ready",
                        &[
                            "Sign out and choose LarpStation from your",
                            "login screen’s session picker.",
                        ],
                    );
                }
            }
            Welcome => {}
        }
    }
    for (i, choice) in f.choices().iter().enumerate() {
        let (x, y) = button_pos(f, i);
        a.button(choice, x, y, f.cursor == i);
    }
    a.dx = 0;
    a.opacity = 1.;
    if f.preview {
        a.center("Preview", 1690, 93, 25, NORMAL, BLUE);
    }
    if !f.details && !matches!(f.page, Welcome | Working | Sign(_) | Finish) {
        a.left(
            if gamepad { "B    Back" } else { "Esc    Back" },
            100,
            998,
            26,
            NORMAL,
            DIM,
        );
    }
    if !f.details {
        a.left(
            if gamepad {
                "Y    Installation log"
            } else {
                "L    Installation log"
            },
            1316,
            998,
            25,
            NORMAL,
            DIM,
        );
        a.left(
            if gamepad {
                if muted {
                    "X    Sound off"
                } else {
                    "X    Sound on"
                }
            } else if muted {
                "M    Sound off"
            } else {
                "M    Sound on"
            },
            1645,
            998,
            25,
            NORMAL,
            DIM,
        );
    }
    if f.details {
        detail(a, f);
    }
}
