//! Minimal, opt-in desktop notifications. No message bodies, actions or file loading.
use gio::{
    glib::{self, variant::ToVariant},
    BusNameOwnerFlags, BusType, DBusNodeInfo,
};
use smithay::reexports::calloop::channel::{sync_channel, Event, SyncSender};
use std::{cell::Cell, thread};

use super::{AnvilState, Backend, Cue};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const INTERFACE: &str = r#"<node><interface name="org.freedesktop.Notifications">
<method name="GetCapabilities"><arg type="as" direction="out"/></method>
<method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/>
<arg type="s" direction="out"/><arg type="s" direction="out"/></method>
<method name="Notify"><arg type="s"/><arg type="u"/><arg type="s"/><arg type="s"/>
<arg type="s"/><arg type="as"/><arg type="a{sv}"/><arg type="i"/><arg type="u" direction="out"/></method>
<method name="CloseNotification"><arg type="u"/></method>
<signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
</interface></node>"#;

#[derive(Debug)]
pub(super) struct Notice {
    pub(super) text: String,
    // Only captures produced by this compositor get an action. A desktop
    // notification with identical text still cannot open anything.
    pub(super) capture: Option<std::path::PathBuf>,
}

enum Message {
    Show(u32, String, Option<Cue>),
    Close(u32),
}

