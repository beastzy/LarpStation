"""Exercise game guard commands with fake process and audio endpoints only."""
import importlib.machinery
import importlib.util
import json
from pathlib import Path
import sys
import threading
from unittest.mock import Mock, patch

sys.dont_write_bytecode = True
path = Path(__file__).resolve().parents[1] / "bin" / "console-de-restore-game-audio"
loader = importlib.machinery.SourceFileLoader("guard", str(path))
guard = importlib.util.module_from_spec(importlib.util.spec_from_loader("guard", loader))
loader.exec_module(guard)


def test_commands():
    # The mode can change while a game is hidden. Command M must never stop it.
    game = guard.Game("42", "Fixture", 0)
    game.park, game.thaw, game.audio = Mock(), Mock(), Mock()
    with patch.object(guard, "game_processes", return_value=[(91, ("100", 1))]), \
            patch.object(guard.os, "read", side_effect=[b"M", b"R", b"P", b"M", b""]), \
            patch.object(guard.select, "select", return_value=([sys.stdin], [], [])):
        game.run()
    game.park.assert_called_once()
    assert game.thaw.call_count == 4  # M, R, M, EOF
    assert game.members == {91: "100"}


def test_mute_restore():
    game = guard.Game("42", "Fixture", 0)
    game.set_mode(b"M")
    streams = [
        {"index": i, "mute": muted, "properties": {"application.id": f"steam_app_{app}"}}
        for i, app, muted in [(0, 42, False), (1, 42, True), (2, 17, False)]
    ]
    writes = []
    muted, resumed = threading.Event(), threading.Event()

    def pactl(*args):
        if args == ("--format=json", "list", "sink-inputs"):
            return json.dumps(streams)
        command, index, value = args
        assert command == "set-sink-input-mute"
        writes.append((index, value))
        streams[int(index)]["mute"] = value == "1"
        (muted if value == "1" else resumed).set()

    with patch.object(guard, "pactl", pactl), patch.object(game.events, "watch", return_value=False):
        worker = threading.Thread(target=game.audio, daemon=True)
        worker.start()
        try:
            assert muted.wait(2), "expected mute"
            game.set_mode(b"R")
            assert resumed.wait(2), "expected restore"
        finally:
            with game.changed:
                game.finished = True
                game.events.notify()
            worker.join(2)
            game.events.close()
    assert not worker.is_alive()
    assert writes == [("0", "1"), ("0", "0")]
    assert [s["mute"] for s in streams] == [False, True, False]


if __name__ == "__main__":
    test_commands()
    test_mute_restore()
    print("Game session guard tests passed.")
