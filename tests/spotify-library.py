#!/usr/bin/env python3
"""Run the Rust loopback login against fake Spotify and keyring tools."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
from urllib.parse import parse_qs


def fake_keyring(args, data):
    saved = Path("test-keyring")
    assert args[-4:] == ["application", "larpstation-spotify", "client", "a" * 32]
    if args[0] == "lookup":
        print(saved.read_text())
    elif args[0] == "store":
        assert data in ("fixture+/=", "rotated")
        saved.write_text(data)
    else:
        assert args[0] == "clear"
        saved.unlink()


def fake_spotify(args, data):
    assert not any("fixture" in arg or "rotated" in arg for arg in args)
    url = args[-1]
    if url == "https://accounts.spotify.com/api/token":
        form = parse_qs(data)
        assert form["client_id"] == ["a" * 32]
        if form["grant_type"] == ["authorization_code"]:
            assert form["redirect_uri"] == ["http://127.0.0.1:43821/callback"]
            assert len(form["code_verifier"][0]) == 43
            assert form["code"] == ["fixture"]
            return 200, dict(access_token="fixture", refresh_token="fixture+/=")
        assert form["grant_type"] == ["refresh_token"]
        assert form["refresh_token"][0] in ("fixture+/=", "rotated")
        return 200, dict(access_token="fixture-new", refresh_token="rotated")
    if data == "Authorization: Bearer fixture\n":
        return 401, {}
    assert data == "Authorization: Bearer fixture-new\n"
    assert url.startswith("https://api.spotify.com/v1/")
    path = url.split("/v1/")[1]
    if path == "me/playlists?limit=5&offset=0":
        return 200, dict(total=1, items=[dict(id="Mix", name="Road trip")])
    if path == "playlists/Mix/items?limit=5&offset=5":
        return 200, dict(total=7, items=[None, dict(item=dict(name="Song"))])
    assert path == "me/player/play" and "PUT" in args
    body = json.loads(args[args.index("--data-binary") + 1])
    assert body["context_uri"] == "spotify:playlist:Mix"
    if "offset" not in body:
        return 404, {}
    assert body["offset"] == {"position": 6}
    return 204, None


if __name__ == "__main__":
    name = Path(sys.argv[0]).name
    if name == "curl":
        code, response = fake_spotify(sys.argv[1:], sys.stdin.read())
        print(json.dumps(response) if response else "")
        print(code, end="")
    elif name == "secret-tool":
        fake_keyring(sys.argv[1:], sys.stdin.read())
    else:
        binary = Path(sys.argv[1]).resolve()
        with tempfile.TemporaryDirectory() as tmp:
            for tool in ("curl", "secret-tool"):
                path = Path(tmp, tool)
                path.write_text(Path(__file__).read_text())
                path.chmod(0o700)
            env = dict(os.environ, PATH=tmp + ":/usr/bin:/bin", LARPSTATION_SPOTIFY_FIXTURE="1")
            subprocess.run([binary, "--ignored", "spotify_loopback_login"], cwd=tmp,
                           env=env, check=True, timeout=15)
            assert not Path(tmp, "test-keyring").exists()
