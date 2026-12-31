"""Unprivileged setup worker. Invoked with python3 -I -u by the AppImage."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import pwd
import shlex
import shutil
import subprocess
import sys
import tempfile
import termios

HERE = Path(__file__).resolve().parent
HOME = Path.home()
BASE = HOME / ".local/share/larpstation"
URL = "https://github.com/beastzy/LarpStation.git"
SESSIONS = [Path("/usr/share/wayland-sessions"), Path("/usr/local/share/wayland-sessions")]
APPS = {"steam": ("Steam", "com.valvesoftware.Steam"),
        "spotify": ("Spotify", "com.spotify.Client"),
        "red": ("Red", "com.ktechpit.red")}
FAMILIES = {"apt": {"debian", "ubuntu", "linuxmint", "pop"},
            "pacman": {"arch", "manjaro", "cachyos", "endeavouros"},
            "dnf": {"fedora", "nobara"}}


def distro():
    info = {}
    for line in Path("/etc/os-release").read_text().splitlines():
        k, sep, v = line.partition("=")
        if sep:
            info[k] = v.strip('"')
    for key in (info.get("ID", ""), *info.get("ID_LIKE", "").split()):
        for manager, names in FAMILIES.items():
            if key in names:
                return info.get("PRETTY_NAME", key), manager
    return info.get("PRETTY_NAME", "Linux"), None


def registered():
    for directory in SESSIONS:
        for entry in sorted(directory.glob("*.desktop")):
            try:
                lines = entry.read_text().splitlines()
            except (OSError, UnicodeError):
                continue
            if not any(line in ("Name=LarpStation", "Name=PS5-WC", "Name=PS5-WC Beta") for line in lines):
                continue
            for line in lines:
                if line.startswith("Exec=") and line.endswith(" --session-picker"):
                    return Path(line[5:-len(" --session-picker")].strip('"')).parent
    return None


def installed_app(name):
    ident = APPS[name][1]
    flatpak = shutil.which("flatpak")
    if flatpak:
        for scope in ("--user", "--system"):
            try:
                probe = subprocess.run([flatpak, "info", scope, ident], timeout=6,
                                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                if not probe.returncode:
                    return [flatpak, "run", scope, ident]
            except subprocess.TimeoutExpired:
                continue
    for path in (shutil.which(name), f"/usr/games/{name}", f"/snap/bin/{name}",
                 f"/var/lib/snapd/snap/bin/{name}"):
        if path and os.access(path, os.X_OK):
            if name != "red" or any((Path(p) / "applications/com.ktechpit.red.desktop").is_file()
                                    for p in (HOME / ".local/share", "/usr/share", "/usr/local/share")):
                return [path]
    return None


def native_profile():
    user = pwd.getpwuid(os.getuid()).pw_name
    return (Path("/var/lib/AccountsService/icons") / user).is_file() or (HOME / ".face").is_file()


def accounts_panel():
    if shutil.which("gnome-control-center"):
        panel = Path("/usr/share/applications/gnome-users-panel.desktop")
        if panel.is_file() and "Exec=gnome-control-center system users" in panel.read_text():
            return ["gnome-control-center", "system", "users"]
        return ["gnome-control-center", "users"]
    if shutil.which("systemsettings"):
        return ["systemsettings", "kcm_users"]
    return None


def main_compatible():
    # This Main snapshot uses libdisplay-info-sys 0.3, whose build script
    # rejects system libdisplay-info >= 0.4. Beta supports both generations.
    if shutil.which("pkg-config"):
        return subprocess.run(["pkg-config", "--atleast-version=0.4", "libdisplay-info"],
                              capture_output=True).returncode != 0
    return not any(Path(prefix, "libdisplay-info.so.4").exists()
                   for prefix in ("/usr/lib", "/usr/lib64", "/usr/lib/x86_64-linux-gnu"))


def scan():
    name, manager = distro()
    root = registered()
    print("system=" + name)
    print("manager=" + (manager or "manual"))
    print("space=" + str(shutil.disk_usage(HOME).free // (1024**3)))
    if root:
        print("existing=" + str(root))
        if (root / "data/system/larp-in.service").exists():
            print("beta=yes")
        elif (root / "state/update-source.json").is_file():
            try:
                if json.loads((root / "state/update-source.json").read_text()).get("ref") == "refs/heads/beta":
                    print("older=yes")
            except (ValueError, OSError):
                pass
    if not root and not main_compatible():
        print("beta_only=yes")
    if accounts_panel():
        print("accounts=yes")
    if Path("/etc/larp-in/owner").exists():
        print("login=yes")
    if native_profile() or (root and (root / "profile.png").exists()):
        print("profile=yes")
    for key in APPS:
        if installed_app(key):
            print(key + "=yes")


def run(*cmd, **kw):
    cmd = [str(x) for x in cmd]
    print("$ " + shlex.join(cmd), flush=True)
    subprocess.run(cmd, check=True, **kw)


def stage(percent, text):
    print(f"@step|{percent}|{text}", flush=True)


def install_package(manager, tool):
    commands = {"apt": ["env", "DEBIAN_FRONTEND=noninteractive", "apt-get", "install",
                        "-y", "--no-install-recommends"],
                "pacman": ["pacman", "-S", "--needed", "--noconfirm"],
                "dnf": ["dnf", "install", "-y"]}
    if not manager:
        raise RuntimeError(f"Install {tool} with your distribution's package manager and retry.")
    if manager == "apt":
        run("sudo", "-A", "apt-get", "update")
    run("sudo", "-A", *commands[manager], tool)


def unpack(channel, root):
    """Recreate a shallow tracking checkout. Omit tour media from the pack."""
    rev = (HERE / channel).read_text().strip()
    if root.exists() or root.is_symlink():
        marker = root / ".git/larpstation-setup"
        if marker.is_file() and marker.read_text() == rev and (
            (root / ".git/HEAD").read_text().strip() == f"ref: refs/heads/{channel}"
        ):
            print("Resuming setup in the original directory.")
            return
        raise RuntimeError(f"An existing folder is in the way. Kept {root} unchanged.")
    root.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=root.parent, prefix=".setup-") as staging:
        tmp = Path(staging) / "checkout"

        def git(*args, **kw):
            run("git", "-C", tmp, *args, **kw)

        run("git", "init", "-q", "-b", channel, tmp)
        git("remote", "add", "-t", channel, "origin", URL)
        git("config", "remote.origin.promisor", "true")
        git("config", "remote.origin.partialclonefilter", "blob:none")
        (tmp / ".git/shallow").write_text(rev + "\n")
        # The installer already has the exact Home track. Store it once in
        # the AppImage and add the missing Git blob before checkout.
        git("hash-object", "-w", "--no-filters", HERE / "ui/PS5_Home_Menu.mp3")
        with (HERE / "desktop.pack").open("rb") as pack:
            git("index-pack", "--stdin", "--promisor", stdin=pack)
        git("config", "core.sparseCheckout", "true")
        (tmp / ".git/info").mkdir(exist_ok=True)
        (tmp / ".git/info/sparse-checkout").write_text("/*\n!/docs/media/\n")
        git("update-ref", f"refs/remotes/origin/{channel}", rev)
        git("checkout", "-q", "-B", channel, "--track", f"origin/{channel}")
        if not (tmp / "install.sh").is_file():
            raise RuntimeError("The installation snapshot is incomplete.")
        (tmp / ".git/larpstation-setup").write_text(rev)
        tmp.rename(root)


def desktop(root, channel):
    if channel == "beta":
        # Use the bundled installer with prebuilt support alongside the exact
        # release checkout. Never edit a tracked file or install into the mount.
        with tempfile.NamedTemporaryFile(dir=root, prefix=".installer-", delete=False) as f:
            f.write((HERE / "install.sh").read_bytes())
            path = Path(f.name)
        try:
            run("sh", path, "--no-apps", "--no-sddm-theme", cwd=root,
                env=dict(os.environ, LARPSTATION_SETUP_BINARY=str(HERE / "larpstation")))
        finally:
            path.unlink(missing_ok=True)
    else:
        run(root / "install.sh", cwd=root)


def install_app(key, manager):
    label, app = APPS[key]
    if installed_app(key):
        print(f"Keeping your existing copy of {label}.")
        return
    if not shutil.which("flatpak"):
        install_package(manager, "flatpak")
    run("flatpak", "remote-add", "--user", "--if-not-exists", "flathub",
        "https://dl.flathub.org/repo/flathub.flatpakrepo")
    run("flatpak", "install", "--user", "--noninteractive", "-y", "flathub", app)
    if not installed_app(key):
        raise RuntimeError(f"Flatpak could not verify {label}.")


def setup(args):
    current = None if args.action == "plan" else registered()
    root = current or BASE / args.channel
    tasks = []
    system, manager = distro()
    print(f"System   {system}\nFolder   {root}")
    if not current:
        tasks.append(("Preparing LarpStation", "unpack"))
        tasks.append(("Installing the Wayland session", "desktop"))
    if args.avatar:
        tasks.append(("Saving your profile", "avatar"))
    if args.login:
        tasks.append(("Installing Larp-In", "login"))
    tasks.extend(("Installing " + APPS[k][0], k) for k in args.app)
    if args.action == "plan":
        print("Preview only. No files, packages or sessions will change.")
        for text, key in tasks:
            print("flatpak install --user flathub " + APPS[key][1] if key in APPS else text)
        if current:
            print("Keeping the registered LarpStation desktop.")
        return
    if bool(current) != args.existing:
        raise RuntimeError("The desktop changed since setup started. Reopen the installer.")
    if os.geteuid() == 0:
        raise RuntimeError("Start setup as your regular desktop user.")
    if (not current or args.login or (args.app and not shutil.which("flatpak"))) and not shutil.which("sudo"):
        raise RuntimeError("This installer requires sudo for system packages.")
    if not current and args.channel == "main" and not main_compatible():
        raise RuntimeError("Choose Beta for this version of libdisplay-info.")
    if args.login and args.channel != "beta":
        raise RuntimeError("Larp-In requires the beta channel.")
    if not current and any(c in str(root) for c in '%"\\\n$\x60'):
        raise RuntimeError("The install path contains unsupported characters.")
    if current and not current.is_relative_to(HOME) and (args.login or args.avatar):
        raise RuntimeError("Use the account that owns this installation.")
    for n, (title, key) in enumerate(tasks):
        stage(4 + 94 * n // len(tasks), title)
        if key == "unpack":
            if not shutil.which("git"):
                install_package(manager, "git")
            unpack(args.channel, root)
        elif key == "desktop":
            desktop(root, args.channel)
        elif key == "avatar":
            if native_profile() or (root / "profile.png").exists():
                print("Keeping your existing profile picture.")
            else:
                with (root / "profile.png").open("xb") as out:
                    out.write(args.avatar.read_bytes())
        elif key == "login":
            if not (root / "data/system/larp-in.service").exists():
                raise RuntimeError("Update LarpStation beta before adding Larp-In.")
            run(root / "install.sh", "--component", "larp-in", cwd=root)
        else:
            install_app(key, manager)
    stage(100, "Setup complete")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=("scan", "plan", "install", "open", "accounts"))
    parser.add_argument("--channel", choices=("beta", "main"), default="beta")
    parser.add_argument("--app", action="append", choices=APPS, default=[])
    parser.add_argument("--avatar", type=Path)
    parser.add_argument("--login", action="store_true")
    parser.add_argument("--existing", action="store_true")
    args = parser.parse_args()
    if args.action == "scan":
        scan()
        return
    if args.action in ("open", "accounts"):
        command = accounts_panel() if args.action == "accounts" else installed_app(args.app[0])
        if not command:
            raise RuntimeError("Application not found. Check the installation log.")
        subprocess.Popen(command, start_new_session=True, cwd=HOME, stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return
    if args.action == "install":
        # Share sudo's normal per-terminal ticket. Only the graphical
        # askpass program receives the password.
        os.setsid()
        master, slave = os.openpty()
        fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
        os.close(slave)
        os.environ.update(PS5_WC_UPDATE_SOCKET="gui", SUDO_ASKPASS=str(HERE / "askpass"),
                          GIT_TERMINAL_PROMPT="0")
        lock = HOME / ".local/share"
        lock.mkdir(parents=True, exist_ok=True)
        guard = (lock / ".larpstation-setup.lock").open("a")
        try:
            fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise RuntimeError("Another LarpStation installation is running.") from None
    setup(args)


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        sys.exit(f"Setup stopped. {error}")
