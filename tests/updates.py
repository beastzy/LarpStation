#!/usr/bin/env python3
"""Exercise update review against a local Git source. Never install or end a session."""
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

HELPER = Path(__file__).resolve().parents[1] / "bin/ps5-wc-updates"


class Updates(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        self.remote = root / "source"
        self.install = root / "install"
        self.remote.mkdir()
        self.git("init", "-b", "beta")
        self.git("config", "user.email", "test@example.invalid")
        self.git("config", "user.name", "Tester")
        self.git("config", "uploadpack.allowFilter", "true")
        self.base = self.commit("Already installed")
        self.git("clone", "--depth=1", self.remote.as_uri(), str(self.install))
        self.helper = self.install / "bin/ps5-wc-updates"
        self.helper.parent.mkdir()
        shutil.copy2(HELPER, self.helper)
        self.run_helper("configure")

    def git(self, *args, cwd=None):
        return subprocess.check_output(["git", *args], text=True, cwd=cwd or self.remote,
                                       stderr=subprocess.PIPE).strip()

    def commit(self, message):
        self.git("-c", "commit.gpgsign=false", "commit", "--allow-empty", "-m", message)
        return self.git("rev-parse", "HEAD")

    def run_helper(self, *args, answer="", check=True):
        return subprocess.run([self.helper, *args], input=answer, text=True, capture_output=True, check=check)

    def test_reviews_only_pending_commits_and_leaves_checkout_untouched(self):
        self.assertEqual(self.run_helper("check", "--review").stdout, "")
        self.commit("New keyboard layout\n\nDo not include the body")
        tip = self.commit("Add\tLog Out")
        self.assertEqual(self.run_helper("check", "--revision-only").stdout.strip(), tip)
        self.assertIn("update available", self.run_helper("check", "--quiet").stdout)
        (self.install / ".git/FETCH_HEAD").write_text("preserve")
        review = json.loads(self.run_helper("check", "--review").stdout)
        self.assertEqual(review, dict(branch="beta", revision=tip, truncated=False,
                                      changes=["Add Log Out", "New keyboard layout"]))
        self.assertEqual(self.git("rev-parse", "HEAD", cwd=self.install), self.base)
        self.assertEqual((self.install / ".git/FETCH_HEAD").read_text(), "preserve")
        self.assertEqual(self.git("rev-parse", "origin/beta", cwd=self.install), self.base)

    def test_cancel_and_stale_review_never_install(self):
        tip = self.commit("Review me")
        canceled = self.run_helper("apply", tip, "--interactive", answer="n\n")
        self.assertIn("Review me", canceled.stdout)
        self.commit("Another change")
        stale = self.run_helper("apply", tip, check=False)
        self.assertNotEqual(stale.returncode, 0)
        self.assertIn("changed", stale.stderr)
        self.assertEqual(self.git("rev-parse", "HEAD", cwd=self.install), self.base)

    def test_unrelated_history_does_not_offer_an_update(self):
        self.git("checkout", "--orphan", "replacement")
        self.commit("Unrelated revision")
        self.git("branch", "-f", "beta", "HEAD")
        result = self.run_helper("check", "--review", check=False)
        self.assertEqual(result.returncode, 3)
        self.assertEqual(result.stdout, "")
        self.assertIn("no longer on the update branch", result.stderr)

    def test_terminal_actions_are_explicit_and_session_scoped(self):
        finish = runpy.run_path(str(self.helper))["finish_interactive"]
        with patch.dict(os.environ, XDG_SESSION_ID="42"), patch("subprocess.run") as run:
            run.return_value.returncode = 0
            with patch("builtins.input", return_value=""):
                self.assertEqual(finish(0), 0)
                run.assert_not_called()
            with patch("builtins.input", return_value="l"):
                self.assertEqual(finish(0), 0)
                run.assert_called_once_with(["loginctl", "terminate-session", "--", "42"], check=False)
            with patch("builtins.input", return_value="r"):
                self.assertEqual(finish(0), 0)
                run.assert_called_with(["systemctl", "reboot"], check=False)


if __name__ == "__main__":
    unittest.main()
