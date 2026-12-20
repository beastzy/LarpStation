//! A private BlueZ connection owns only this page's discovery session and agent.
use super::{Item, Job, Message, Report, Row};
use gio::{
    glib::{self, variant::ObjectPath, Variant},
    prelude::{CancellableExt, ToVariant},
    BusType, Cancellable, DBusCallFlags, DBusConnection, DBusConnectionFlags, DBusNodeInfo,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const AGENT: &str = "/org/ps5wc/Pairing";
const UNAVAILABLE: &str = "Bluetooth unavailable. Check BlueZ and your Bluetooth adapter.";
const CANCEL: &str = "Pairing cancelled.";
type Result<T> = std::result::Result<T, &'static str>;
type Fields = HashMap<String, Variant>;
type Objects = HashMap<ObjectPath, HashMap<String, Fields>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Pair,
    Connect,
    Forget,
}
impl Action {
    pub(super) fn question(self) -> &'static str {
        match self {
            Self::Pair => "Pair and connect this accessory?",
            Self::Connect => "Connect this saved accessory?",
            Self::Forget => "Forget and disconnect? Have another controller or keyboard ready.",
        }
    }
    pub(super) fn status(self) -> &'static str {
        match self {
            Self::Pair => "Pairing…",
            Self::Connect => "Connecting…",
            Self::Forget => "Removing accessory…",
        }
    }
    pub(super) fn button(self) -> &'static str {
        match self {
            Self::Pair => "Pair",
            Self::Connect => "Connect",
            Self::Forget => "Forget",
        }
    }
}

#[derive(Clone)]
pub(super) struct Accessory {
    pub(super) path: ObjectPath,
    adapter: ObjectPath,
    paired: bool,
    connected: bool,
}

impl Accessory {
    pub(super) fn action(&self, forget: bool) -> Option<Action> {
        if forget {
            return self.paired.then_some(Action::Forget);
        }
        if self.connected {
            return None;
        }
        Some(if self.paired {
            Action::Connect
        } else {
            Action::Pair
        })
    }

    fn row(self, name: &str, battery: Option<u8>) -> Row {
        let mut state = if self.connected {
            "Connected"
        } else if self.paired {
            "Saved"
        } else {
            "Nearby"
        }
        .to_owned();
        if self.connected {
            if let Some(n) = battery.filter(|n| *n <= 100) {
                state.push_str(&format!("   ·   {n}%"));
            }
        }
        let active = self.connected;
        let mut row = Row::new(name, &state, Item::Accessory(self));
        row.active = active;
        row
    }
}

pub(super) fn preview() -> Vec<Row> {
    ["Wireless Controller", "Headset"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            Accessory {
                path: ObjectPath::try_from(format!("/preview/device{i}")).unwrap(),
                adapter: ObjectPath::try_from("/preview").unwrap(),
                paired: true,
                connected: i == 0,
            }
            .row(name, Some(80))
        })
        .collect()
}

fn call(
    bus: &DBusConnection,
    path: &str,
    iface: &str,
    method: &str,
    args: Option<Variant>,
) -> Result<Variant> {
    bus.call_sync(
        Some(BLUEZ),
        path,
        iface,
        method,
        args.as_ref(),
        None,
        DBusCallFlags::NONE,
        3500,
        Cancellable::NONE,
    )
    .map_err(|_| UNAVAILABLE)
}

fn objects(bus: &DBusConnection) -> Result<Objects> {
    call(
        bus,
        "/",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
    )?
    .get::<(Objects,)>()
    .map(|v| v.0)
    .ok_or(UNAVAILABLE)
}

fn flag(fields: &Fields, key: &str) -> bool {
    fields.get(key).and_then(Variant::get).unwrap_or(false)
}

