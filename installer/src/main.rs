mod draw;
mod flow;
mod screens;
mod sound;

use draw::*;
use flow::{Flow, Page};
use screens::{button_pos, scene};
use sdl2::{
    controller::{Axis, Button},
    event::{Event, WindowEvent},
    keyboard::Keycode as K,
    mouse::MouseButton,
    video::FullscreenType,
};
use sound::{Cue, Sound};
use std::{
    env, thread,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

fn hit(f: &Flow, x: i32, y: i32) -> Option<usize> {
    (0..f.choices().len()).find(|&i| {
        let (cx, cy) = button_pos(f, i);
        (x - cx).abs() < 285 && (y - cy).abs() < 43
    })
}

fn bounded_scroll(f: &mut Flow, lines: i32) {
    f.scroll = f
        .scroll
        .saturating_add_signed(lines as isize)
        .min(f.log.len().saturating_sub(23));
}

// Used only by sudo on desktops lacking their own graphical askpass program.
// The only output is the answer on sudo's dedicated pipe.
fn prompt(sdl: &sdl2::Sdl, art: &mut Art) -> Result<(), String> {
    let mut input = Zeroizing::new(String::with_capacity(512));
    let mut events = sdl.event_pump()?;
    sdl.video()?.text_input().start();
    loop {
        art.backdrop(0., true);
        art.center("LarpStation Setup", 960, 208, 65, LIGHT, WHITE);
        art.center(
            "Enter your Linux password for system changes.",
            960,
            349,
            42,
            LIGHT,
            WHITE,
        );
        art.at("pill", 960, 511, 990, 118, 0xb1bcd9, 44);
        art.center(
            &"•".repeat(input.chars().count().min(36)),
            960,
            504,
            42,
            NORMAL,
            WHITE,
        );
        art.button("Authenticate", 960, 712, true);
        art.center("Esc    Cancel", 960, 878, 36, NORMAL, DIM);
        art.canvas.present();
        match events.wait_event() {
            Event::TextInput { text, .. }
                if input.len() + text.len() <= 510 && !text.contains(['\r', '\n', '\0']) =>
            {
                input.push_str(&text)
            }
            Event::KeyDown {
                keycode: Some(K::Backspace),
                ..
            } => {
                input.pop();
            }
            Event::KeyDown {
                keycode: Some(K::Return | K::KpEnter),
                ..
            }
            | Event::MouseButtonDown {
                x: 670..=1250,
                y: 650..=770,
                ..
            } => {
                println!("{}", input.as_str());
                return Ok(());
            }
            Event::Quit { .. }
            | Event::KeyDown {
                keycode: Some(K::Escape),
                ..
            }
            | Event::MouseButtonDown { y: 820..=940, .. } => {
                return Err("Authentication canceled".into())
            }
            _ => {}
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.iter().any(|s| s == "--version") {
        println!("LarpStation Setup {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|s| s == "--help") {
        println!("LarpStation Setup [--preview] [--mute] [--windowed] [--reduced-motion]");
        return Ok(());
    }
    let flag = |key: &str| args.iter().any(|s| s == key);
    let preview = flag("--preview");
    let askpass = flag("--askpass");
    let still = flag("--reduced-motion");
    let mut muted = flag("--mute");
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    env::set_current_dir(exe.parent().ok_or("Missing AppDir")?).map_err(|e| e.to_string())?;
    sdl2::hint::set("SDL_RENDER_SCALE_QUALITY", "linear");
    sdl2::hint::set("SDL_VIDEO_X11_NET_WM_BYPASS_COMPOSITOR", "0");
    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    let bounds = video.display_bounds(0).map_err(|e| e.to_string())?;
    let (w, h) = if askpass {
        (780.min(bounds.width()), 440.min(bounds.height()))
    } else if flag("--windowed") {
        (1280.min(bounds.width()), 720.min(bounds.height()))
    } else {
        (bounds.width(), bounds.height())
    };
    let mut window = video
        .window(
            if askpass {
                "LarpStation • Authentication"
            } else {
                "LarpStation Setup"
            },
            w,
            h,
        )
        .allow_highdpi()
        .resizable()
        .position_centered()
        .build()
        .map_err(|e| e.to_string())?;
    if askpass {
        window.set_always_on_top(true);
    }
    if !askpass && !flag("--windowed") {
        let _ = window.set_fullscreen(FullscreenType::Desktop);
    }
    let canvas = window
        .into_canvas()
        .present_vsync()
        .build()
        .map_err(|e| e.to_string())?;
    let creator = canvas.texture_creator();
    let mut art = Art::new(canvas, &creator);
    if askpass {
        return prompt(&sdl, &mut art);
    }
    let mut f = Flow::new(preview);
    let mut sound = Sound::new(&sdl, true);
    muted |= !sound.available();
    sound.audible(!muted);
    if !muted {
        sound.play(Cue::Start);
    }
    let pads = sdl.game_controller().ok();
    let mut controllers = vec![];
    let mut events = sdl.event_pump()?;
    let mut focused = true;
    let mut restore_fullscreen = false;
    let mut stick_held = false;
    let mut start = Instant::now();
    let mut changed = start;
    let mut last_page = f.page;
    let mut mouse = Instant::now();
    let mut refresh = video
        .current_display_mode(0)
        .map_or(60, |m| m.refresh_rate.clamp(60, 240));
    'main: loop {
        let frame = Instant::now();
        for _ in 0..64 {
            let Ok(msg) = f.receiver.try_recv() else {
                break;
            };
            if let flow::Msg::Opened(true) = msg {
                restore_fullscreen = art.canvas.window().fullscreen_state() != FullscreenType::Off;
                let _ = art.canvas.window_mut().set_fullscreen(FullscreenType::Off);
                art.canvas.window_mut().minimize();
            }
            f.receive(msg);
        }
        for event in events.poll_iter() {
            let code = match event {
                Event::Quit { .. } => {
                    if f.page != Page::Working {
                        break 'main;
                    }
                    f.details = true;
                    continue;
                }
                Event::Window {
                    win_event: WindowEvent::FocusLost,
                    ..
                } => {
                    focused = false;
                    sound.audible(false);
                    continue;
                }
                Event::Window {
                    win_event: WindowEvent::FocusGained,
                    ..
                } => {
                    focused = true;
                    sound.audible(!muted);
                    if restore_fullscreen {
                        restore_fullscreen = false;
                        let _ = art
                            .canvas
                            .window_mut()
                            .set_fullscreen(FullscreenType::Desktop);
                    }
                    continue;
                }
                Event::Window {
                    win_event: WindowEvent::DisplayChanged(n),
                    ..
                } => {
                    refresh = video
                        .current_display_mode(n)
                        .map_or(60, |m| m.refresh_rate.clamp(60, 240));
                    continue;
                }
                Event::ControllerDeviceAdded { which, .. } => {
                    if let Some(pad) = pads.as_ref().and_then(|p| p.open(which).ok()) {
                        if !controllers
                            .iter()
                            .any(|p: &sdl2::controller::GameController| {
                                p.instance_id() == pad.instance_id()
                            })
                        {
                            controllers.push(pad);
                        }
                    }
                    continue;
                }
                Event::ControllerDeviceRemoved { which, .. } => {
                    controllers.retain(|p| p.instance_id() != which);
                    stick_held = false;
                    continue;
                }
                Event::ControllerButtonDown { button, .. } if focused => match button {
                    Button::A | Button::Start | Button::Guide => K::Return,
                    Button::B | Button::Back => K::Escape,
                    Button::Y => K::L,
                    Button::X => K::M,
                    Button::DPadUp | Button::DPadLeft => K::Up,
                    Button::DPadDown | Button::DPadRight => K::Down,
                    Button::LeftShoulder => K::PageUp,
                    Button::RightShoulder => K::PageDown,
                    _ => continue,
                },
                Event::ControllerAxisMotion {
                    axis: Axis::LeftY,
                    value,
                    ..
                } if focused => {
                    if value.unsigned_abs() < 9500 {
                        stick_held = false
                    }
                    if stick_held || value.unsigned_abs() < 19000 {
                        continue;
                    }
                    stick_held = true;
                    if value < 0 {
                        K::Up
                    } else {
                        K::Down
                    }
                }
                Event::MouseMotion { x, y, .. } => {
                    sdl.mouse().show_cursor(true);
                    mouse = Instant::now();
                    if !f.details && !f.opening {
                        if let Some(i) = hit(&f, x, y) {
                            if f.cursor != i {
                                f.cursor = i;
                                sound.play(Cue::Move);
                            }
                        }
                    }
                    continue;
                }
                Event::MouseButtonDown {
                    x,
                    y,
                    mouse_btn: MouseButton::Left,
                    ..
                } => {
                    if f.details {
                        if y < 237 && x > 1550 {
                            K::L
                        } else {
                            continue;
                        }
                    } else if y > 947 && x > 1615 {
                        K::M
                    } else if y > 947 && x > 1240 {
                        K::L
                    } else if y > 947 && x < 330 {
                        K::Escape
                    } else if let Some(i) = hit(&f, x, y) {
                        f.cursor = i;
                        K::Return
                    } else {
                        continue;
                    }
                }
                Event::MouseWheel { y, .. } if f.details => {
                    bounded_scroll(&mut f, y * 3);
                    continue;
                }
                Event::KeyDown {
                    keycode: Some(key),
                    repeat,
                    ..
                } if !repeat || matches!(key, K::Up | K::Down | K::PageUp | K::PageDown) => key,
                _ => continue,
            };
            match code {
                K::L | K::F2 => {
                    f.toggle_log();
                    sound.play(if f.details { Cue::Select } else { Cue::Back });
                }
                K::M => {
                    muted = !muted || !sound.available();
                    sound.audible(!muted);
                    if !muted {
                        sound.play(Cue::Move);
                    }
                }
                K::F11 => {
                    let win = art.canvas.window_mut();
                    let _ = win.set_fullscreen(if win.fullscreen_state() == FullscreenType::Off {
                        FullscreenType::Desktop
                    } else {
                        FullscreenType::Off
                    });
                }
                _ if f.details => match code {
                    K::Up => bounded_scroll(&mut f, 2),
                    K::Down => bounded_scroll(&mut f, -2),
                    K::PageUp => bounded_scroll(&mut f, 21),
                    K::PageDown => bounded_scroll(&mut f, -21),
                    K::Home => bounded_scroll(&mut f, 2000),
                    K::End => f.scroll = 0,
                    K::Escape | K::Return | K::Space => {
                        f.details = false;
                        sound.play(Cue::Back);
                    }
                    _ => {}
                },
                K::Escape | K::Backspace => {
                    if f.page == Page::Welcome {
                        break 'main;
                    }
                    if f.page != Page::Working {
                        f.back();
                        sound.play(Cue::Back);
                    }
                }
                K::Up | K::Down | K::Left | K::Right | K::Tab if !f.opening => {
                    let prev = f.cursor;
                    if code == K::Up || code == K::Left {
                        f.cursor = f.cursor.saturating_sub(1);
                    } else {
                        f.cursor = (f.cursor + 1).min(f.choices().len() - 1);
                    }
                    if f.cursor != prev {
                        sound.play(Cue::Move);
                    }
                }
                K::Return | K::KpEnter | K::Space if changed.elapsed().as_millis() >= 150 => {
                    if f.choose() {
                        break 'main;
                    }
                    sound.play(Cue::Select);
                }
                _ => {}
            }
        }
        if f.page != last_page {
            if f.page == Page::Finish {
                sound.play(Cue::Done);
            }
            changed = Instant::now();
            last_page = f.page;
        }
        if mouse.elapsed().as_secs() > 3 && sdl.mouse().is_cursor_showing() {
            sdl.mouse().show_cursor(false);
        }
        let t = start.elapsed().as_secs_f32();
        if t > 10000. {
            start = Instant::now();
        }
        art.backdrop(t, still);
        if !still {
            let amount = 1. - (1. - (changed.elapsed().as_secs_f32() / 0.37).min(1.)).powi(3);
            art.opacity = amount;
            art.dx = ((1. - amount) * 45.) as i32;
        }
        scene(&mut art, &f, muted, !controllers.is_empty());
        art.canvas.present();
        let limit = if !focused {
            12
        } else if still {
            30
        } else {
            refresh
        };
        let wait = Duration::from_secs_f64(1. / limit as f64).saturating_sub(frame.elapsed());
        if wait > Duration::from_millis(1) {
            thread::sleep(wait - Duration::from_micros(600));
        }
    }
    sound.audible(false);
    thread::sleep(Duration::from_millis(58));
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("LarpStation Setup: {e}");
        let _ = sdl2::messagebox::show_simple_message_box(
            sdl2::messagebox::MessageBoxFlag::ERROR,
            "LarpStation Setup",
            &e,
            None,
        );
        std::process::exit(1)
    }
}
