//! Launch an installed desktop entry in this compositor's session.
use std::{path::Path, process::Command, time::Duration};

use gio::{
    glib::{KeyFile, KeyFileFlags},
    prelude::*,
    AppLaunchContext, DesktopAppInfo,
};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::{state::Backend, window::Identity, AnvilState};

const DESKTOP: &str = "Desktop Entry";
pub(crate) const RED_DESKTOP: &str = "com.ktechpit.red.desktop";

pub(crate) struct RedWindow;

#[derive(Debug)]
pub(crate) struct MediaWindow {
    pub(crate) socket: std::path::PathBuf,
}
impl MediaWindow {
    pub(crate) fn pause(&self, paused: bool) {
        let socket = self.socket.clone();
        std::thread::spawn(move || {
            use std::io::Write;
            if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(socket) {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
                let _ = writeln!(
                    stream,
                    "{{\"command\":[\"set_property\",\"pause\",{paused}]}}"
                );
            }
        });
    }
}

impl<B: Backend> AnvilState<B> {
    pub(crate) fn open_console_app(&mut self, id: &str) -> Result<(), String> {
        let app = DesktopAppInfo::new(id).ok_or_else(|| format!("{id} is no longer installed."))?;
        let launch = launch_entry(&app, &self.home.root)?;
        let context = AppLaunchContext::new();
        context.unsetenv("WAYLAND_SOCKET");
        context.unsetenv("DESKTOP_STARTUP_ID");
        context.unsetenv("XDG_ACTIVATION_TOKEN");
        context.unsetenv("DISPLAY");
        if let Some(socket) = &self.socket_name {
            context.setenv("WAYLAND_DISPLAY", socket);
        }
        #[cfg(feature = "xwayland")]
        if let Some(display) = self.xdisplay {
            context.setenv("DISPLAY", format!(":{display}"));
        }

        // Apply theme preferences to these child processes only.
        context.setenv("GTK_THEME", "Adwaita:dark");
        context.setenv("ADW_DEBUG_COLOR_SCHEME", "prefer-dark");
        context.setenv("QT_QPA_PLATFORMTHEME", "xdgdesktopportal");

        if id == RED_DESKTOP {
            // Frame generation is for games. Red's Qt startup log showed this
            // implicit layer failing to load during GPU initialization.
            context.setenv("DISABLE_LSFGVK", "1");
        }

        let steam = matches!(id, "steam.desktop" | "com.valvesoftware.Steam.desktop" | "steam_steam.desktop");
        let wm_class = app.startup_wm_class();
        if steam {
            launch
                .launch(&[], Some(&context))
                .map_err(|error| error.to_string())?;
            self.steam_ui_requested = true;
        }
        let existing = self
            .space
            .elements()
            .rev()
            .find(|window| {
                window.wl_surface().is_some_and(|surface| {
                    if !crate::input_handler::has_buffer(&surface) {
                        return false;
                    }
                    let identity = Identity::read(window, &surface, &self.display_handle);
                    identity.matches_desktop(id, wm_class.as_deref()) || (steam && identity.is_steam_ui())
                })
            })
            .cloned();

        if let Some(window) = existing {
            self.home.hide();
            if window.is_normal_toplevel() {
                self.fullscreen_window(&window, None);
            }
            self.focus_game_or_app(window);
            return Ok(());
        }

        if !steam {
            launch
                .launch(&[], Some(&context))
                .map_err(|error| error.to_string())?;
            self.steam_ui_requested = false;
        }

        self.home.app_launch_generation = self.home.app_launch_generation.wrapping_add(1);
        let generation = self.home.app_launch_generation;
        let id = id.to_owned();
        if let Err(error) = self.handle.insert_source(Timer::from_duration(Duration::from_secs(5)), move |_, _, state| {
            if state.home.app_launch_generation == generation {
                state.home.promote_app(&id);
            }
            TimeoutAction::Drop
        }) {
            tracing::warn!(%error, "Could not schedule app order update");
        }
        Ok(())
    }
}

// Flatpak removes the host XCURSOR_PATH and cannot see ~/.icons. Limit
// the read-only export to the bundled theme, with sandbox paths for fallback.
fn flatpak_cursor_options(root: &Path) -> Option<[String; 2]> {
    let icons = root.join("state/icons");
    if !icons.join("Bibata-Material-Noir-Light/cursors/default").is_file()
        || icons.canonicalize().ok()? != icons
    {
        return None;
    }
    let path = icons.to_str()?;
    if path.contains([':', '%', '\n', '\r']) {
        return None;
    }
    let fallback = "~/.icons:/app/share/icons:/usr/share/icons:/usr/share/pixmaps:\
                    /usr/share/runtime/share/icons:/run/host/user-share/icons:/run/host/share/icons";
    Some([
        format!("--filesystem={path}:ro"),
        format!("--env=XCURSOR_PATH={path}:{fallback}"),
    ])
}