fn rows(objects: &Objects, nearby: bool) -> Vec<Row> {
    let mut list = vec![];
    for (path, interfaces) in objects {
        let Some(fields) = interfaces.get(DEVICE) else {
            continue;
        };
        let Some(adapter) = fields.get("Adapter").and_then(Variant::get::<ObjectPath>) else {
            continue;
        };
        let paired = flag(fields, "Paired");
        let connected = flag(fields, "Connected");
        if (!paired && !connected && (!nearby || !fields.contains_key("RSSI"))) || flag(fields, "Blocked") {
            continue;
        }
        let Some(name) = ["Alias", "Name", "Address"]
            .into_iter()
            .find_map(|k| fields.get(k)?.str())
        else {
            continue;
        };
        let battery = interfaces
            .get("org.bluez.Battery1")
            .and_then(|b| b.get("Percentage"))
            .and_then(Variant::get);
        let device = Accessory {
            path: path.clone(),
            adapter,
            paired,
            connected,
        };
        let address = fields.get("Address").and_then(Variant::str).unwrap_or("");
        let label = if address != name && address.len() >= 5 && address.is_ascii() {
            format!("{name}   ·   {}", &address[address.len() - 5..])
        } else {
            name.to_owned()
        };
        list.push(device.row(&label, battery));
    }
    list.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| a.name.cmp(&b.name)));
    list
}

pub(super) fn run(job: &Job, request: Option<(Accessory, Action)>, discover: bool) -> Report {
    let address =
        gio::dbus_address_get_for_bus_sync(BusType::System, Cancellable::NONE).map_err(|_| UNAVAILABLE)?;
    session(&address, job, request, discover, Duration::from_secs(10))
}

fn session(
    address: &str,
    job: &Job,
    request: Option<(Accessory, Action)>,
    discover: bool,
    duration: Duration,
) -> Report {
    let bus = DBusConnection::for_address_sync(
        address,
        DBusConnectionFlags::AUTHENTICATION_CLIENT | DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None,
        Cancellable::NONE,
    )
    .map_err(|_| UNAVAILABLE)?;
    bus.set_exit_on_close(false);
    let result = manage(&bus, job, request, discover, duration);
    let _ = bus.close_sync(Cancellable::NONE);
    result
}

fn manage(
    bus: &DBusConnection,
    job: &Job,
    request: Option<(Accessory, Action)>,
    discover: bool,
    duration: Duration,
) -> Report {
    let mut snapshot = objects(bus)?;
    let mut adapters: Vec<_> = snapshot
        .iter()
        .filter_map(|(p, i)| i.get(ADAPTER).filter(|f| flag(f, "Powered")).map(|_| p.clone()))
        .collect();
    adapters.sort();
    let Some(adapter) = adapters.first() else {
        return Err("No powered Bluetooth adapter. Turn on Bluetooth and try again.");
    };
    if job.cancelled() {
        return Err(CANCEL);
    }
    let mut note = "Select a saved accessory or search for nearby devices.";
    if discover {
        call(bus, adapter, ADAPTER, "StartDiscovery", None)
            .map_err(|_| "Could not scan. Check Bluetooth permissions and try again.")?;
        let start = Instant::now();
        let mut next = Duration::from_millis(700);
        while start.elapsed() < duration && !job.cancelled() {
            if start.elapsed() >= next {
                if let Ok(snapshot) = objects(bus) {
                    job.post(Message::Nearby(rows(&snapshot, true)));
                }
                next = start.elapsed() + Duration::from_secs(1);
            }
            thread::sleep(Duration::from_millis(80));
        }
        // Snapshot before releasing discovery so nearby RSSI is still available.
        let found = if job.cancelled() {
            Err(CANCEL)
        } else {
            objects(bus)
        };
        let _ = call(bus, adapter, ADAPTER, "StopDiscovery", None);
        snapshot = found?;
        note = "Select a nearby accessory to pair. Match the address on your device.";
    } else if let Some((device, action)) = request {
        let path = &device.path;
        let fields = snapshot
            .get(path)
            .and_then(|i| i.get(DEVICE))
            .ok_or("Accessory unavailable. Search again.")?;
        if fields
            .get("Adapter")
            .and_then(Variant::get::<ObjectPath>)
            .as_ref()
            != Some(&device.adapter)
            || flag(fields, "Blocked")
        {
            return Err("Accessory unavailable. Check Bluetooth settings.");
        }
        if action == Action::Forget {
            if !flag(fields, "Paired") {
                return Err("Accessory no longer paired.");
            }
            call(
                bus,
                &device.adapter,
                ADAPTER,
                "RemoveDevice",
                Some((path,).to_variant()),
            )
            .map_err(|_| "Could not forget the accessory.")?;
            note = "Accessory forgotten.";
        } else {
            if !flag(fields, "Paired") {
                if action != Action::Pair {
                    return Err("Pair this accessory again.");
                }
                pair(bus, path, job)?;
            }
            if job.cancelled() {
                return Err(CANCEL);
            }
            let connected = |o: &Objects| {
                o.get(path)
                    .and_then(|i| i.get(DEVICE))
                    .is_some_and(|f| flag(f, "Connected"))
            };
            if !connected(&snapshot) {
                let _ = bus.call_sync(
                    Some(BLUEZ),
                    path,
                    DEVICE,
                    "Connect",
                    None,
                    None,
                    DBusCallFlags::NONE,
                    15000,
                    Cancellable::NONE,
                );
            }
            snapshot = objects(bus)?;
            note = if connected(&snapshot) {
                "Accessory connected."
            } else {
                "Could not connect. Wake the accessory and select it again."
            };
            return Ok((rows(&snapshot, false), note.into()));
        }
        snapshot = objects(bus)?;
    }
    let list = rows(&snapshot, discover);
    if list.is_empty() {
        note = if discover {
            "Nothing found. Put the accessory in pairing mode and try again."
        } else {
            "No saved accessories. Put a device in pairing mode to find it."
        };
    }
    Ok((list, note.into()))
}

