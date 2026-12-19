//! NetworkManager's system bus API. Only called from the on-demand Wi-Fi worker.
use gio::{
    glib::{
        self,
        variant::{FromVariant, ObjectPath},
        Variant,
    },
    prelude::ToVariant,
    BusType, Cancellable, DBusCallFlags, DBusConnection,
};
use std::{collections::HashMap, thread, time::Duration};

use super::Secret;

const NM: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
const WIFI: &str = "802-11-wireless";
const SECURITY: &str = "802-11-wireless-security";
const UNAVAILABLE: &str = "NetworkManager is unavailable. Check your network service.";
const FAILED: &str = "Could not connect. Check the password and signal, then try again.";
type Fields = HashMap<String, Variant>;
type Settings = HashMap<String, Fields>;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Security {
    Open,
    Personal(&'static str),
    Unsupported,
}

fn security(flags: u32, wpa: u32, rsn: u32) -> Security {
    // NM80211ApSecurityFlags. Never treat an unknown security mode as open.
    let auth = wpa | rsn;
    if auth & 0x400 != 0 {
        Security::Personal("sae")
    } else if auth & 0x100 != 0 {
        Security::Personal("wpa-psk")
    } else if flags & 1 == 0 && auth == 0 {
        Security::Open
    } else {
        Security::Unsupported
    }
}

#[derive(Clone, Debug)]
pub(super) struct Network {
    ssid: Vec<u8>,
    device: ObjectPath,
    pub(super) ap: ObjectPath,
    profile: Option<ObjectPath>,
    pub active: bool,
    pub security: Security,
    pub strength: u8,
}

impl Network {
    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.ssid)
            .chars()
            .filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
            .collect()
    }

    pub fn saved(&self) -> bool {
        self.profile.is_some()
    }

    pub fn preview(name: &str, strength: u8, active: bool) -> Self {
        Self {
            ssid: name.as_bytes().to_vec(),
            device: ObjectPath::try_from("/").unwrap(),
            ap: ObjectPath::try_from("/").unwrap(),
            profile: None,
            active,
            security: Security::Personal("wpa-psk"),
            strength,
        }
    }

    fn settings(&self, password: Option<&Secret>) -> Result<Settings> {
        let user = glib::user_name();
        let user = user
            .to_str()
            .filter(|s| !s.is_empty() && !s.contains(':'))
            .ok_or(FAILED)?;
        let connection = Fields::from([
            ("type".into(), WIFI.to_variant()),
            ("permissions".into(), vec![format!("user:{user}:")].to_variant()),
        ]);
        let mut settings = Settings::from([
            ("connection".into(), connection),
            (
                WIFI.into(),
                Fields::from([("ssid".into(), self.ssid.to_variant())]),
            ),
        ]);
        match self.security {
            Security::Personal(method) => {
                let psk = password.ok_or(FAILED)?.text();
                if !(8..=63).contains(&psk.len())
                    && !(psk.len() == 64 && psk.bytes().all(|c| c.is_ascii_hexdigit()))
                {
                    return Err("Enter a Wi-Fi password of 8 to 63 bytes or a 64-digit hexadecimal key.");
                }
                settings.insert(
                    SECURITY.into(),
                    Fields::from([
                        ("key-mgmt".into(), method.to_variant()),
                        ("psk".into(), psk.to_variant()),
                    ]),
                );
            }
            Security::Open => {}
            Security::Unsupported => {
                return Err("Set up this network in your system network settings first.")
            }
        }
        Ok(settings)
    }
}

pub(super) enum Task {
    Scan,
    Join(Network, Option<Secret>),
}

