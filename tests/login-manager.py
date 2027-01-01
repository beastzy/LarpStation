#!/usr/bin/env python3
"""Exercise greeter selection without changing the login manager on the host."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

PROJECT = Path(__file__).resolve().parents[1]
HELPER = PROJECT / "data/system/ps5-wc-login-manager-beta"


class LoginManager(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.vendor = self.path("/usr/lib/systemd/system")
        self.vendor.mkdir(parents=True)
        self.alias = self.path("/etc/systemd/system/display-manager.service")
        self.alias.parent.mkdir(parents=True)
        self.profile = self.path("/etc/larp-in")
        self.profile.mkdir(parents=True)
        self.early = self.root / "early"
        self.early.mkdir()
        self.write("/usr/bin/sddm", "#!/bin/sh\nexit 1\n").chmod(0o755)
        self.write("/proc/cmdline", "")
        self.write("/etc/systemd/system/larp-in.service", "fixture")
        self.write("/usr/share/larp-in/themes/larp-in/Main.qml", "fixture")
        self.write("/etc/larp-in/conf.d/larp-in.conf", "fixture")
        self.original = self.write("/etc/sddm.conf", "[Theme]\nCurrent=Original\n")
        self.write("/usr/lib/systemd/system/sddm.service", "stock")
        self.generator = self.root / "generator"
        source = (PROJECT / "data/system/larp-in-generator").read_text()
        for prefix in ["/etc/", "/usr/", "/proc/"]:
            source = source.replace(prefix, str(self.root) + prefix)
        self.generator.write_text(source)
        ns = {"__name__": "fixture"}
        source = HELPER.read_text().replace('"/run/ps5-wc-login-manager-beta.lock"', repr(str(self.root / "lock")))
        exec(compile(source, str(HELPER), "exec"), ns)
        ns.update(ALIAS=self.alias, CHOICE=self.profile / "selected", VENDOR_DIRECTORIES=(self.vendor,))
        self.ns = ns

    def path(self, absolute):
        return self.root / absolute.lstrip("/")

    def write(self, absolute, contents):
        path = self.path(absolute)
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_text(contents)
        return path

    def generate(self):
        link = self.early / "display-manager.service"
        link.unlink(missing_ok=True)
        subprocess.run(["sh", self.generator, self.root, self.early, self.root], check=True)
        return link.resolve() if link.is_symlink() else self.alias.resolve()

    @patch("os.geteuid", return_value=0)
    def test_preserves_stock_sddm_and_recovers(self, _uid):
        stock = self.vendor / "sddm.service"
        self.alias.symlink_to(stock)
        choices, default = self.ns["configuration"]()
        self.assertEqual((choices, default), (["SDDM", "Larp-In"], "SDDM"))
        self.assertEqual(self.generate(), stock)
        self.ns["switch_as_root"]("Larp-In")
        self.assertEqual(self.generate(), self.alias.parent / "larp-in.service")
        self.write("/proc/cmdline", "quiet larp-in.disable=1")
        self.assertEqual(self.generate(), stock)
        self.write("/proc/cmdline", "")
        self.ns["switch_as_root"]("SDDM")
        self.assertEqual(self.generate(), stock)
        self.assertEqual(self.alias.readlink(), stock)
        self.assertEqual(self.original.read_text(), "[Theme]\nCurrent=Original\n")

    @patch("os.geteuid", return_value=0)
    def test_custom_default_and_missing_files(self, _uid):
        stock = self.write("/usr/lib/systemd/system/lightdm.service", "stock")
        self.alias.symlink_to(stock)
        self.assertEqual(self.ns["configuration"]()[0], ["Default", "SDDM", "Larp-In"])
        with self.assertRaises(ValueError):
            self.ns["switch_as_root"]("unknown")
        self.ns["switch_as_root"]("Larp-In")
        self.path("/usr/share/larp-in/themes/larp-in/Main.qml").unlink()
        self.assertEqual(self.generate(), stock)
        self.ns["switch_as_root"]("Default")
        self.assertFalse((self.profile / "selected").exists())

    def test_staged_install_and_uninstall(self):
        # A login manager must never register a desktop, even on fallback greeters.
        self.path("/etc/systemd/system/larp-in.service").unlink()
        self.alias.symlink_to(self.vendor / "sddm.service")
        script = PROJECT / "bin/ps5-wc-greeter-switch"
        ns = {"__name__": "fixture", "__file__": str(script)}
        exec(compile(script.read_text(), str(script), "exec"), ns)
        for key in ("HELPER", "UNIT_DIR", "OWNER", "PROFILE", "GENERATOR",
                    "EXTENSION_DIR", "DEBIAN_DCONF", "SYSTEM_DCONF"):
            ns[key] = self.path(str(ns[key]))
        ns.update(account_exists=lambda name: name == "sddm", migrate_theme=lambda *args: None)
        original_run = subprocess.run

        def run(command, **kwargs):
            if command[0] == HELPER:
                return subprocess.CompletedProcess(command, 0, "Default\nSDDM\nLarp-In\n", "")
            if command[0] == "sudo":
                if command[1] == "systemctl":
                    return subprocess.CompletedProcess(command, 0)
                self.assertIn(command[1], ("rm", "install"))
                for dest in command[4:] if command[1] == "rm" else command[-1:]:
                    self.assertTrue(Path(dest).is_relative_to(self.root), dest)
                return original_run(command[1:], **kwargs)
            self.fail(f"Unexpected installer command: {command}")

        with patch.object(subprocess, "run", side_effect=run):
            for action in ("install", "install", "uninstall"):
                with patch.object(sys, "argv", [str(script), action]):
                    ns["main"]()
                if action == "install":
                    self.assertEqual((self.profile / "managers").read_text().splitlines(),
                                     ["Default", "SDDM", "Larp-In"])
                    self.assertFalse(list(self.root.rglob("*.desktop")))
                    self.assertTrue(ns["GENERATOR"].is_file())
                    self.assertIn("BindReadOnlyPaths=", (ns["UNIT_DIR"] / "larp-in.service").read_text())
            self.assertFalse((self.profile / "managers").exists())
            self.assertFalse(ns["GENERATOR"].exists())
            self.assertEqual(self.alias.readlink(), self.vendor / "sddm.service")


if __name__ == "__main__":
    unittest.main()