fn clean(text: &str, max: usize) -> String {
    text.chars()
        .take(max)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn serve(tx: SyncSender<Message>) {
    let context = glib::MainContext::new();
    let _ = context.with_thread_default(|| {
        let main = glib::MainLoop::new(Some(&context), false);
        let stop = main.clone();
        let failed = main.clone();
        let owner = gio::bus_own_name(
            BusType::Session,
            NAME,
            BusNameOwnerFlags::DO_NOT_QUEUE,
            move |bus, _| {
                let Some(info) = DBusNodeInfo::for_xml(INTERFACE)
                    .ok()
                    .and_then(|n| n.lookup_interface(NAME))
                else {
                    return;
                };
                let send = tx.clone();
                let next = Cell::new(0u32);
                let result = bus
                    .register_object(PATH, &info)
                    .method_call(move |conn, _, _, _, method, args, call| {
                        let result = match method {
                            "GetServerInformation" => ("LarpStation", "LarpStation", "1", "1.2").to_variant(),
                            "GetCapabilities" => (Vec::<String>::new(),).to_variant(),
                            "Notify" => {
                                let id = args.child_get::<u32>(1);
                                let id = if id == 0 {
                                    next.set(next.get().wrapping_add(1).max(1));
                                    next.get()
                                } else {
                                    id
                                };
                                let app = clean(args.child_value(0).str().unwrap_or_default(), 24);
                                let title = clean(args.child_value(3).str().unwrap_or_default(), 80);
                                let text = match (app.is_empty(), title.is_empty()) {
                                    (true, _) => title,
                                    (_, true) => app,
                                    _ => format!("{app} · {title}"),
                                };
                                let hints = glib::VariantDict::new(Some(&args.child_value(6)));
                                let silent = hints
                                    .lookup::<bool>("suppress-sound")
                                    .ok()
                                    .flatten()
                                    .unwrap_or(false);
                                let cue = if silent {
                                    None
                                } else if hints.lookup::<u8>("urgency").ok().flatten() == Some(2) {
                                    Some(Cue::ErrorToast)
                                } else if args.child_value(5).n_children() >= 2 {
                                    Some(Cue::Interactive)
                                } else {
                                    Some(Cue::Notification)
                                };
                                if send.try_send(Message::Show(id, text, cue)).is_err() {
                                    return call.return_dbus_error(
                                        "org.freedesktop.DBus.Error.LimitsExceeded",
                                        "Notification queue full",
                                    );
                                }
                                (id,).to_variant()
                            }
                            "CloseNotification" => {
                                let id = args.child_get::<u32>(0);
                                let _ = send.try_send(Message::Close(id));
                                let _ = conn.emit_signal(
                                    None,
                                    PATH,
                                    NAME,
                                    "NotificationClosed",
                                    Some(&(id, 3u32).to_variant()),
                                );
                                ().to_variant()
                            }
                            _ => {
                                return call
                                    .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", method)
                            }
                        };
                        call.return_value(Some(&result));
                    })
                    .build();
                if let Err(error) = result {
                    tracing::warn!(%error, "Could not register desktop notifications");
                    failed.quit();
                }
            },
            |_, _| tracing::info!("LarpStation desktop notifications active"),
            move |_, _| stop.quit(),
        );
        main.run();
        gio::bus_unown_name(owner);
    });
}

pub(super) fn install<B: Backend + 'static>(state: &mut AnvilState<B>) {
    if !state.home.desktop_notifications
        || std::env::var("CONSOLE_DE_WAYLAND_MODE").as_deref() != Ok("native")
    {
        return;
    }
    let (tx, rx) = sync_channel(16);
    let mut current = None;
    if state
        .handle
        .insert_source(rx, move |event, _, state| {
            let playback = state.media_player_focused();
            let home = &mut state.home;
            match event {
                Event::Msg(Message::Show(id, text, cue)) if home.audio_active && !text.is_empty() => {
                    let replacing = current.is_some_and(|(last, _)| last == id);
                    if !home.do_not_disturb && !playback {
                        if !replacing && home.banner_alpha(std::time::Instant::now()).is_none() {
                            if let Some(cue) = cue { home.cue(cue); }
                        }
                        home.changed();
                        home.banner = Some((text.clone(), std::time::Instant::now(), home.version));
                        current = Some((id, home.version));
                    }
                    home.record_notification(&text);
                }
                Event::Msg(Message::Close(id)) => {
                    if let Some((_, _, revision)) = &home.banner {
                        if current == Some((id, *revision)) {
                            home.banner = None;
                            home.changed();
                            current = None;
                        }
                    }
                }
                _ => (),
            }
        })
        .is_ok()
    {
        thread::spawn(move || serve(tx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "run only under a disposable dbus-run-session"]
    fn private_bus_receives_summary_and_close() {
        assert_eq!(std::env::var("PS5_WC_PRIVATE_TEST_BUS").as_deref(), Ok("1"));
        let (tx, rx) = sync_channel(4);
        thread::spawn(move || serve(tx));
        let invoke = |method: &str, args: &[&str]| {
            std::process::Command::new("gdbus")
                .args([
                    "call",
                    "--session",
                    "--dest",
                    NAME,
                    "--object-path",
                    PATH,
                    "--method",
                ])
                .arg(format!("{NAME}.{method}"))
                .args(args)
                .output()
                .unwrap()
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !invoke("GetServerInformation", &[]).status.success() {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(std::time::Duration::from_millis(30));
        }
        let reply = invoke(
            "Notify",
            &["Fixture", "0", "", "Ready", "Private", "[]", "{}", "3000"],
        );
        assert!(reply.status.success(), "{reply:?}");
        assert!(matches!(rx.try_recv(), Ok(Message::Show(1, text, Some(Cue::Notification))) if text == "Fixture · Ready"));
        assert!(invoke("CloseNotification", &["1"]).status.success());
        assert!(matches!(rx.try_recv(), Ok(Message::Close(1))));
        for (actions, hints, expected) in [
            ("[]", "{'urgency': <byte 2>}", Some(Cue::ErrorToast)),
            ("['default','Open']", "{}", Some(Cue::Interactive)),
            ("['default','Open']", "{'suppress-sound': <true>}", None),
        ] {
            let reply = invoke("Notify", &["Fixture", "0", "", "Ready", "", actions, hints, "3000"]);
            assert!(reply.status.success(), "{reply:?}");
            assert!(matches!(rx.try_recv(), Ok(Message::Show(_, _, cue)) if cue == expected));
        }
    }

    #[test]
    fn desktop_contract_and_summary_are_bounded() {
        assert!(DBusNodeInfo::for_xml(INTERFACE)
            .unwrap()
            .lookup_interface(NAME)
            .is_some());
        assert_eq!(clean("one\ntwo\tthree", 7), "one two");
        assert_eq!(clean("🎮🎮🎮", 2), "🎮🎮");
    }
}