// Background Steam, URI requests and the Music panel do not use DesktopAppInfo.
pub(crate) fn client_args(command: &mut Command, args: &[impl AsRef<str>], root: &Path) {
    let mut rest = args;
    if Path::new(command.get_program())
        .file_name()
        .is_some_and(|s| s == "flatpak")
        && args.first().is_some_and(|s| s.as_ref() == "run")
    {
        if let Some(options) = flatpak_cursor_options(root) {
            command.arg("run").args(options);
            rest = &args[1..];
        }
    }
    command.args(rest.iter().map(|arg| arg.as_ref()));
}

fn flatpak_exec(exec: &str, options: &[String; 2]) -> Option<String> {
    let (program, args) = exec.split_once(char::is_whitespace)?;
    if Path::new(program.trim_matches('"')).file_name()? != "flatpak" {
        return None;
    }
    let (subcommand, tail) = args.trim_start().split_once(char::is_whitespace)?;
    if subcommand != "run" {
        return None;
    }
    // Keep the original quoting, file-forwarding markers and desktop field codes.
    let [mount, path] = options.each_ref().map(|arg| gio::glib::shell_quote(arg));
    Some(format!(
        "{program} run {} {} {tail}",
        mount.to_str()?,
        path.to_str()?
    ))
}

fn launch_entry(app: &DesktopAppInfo, root: &Path) -> Result<DesktopAppInfo, String> {
    let action = app.list_actions().into_iter().find(|action| {
        let name: String = action
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|ch| ch.to_ascii_lowercase())
            .collect();
        matches!(name.as_str(), "tvmode" | "fullscreen" | "bigpicture" | "kiosk")
    });
    let flatpak = app.has_key("X-Flatpak") || app.executable().file_name().is_some_and(|s| s == "flatpak");
    if !flatpak && action.is_none() && !app.boolean("DBusActivatable") {
        return Ok(app.clone());
    }

    let path = app.filename().ok_or("Desktop entry has no file.")?;
    let file = KeyFile::new();
    file.load_from_file(path, KeyFileFlags::NONE)
        .map_err(|error| error.to_string())?;
    // The Exec path inherits our display and theme even when the entry
    // also offers D-Bus activation through the login session.
    file.set_boolean(DESKTOP, "DBusActivatable", false);
    if let Some(action) = action {
        let exec = file
            .value(&format!("Desktop Action {action}"), "Exec")
            .map_err(|error| error.to_string())?;
        file.set_value(DESKTOP, "Exec", &exec);
    }
    if flatpak {
        if let (Some(options), Ok(exec)) = (flatpak_cursor_options(root), file.string(DESKTOP, "Exec")) {
            if let Some(updated) = flatpak_exec(&exec, &options) {
                file.set_string(DESKTOP, "Exec", &updated);
            }
        }
    }
    DesktopAppInfo::from_keyfile(&file).ok_or_else(|| "Desktop entry has no usable command.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatpak_cursor_preserves_forwarding_and_background_arguments() {
        let dir = std::env::temp_dir().join(format!("LarpStation player's cursor-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let cursors = root.join("state/icons/Bibata-Material-Noir-Light/cursors");
        assert!(flatpak_cursor_options(&root).is_none());
        std::fs::create_dir_all(&cursors).unwrap();
        std::fs::write(cursors.join("default"), b"fixture").unwrap();

        let options = flatpak_cursor_options(&root).unwrap();
        let exec = "/usr/bin/flatpak run --file-forwarding example.Player --tv @@u %U @@";
        let updated = flatpak_exec(exec, &options).unwrap();
        let tokens = gio::glib::shell_parse_argv(updated).unwrap();
        assert_eq!(
            tokens[2],
            format!("--filesystem={}/state/icons:ro", root.display()).as_str()
        );
        assert!(tokens[3].to_str().unwrap().starts_with("--env=XCURSOR_PATH="));
        assert_eq!(
            &tokens[4..],
            &["--file-forwarding", "example.Player", "--tv", "@@u", "%U", "@@"]
        );
        assert!(flatpak_exec("flatpak info app", &options).is_none());
        assert!(flatpak_exec("other run app", &options).is_none());

        let mut command = Command::new("flatpak");
        client_args(&mut command, &["run", "example.Music", "--minimized"], &root);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["run", &options[0], &options[1], "example.Music", "--minimized"]
        );
        let mut native = Command::new("steam");
        client_args(&mut native, &["-silent"], &root);
        assert_eq!(native.get_args().collect::<Vec<_>>(), ["-silent"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