pub(super) enum Reply {
    Networks(Vec<Network>),
    Connected(ObjectPath, &'static str),
    Error(&'static str),
}

pub(super) fn run(task: Task) -> Reply {
    let Ok(bus) = gio::bus_get_sync(BusType::System, Cancellable::NONE) else {
        return Reply::Error(UNAVAILABLE);
    };
    let nm = Manager(bus);
    match task {
        Task::Scan => nm.scan().map(Reply::Networks),
        Task::Join(network, password) => nm.join(network, password),
    }
    .unwrap_or_else(Reply::Error)
}

struct Manager(DBusConnection);

impl Manager {
    fn call(&self, path: &str, iface: &str, method: &str, args: Option<Variant>) -> Result<Variant> {
        self.0
            .call_sync(
                Some(NM),
                path,
                iface,
                method,
                args.as_ref(),
                None,
                DBusCallFlags::NO_AUTO_START,
                5000,
                Cancellable::NONE,
            )
            .map_err(|e| {
                if e.message().contains("NotAuthorized") || e.message().contains("PermissionDenied") {
                    "NetworkManager denied access. Check your session permissions."
                } else {
                    UNAVAILABLE
                }
            })
    }

    fn get<T: FromVariant>(&self, path: &str, iface: &str, prop: &str) -> Result<T> {
        self.call(
            path,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some((iface, prop).to_variant()),
        )?
        .child_value(0)
        .as_variant()
        .and_then(|v| v.get())
        .ok_or(UNAVAILABLE)
    }

    fn saved(&self, device: &ObjectPath) -> Vec<(Vec<u8>, String, ObjectPath)> {
        let paths: Vec<ObjectPath> = self
            .get(device, DEVICE, "AvailableConnections")
            .unwrap_or_default();
        paths
            .into_iter()
            .filter_map(|path| {
                let data = self
                    .call(&path, PROFILE, "GetSettings", None)
                    .ok()?
                    .child_value(0)
                    .get::<Settings>()?;
                let ssid = data.get(WIFI)?.get("ssid")?.get()?;
                let mode = data
                    .get(SECURITY)
                    .and_then(|s| s.get("key-mgmt"))
                    .and_then(Variant::get)
                    .unwrap_or_default();
                Some((ssid, mode, path))
            })
            .collect()
    }

    fn scan(&self) -> Result<Vec<Network>> {
        let devices = self
            .call(ROOT, NM, "GetDevices", None)?
            .child_value(0)
            .get::<Vec<ObjectPath>>()
            .ok_or(UNAVAILABLE)?;
        let device = devices
            .into_iter()
            .find(|path| {
                self.get::<u32>(path, DEVICE, "DeviceType") == Ok(2)
                    && self.get::<bool>(path, DEVICE, "Managed") == Ok(true)
            })
            .ok_or("No managed Wi-Fi adapter found.")?;
        if !self.get::<bool>(ROOT, NM, "WirelessEnabled")? {
            return Err("Wi-Fi is off. Enable Wi-Fi on your device, then refresh.");
        }
        let last = self.get::<i64>(&device, WIRELESS, "LastScan").ok();
        if self
            .call(
                &device,
                WIRELESS,
                "RequestScan",
                Some((Fields::new(),).to_variant()),
            )
            .is_ok()
        {
            for _ in 0..16 {
                thread::sleep(Duration::from_millis(250));
                if self.get::<i64>(&device, WIRELESS, "LastScan").ok() != last {
                    break;
                }
            }
        }
        let active: ObjectPath = self.get(&device, WIRELESS, "ActiveAccessPoint")?;
        let paths: Vec<ObjectPath> = self.get(&device, WIRELESS, "AccessPoints")?;
        let saved = self.saved(&device);
        let mut networks = Vec::new();
        for ap in paths {
            let Ok(reply) = self.call(
                &ap,
                "org.freedesktop.DBus.Properties",
                "GetAll",
                Some((AP,).to_variant()),
            ) else {
                continue;
            };
            let Some(data) = reply.child_value(0).get::<Fields>() else {
                continue;
            };
            let Some(ssid) = data
                .get("Ssid")
                .and_then(Variant::get::<Vec<u8>>)
                .filter(|s| !s.is_empty() && s.len() <= 32)
            else {
                continue;
            };
            let flags = |name| data.get(name).and_then(Variant::get::<u32>);
            let (Some(f), Some(w), Some(r)) = (flags("Flags"), flags("WpaFlags"), flags("RsnFlags")) else {
                continue;
            };
            let security = security(f, w, r);
            let profile = saved
                .iter()
                .find(|(name, mode, _)| {
                    name == &ssid
                        && match security {
                            Security::Open => mode.is_empty(),
                            Security::Personal(_) => {
                                (mode == "wpa-psk" && (w | r) & 0x100 != 0)
                                    || (mode == "sae" && r & 0x400 != 0)
                            }
                            Security::Unsupported => false,
                        }
                })
                .map(|(_, _, path)| path.clone());
            let network = Network {
                ssid,
                device: device.clone(),
                active: ap == active,
                ap,
                profile,
                security,
                strength: data
                    .get("Strength")
                    .and_then(Variant::get::<u8>)
                    .unwrap_or_default()
                    .min(100),
            };
            if !network.name().trim().is_empty() {
                networks.push(network);
            }
        }
        networks.sort_by_key(|n| (!n.active, !n.saved(), 100 - n.strength));
        let mut seen = std::collections::HashSet::new();
        networks.retain(|n| seen.insert((n.ssid.clone(), n.security)));
        Ok(networks)
    }

    fn join(&self, network: Network, password: Option<Secret>) -> Result<Reply> {
        let (profile, active) = if let Some(path) = &network.profile {
            let args = (path, &network.device, &network.ap).to_variant();
            (
                None,
                self.call(ROOT, NM, "ActivateConnection", Some(args))?
                    .child_value(0),
            )
        } else {
            // Save only after activation. Never send credentials in argv or write a password file.
            let settings = network.settings(password.as_ref())?;
            let options = Fields::from([("persist".into(), "memory".to_variant())]);
            let args = (settings, &network.device, &network.ap, options).to_variant();
            let paths = self.call(ROOT, NM, "AddAndActivateConnection2", Some(args))?;
            (paths.child_value(0).get::<ObjectPath>(), paths.child_value(1))
        };
        drop(password);
        let path = active.get::<ObjectPath>().ok_or(FAILED)?;
        for _ in 0..90 {
            match self.get::<u32>(&path, ACTIVE, "State") {
                Ok(2) => {
                    let message = if profile.is_some_and(|p| self.call(&p, PROFILE, "Save", None).is_err()) {
                        "Connected for this session. Could not save this network."
                    } else {
                        "Connected"
                    };
                    return Ok(Reply::Connected(network.ap, message));
                }
                Ok(1) => thread::sleep(Duration::from_millis(350)),
                _ => break,
            }
        }
        if let Some(p) = profile {
            let _ = self.call(&p, PROFILE, "Delete", None);
        }
        Err(FAILED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::{updates::password::Keyboard, Keysym, Layout};

    fn password(len: usize) -> Secret {
        let mut keyboard = Keyboard::default();
        for _ in 0..len {
            keyboard.press(Keysym::a, false, Layout { height: 1800. });
        }
        keyboard.into_secret()
    }

    #[test]
    fn security_and_profile_are_explicit_and_user_scoped() {
        assert_eq!(security(0, 0, 0), Security::Open);
        assert_eq!(security(1, 0, 0), Security::Unsupported);
        assert_eq!(security(1, 0, 0x200), Security::Unsupported);
        assert_eq!(security(1, 0x100, 0), Security::Personal("wpa-psk"));
        assert_eq!(security(1, 0, 0x400), Security::Personal("sae"));
        let n = Network::preview("Network\n\u{202e}name", 98, false);
        assert_eq!(n.name(), "Networkname");
        assert!(n.settings(None).is_err());
        assert!(n.settings(Some(&password(7))).is_err());
        let settings = n.settings(Some(&password(8))).unwrap();
        assert_eq!(settings.to_variant().type_().as_str(), "a{sa{sv}}");
        assert_eq!(settings[WIFI]["ssid"].get::<Vec<u8>>(), Some(n.ssid));
        assert_eq!(
            settings["connection"]["permissions"]
                .get::<Vec<String>>()
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    #[ignore = "requires tests/wifi.py on a private bus"]
    fn simulated_network_manager() {
        let address = std::env::var("PS5_WC_WIFI_TEST_ADDRESS").expect("private test bus");
        let bus = DBusConnection::for_address_sync(
            &address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            Cancellable::NONE,
        )
        .unwrap();
        let nm = Manager(bus);
        assert_eq!(nm.get::<String>(ROOT, NM, "Version").unwrap(), "ps5-wc-test");
        let networks = nm.scan().unwrap();
        assert_eq!(networks.len(), 3);
        assert!(networks[0].active && networks[0].saved());
        assert_eq!(networks[1].strength, 87);
        assert!(matches!(
            nm.join(networks[0].clone(), None),
            Ok(Reply::Connected(..))
        ));
        assert!(matches!(
            nm.join(networks[1].clone(), Some(password(10))),
            Ok(Reply::Connected(..))
        ));
        assert!(nm.join(networks[2].clone(), None).is_err());
    }
}