const XML: &str = r#"<node><interface name="org.bluez.Agent1">
<method name="Release"/><method name="Cancel"/>
<method name="RequestConfirmation"><arg type="o" direction="in"/><arg type="u" direction="in"/></method>
<method name="RequestAuthorization"><arg type="o" direction="in"/></method>
<method name="DisplayPasskey"><arg type="o" direction="in"/><arg type="u" direction="in"/><arg type="q" direction="in"/></method>
<method name="AuthorizeService"><arg type="o" direction="in"/><arg type="s" direction="in"/></method>
</interface></node>"#;

// Never request default-agent rights. The private context dispatches BlueZ
// callbacks for the explicitly selected device without blocking the compositor.
fn pair(bus: &DBusConnection, path: &ObjectPath, job: &Job) -> Result<()> {
    let ctx = glib::MainContext::new();
    ctx.with_thread_default(|| {
        let owner = bus
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "GetNameOwner",
                Some(&(BLUEZ,).to_variant()),
                None,
                DBusCallFlags::NONE,
                2000,
                Cancellable::NONE,
            )
            .ok()
            .and_then(|v| v.get::<(String,)>())
            .ok_or(UNAVAILABLE)?
            .0;
        let info = DBusNodeInfo::for_xml(XML)
            .map_err(|_| UNAVAILABLE)?
            .lookup_interface("org.bluez.Agent1")
            .ok_or(UNAVAILABLE)?;
        let target = path.clone();
        let notify = Job {
            stop: job.stop.clone(),
            send: job.send.clone(),
        };
        let pending = Rc::new(RefCell::new(None));
        let prompt = pending.clone();
        let registration = bus
            .register_object(AGENT, &info)
            .method_call(move |_, sender, _, _, method, args, inv| {
                let reject = |inv: gio::DBusMethodInvocation| {
                    inv.return_dbus_error("org.bluez.Error.Rejected", "Pairing declined")
                };
                if sender != Some(owner.as_str()) || notify.cancelled() {
                    return reject(inv);
                }
                if matches!(method, "Cancel" | "Release") {
                    if let Some((old, _)) = prompt.borrow_mut().take() {
                        reject(old);
                    }
                    return inv.return_value(None);
                }
                if args.child_value(0).get::<ObjectPath>().as_ref() != Some(&target) {
                    return reject(inv);
                }
                match method {
                    "RequestConfirmation" if prompt.borrow().is_none() => {
                        let Some(n) = args.child_value(1).get::<u32>().filter(|n| *n <= 999999) else {
                            return reject(inv);
                        };
                        let (tx, rx) = mpsc::channel();
                        *prompt.borrow_mut() = Some((inv, rx));
                        notify.post(Message::Compare(format!("{n:06}"), tx));
                    }
                    "DisplayPasskey" => {
                        let n = args.child_value(1).get::<u32>().unwrap_or_default();
                        notify.post(Message::Status(format!(
                            "Type {n:06} on the accessory, then press Enter."
                        )));
                        inv.return_value(None);
                    }
                    "RequestAuthorization" => inv.return_value(None),
                    "AuthorizeService" => {
                        let uuid = args.child_value(1);
                        let allowed = uuid
                            .str()
                            .and_then(|s| s.strip_suffix("-0000-1000-8000-00805f9b34fb"))
                            .is_some_and(|s| {
                                matches!(
                                    s,
                                    "00001124"
                                        | "00001812"
                                        | "0000110b"
                                        | "0000110c"
                                        | "0000110e"
                                        | "00001108"
                                        | "0000111e"
                                )
                            });
                        if allowed {
                            inv.return_value(None);
                        } else {
                            reject(inv);
                        }
                    }
                    _ => reject(inv),
                }
            })
            .build()
            .map_err(|_| UNAVAILABLE)?;
        let agent = ObjectPath::try_from(AGENT).unwrap();
        if call(
            bus,
            "/org/bluez",
            "org.bluez.AgentManager1",
            "RegisterAgent",
            Some((&agent, "DisplayYesNo").to_variant()),
        )
        .is_err()
        {
            let _ = bus.unregister_object(registration);
            return Err("Could not register the pairing agent.");
        }
        let (tx, rx) = mpsc::channel();
        let cancel = Cancellable::new();
        bus.call(
            Some(BLUEZ),
            path,
            DEVICE,
            "Pair",
            None,
            None,
            DBusCallFlags::NONE,
            60000,
            Some(&cancel),
            move |reply| {
                let _ = tx.send(reply);
            },
        );
        let mut stopped = false;
        let result = loop {
            while ctx.pending() {
                ctx.iteration(false);
            }
            if let Ok(reply) = rx.try_recv() {
                break reply;
            }
            if job.cancelled() && !stopped {
                stopped = true;
                cancel.cancel();
            }
            let answer = pending.borrow().as_ref().and_then(|(_, rx)| match rx.try_recv() {
                Ok(yes) => Some(yes),
                Err(mpsc::TryRecvError::Disconnected) => Some(false),
                _ => None,
            });
            if let Some(yes) = answer {
                if let Some((inv, _)) = pending.borrow_mut().take() {
                    if yes && !job.cancelled() {
                        inv.return_value(None);
                    } else {
                        inv.return_dbus_error("org.bluez.Error.Rejected", "Pairing declined");
                    }
                }
            }
            thread::sleep(Duration::from_millis(20));
        };
        if let Some((inv, _)) = pending.borrow_mut().take() {
            inv.return_dbus_error("org.bluez.Error.Canceled", CANCEL);
        }
        if stopped
            || result
                .as_ref()
                .is_err_and(|e| e.matches(gio::IOErrorEnum::TimedOut))
        {
            let _ = call(bus, path, DEVICE, "CancelPairing", None);
        }
        let _ = call(
            bus,
            "/org/bluez",
            "org.bluez.AgentManager1",
            "UnregisterAgent",
            Some((&agent,).to_variant()),
        );
        let _ = bus.unregister_object(registration);
        if stopped {
            return Err(CANCEL);
        }
        result
            .map(|_| ())
            .map_err(|_| "Pairing failed. Check pairing mode or use system settings for PIN entry.")
    })
    .map_err(|_| UNAVAILABLE)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires tests/accessories.py on a private bus"]
    fn simulated_bluez() {
        let address = std::env::var("PS5_WC_TEST_BLUEZ").expect("private test bus");
        let (send, receive) = smithay::reexports::calloop::channel::channel();
        let job = Job {
            stop: Default::default(),
            send,
        };
        let run = |action, discover| {
            session(&address, &job, action, discover, Duration::ZERO)
                .unwrap()
                .0
        };
        assert!(run(None, false).is_empty());
        let list = run(None, true);
        let Item::Accessory(a) = &list[0].item else {
            panic!()
        };
        assert_eq!(a.action(false), Some(Action::Pair));
        assert_eq!(a.action(true), None);
        thread::scope(|s| {
            let handle = s.spawn(|| run(Some((a.clone(), Action::Pair)), false));
            let start = Instant::now();
            loop {
                if let Ok(super::super::Update(_, Message::Compare(code, tx))) = receive.try_recv() {
                    assert_eq!(code, "001234");
                    tx.send(true).unwrap();
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(4),
                    "missing pairing challenge"
                );
                thread::sleep(Duration::from_millis(20));
            }
            let paired = handle.join().unwrap();
            assert!(paired[0].active);
            assert!(paired[0].detail.contains("78%"));
            let Item::Accessory(saved) = &paired[0].item else {
                panic!()
            };
            assert_eq!(saved.action(true), Some(Action::Forget));
            assert!(run(Some((saved.clone(), Action::Forget)), false).is_empty());
        });
    }
}
