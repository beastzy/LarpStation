//! Spotify Web API. Runs only on the library worker. Never send a bearer
//! token to a URL returned in JSON or put credentials on a command line.
use super::{Page, Row, LIMIT};
use gio::glib::{base64_encode, Checksum, ChecksumType};
use rand::{rngs::OsRng, RngCore};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpListener,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(in crate::home) const REDIRECT: &str = "http://127.0.0.1:43821/callback";
const ENCODED: &str = "http%3A%2F%2F127.0.0.1%3A43821%2Fcallback";
const AUTH: &str = "Sign in to Spotify to browse your playlists.";
const NETWORK: &str = "Couldn’t reach Spotify. Check your connection and try again.";
const INVALID: &str = "Couldn’t read Spotify’s response. Try again.";
type Result<T> = std::result::Result<T, &'static str>;

fn url64(bytes: &[u8]) -> String {
    base64_encode(bytes)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

fn random() -> String {
    let mut bytes = [0; 32];
    OsRng.fill_bytes(&mut bytes);
    url64(&bytes)
}

fn challenge(verifier: &str) -> String {
    let mut hash = Checksum::new(ChecksumType::Sha256).unwrap();
    hash.update(verifier.as_bytes());
    url64(&hash.digest())
}

fn callback<'a>(line: &'a str, state: &str) -> Option<Result<&'a str>> {
    let query = line.strip_prefix("GET /callback?")?.split_once(" HTTP/")?.0;
    let mut code = None;
    let mut valid = false;
    for pair in query.split('&') {
        match pair.split_once('=') {
            Some(("state", value)) if value == state && !valid => valid = true,
            Some(("code", value)) if !value.is_empty() && code.is_none() => code = Some(value),
            Some(("state" | "code", _)) => return None,
            _ => (),
        }
    }
    valid.then_some(code.ok_or("Spotify sign-in cancelled."))
}

fn authorize(client: &str, open: impl FnOnce(String), cancelled: impl Fn() -> bool) -> Result<String> {
    let listener =
        TcpListener::bind("127.0.0.1:43821").map_err(|_| "Local port 43821 is busy. Try again.")?;
    listener.set_nonblocking(true).map_err(|_| NETWORK)?;
    let verifier = random();
    let state = random();
    let challenge = challenge(&verifier);
    open(format!("https://accounts.spotify.com/authorize?client_id={client}&response_type=code&redirect_uri={ENCODED}&scope=playlist-read-private%20playlist-read-collaborative%20user-modify-playback-state&code_challenge_method=S256&code_challenge={challenge}&state={state}"));
    let start = Instant::now();
    while !cancelled() && start.elapsed() < Duration::from_secs(180) {
        let (mut socket, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(80));
                continue;
            }
            Err(_) => return Err(NETWORK),
        };
        let deadline = Some(Duration::from_millis(700));
        if socket.set_read_timeout(deadline).is_err() || socket.set_write_timeout(deadline).is_err() {
            continue;
        }
        let mut buf = [0; 8192];
        let mut len = 0;
        let began = Instant::now();
        while !cancelled()
            && began.elapsed() < Duration::from_secs(2)
            && len < buf.len()
            && !buf[..len].windows(4).any(|w| w == b"\r\n\r\n")
        {
            match socket.read(&mut buf[len..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => len += n,
            }
        }
        let request = String::from_utf8_lossy(&buf[..len]);
        let Some(result) = request.lines().next().and_then(|l| callback(l, &state)) else {
            let _ = socket.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
            continue;
        };
        let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n<title>LarpStation</title><body style='background:#121212;color:white;font:24px sans-serif;text-align:center;padding:16vh'><h1>Return to Music</h1>You can close this tab and return to LarpStation.</body>");
        return Ok(format!("grant_type=authorization_code&code={}&redirect_uri={ENCODED}&client_id={client}&code_verifier={verifier}", result?));
    }
    Err("Sign-in timed out. Check your redirect URI and try again.")
}

fn run(mut cmd: Command, input: &str) -> Option<Vec<u8>> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let sent = child.stdin.take()?.write_all(input.as_bytes());
    let out = child.wait_with_output().ok()?;
    (sent.is_ok() && out.status.success()).then_some(out.stdout)
}

fn keyring(op: &str, client: &str, value: &str) -> Option<String> {
    let mut cmd = Command::new("timeout");
    cmd.args(["8s", "secret-tool", op]);
    if op == "store" {
        cmd.arg("--label=LarpStation Spotify");
    }
    cmd.args(["application", "larpstation-spotify", "client", client]);
    Some(String::from_utf8(run(cmd, value)?).ok()?.trim().to_string())
}

fn http(path: &str, token: &str, body: Option<&str>) -> Result<(u16, Value)> {
    let mut curl = Command::new("curl");
    curl.args([
        "-q",
        "-s",
        "--connect-timeout",
        "5",
        "--max-time",
        "15",
        "--max-filesize",
        "8388608",
        "-w",
        "\n%{http_code}",
    ]);
    let input = if path == "token" {
        curl.args(["--data-binary", "@-", "https://accounts.spotify.com/api/token"]);
        token.to_owned()
    } else {
        curl.args(["--header", "@-"]);
        if let Some(payload) = body {
            curl.args([
                "-X",
                "PUT",
                "-H",
                "Content-Type: application/json",
                "--data-binary",
                payload,
            ]);
        }
        curl.arg(format!("https://api.spotify.com/v1/{path}"));
        format!("Authorization: Bearer {token}\n")
    };
    let output = String::from_utf8(run(curl, &input).ok_or(NETWORK)?).map_err(|_| INVALID)?;
    let (data, status) = output.rsplit_once('\n').ok_or(INVALID)?;
    Ok((
        status.parse().map_err(|_| INVALID)?,
        serde_json::from_str(data).unwrap_or(Value::Null),
    ))
}

#[derive(Default)]
pub(super) struct Account {
    client: String,
    refresh: String,
    access: String,
    persisted: bool,
}

impl Account {
    pub fn disconnect(&mut self) -> Result<()> {
        let cleared = !self.persisted || keyring("clear", &self.client, "").is_some();
        if cleared {
            *self = Self::default();
            Ok(())
        } else {
            Err("Couldn’t remove the saved login. Unlock your keyring and retry.")
        }
    }

    pub fn connect(
        &mut self,
        client: &str,
        open: impl FnOnce(String),
        cancelled: impl Fn() -> bool,
    ) -> Result<()> {
        let form = authorize(client, open, &cancelled)?;
        if cancelled() {
            return Err(AUTH);
        }
        let mut next = Self {
            client: client.into(),
            ..Default::default()
        };
        next.exchange(&form, true)?;
        *self = next;
        Ok(())
    }

    fn exchange(&mut self, form: &str, initial: bool) -> Result<()> {
        let (code, v) = http("token", form, None)?;
        match code {
            200 => (),
            400 | 401 => return Err(AUTH),
            429 => return Err("Too many requests. Wait a little before trying again."),
            _ => return Err(NETWORK),
        }
        let token = v["access_token"]
            .as_str()
            .filter(|s| !s.is_empty() && !s.contains(['\r', '\n']))
            .ok_or(INVALID)?;
        if let Some(refresh) = v["refresh_token"].as_str().filter(|s| !s.is_empty()) {
            self.refresh = refresh.into();
            self.persisted = keyring("store", &self.client, refresh).is_some();
        } else if initial {
            return Err(INVALID);
        }
        self.access = token.into();
        Ok(())
    }

    pub fn saved(&self) -> bool {
        self.persisted
    }

    fn refresh(&mut self) -> Result<()> {
        let encoded = gio::glib::uri_escape_string(&self.refresh, None::<&str>, false);
        self.exchange(
            &format!(
                "grant_type=refresh_token&refresh_token={encoded}&client_id={}",
                self.client
            ),
            false,
        )
    }

    fn request(&mut self, client: &str, path: &str, body: Option<&str>) -> Result<Value> {
        if self.client != client || self.refresh.is_empty() {
            let refresh = keyring("lookup", client, "")
                .filter(|s| !s.is_empty())
                .ok_or(AUTH)?;
            *self = Self {
                client: client.into(),
                refresh,
                persisted: true,
                ..Default::default()
            };
        }
        if self.access.is_empty() {
            self.refresh()?;
        }
        let mut response = http(path, &self.access, body)?;
        if response.0 == 401 {
            self.refresh()?;
            response = http(path, &self.access, body)?;
        }
        match response {
            (200..=299, v) => Ok(v),
            (401, _) => Err(AUTH),
            (403, _) if body.is_some() => Err("Playback requires Spotify Premium and a supported device."),
            (403, _) => Err("Access denied. Check your Spotify app’s user access and permissions."),
            (404, _) if body.is_some() => Err("Open Spotify and start playback on a device first."),
            (404, _) => Err("Playlist unavailable. Refresh your library."),
            (429, _) => Err("Too many requests. Wait a little before trying again."),
            _ => Err("Spotify couldn’t complete that request. Try again."),
        }
    }

    pub fn load(&mut self, client: &str, id: &str, offset: usize) -> Result<Page> {
        let path = if id.is_empty() {
            "me/playlists".into()
        } else {
            format!("playlists/{id}/items")
        };
        let data = self.request(client, &format!("{path}?limit={LIMIT}&offset={offset}"), None)?;
        parse(&data, offset, !id.is_empty())
    }

    pub fn play(&mut self, client: &str, id: &str, pos: Option<usize>) -> Result<()> {
        let mut body = json!({"context_uri": format!("spotify:playlist:{id}")});
        if let Some(position) = pos {
            body["offset"] = json!({"position":position});
        }
        self.request(client, "me/player/play", Some(&body.to_string()))
            .map(|_| ())
    }
}

pub(super) fn needs_login(message: &str) -> bool {
    message == AUTH
}

fn parse(data: &Value, offset: usize, tracks: bool) -> Result<Page> {
    let items = data["items"].as_array().ok_or(INVALID)?;
    let total = data["total"].as_u64().ok_or(INVALID)? as usize;
    let mut rows = Vec::new();
    for (i, item) in items.iter().take(LIMIT).enumerate() {
        let position = offset + i;
        let (id, title, detail, extra) = if tracks {
            let song = item.get("item").unwrap_or(&item["track"]);
            if song["is_playable"] == false || song["is_local"] == true || item["is_local"] == true {
                continue;
            }
            let Some(name) = song["name"].as_str() else {
                continue;
            };
            let artists = song["artists"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let seconds = song["duration_ms"].as_u64().unwrap_or(0) / 1000;
            ("", name, artists, format!("{}:{:02}", seconds / 60, seconds % 60))
        } else {
            let Some(id) = item["id"]
                .as_str()
                .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric()))
            else {
                continue;
            };
            let count = item["items"]["total"]
                .as_u64()
                .or_else(|| item["tracks"]["total"].as_u64());
            (
                id,
                item["name"].as_str().unwrap_or("Untitled playlist"),
                item["owner"]["display_name"].as_str().unwrap_or("").into(),
                count.map(|n| format!("{n} tracks")).unwrap_or_default(),
            )
        };
        rows.push(Row {
            id: id.into(),
            title: title.replace('\0', ""),
            detail: detail.replace('\0', ""),
            extra,
            position,
        });
    }
    Ok(Page {
        rows,
        total,
        offset,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pkce_and_callback() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(
            callback("GET /callback?code=abc&state=yes HTTP/1.1", "yes"),
            Some(Ok("abc"))
        );
        assert!(callback("GET /callback?code=abc&state=no HTTP/1.1", "yes").is_none());
        assert!(
            callback("GET /callback?error=access_denied&state=yes HTTP/1.1", "yes")
                .unwrap()
                .is_err()
        );
    }
    #[test]
    fn respects_original_positions_and_both_playlist_formats() {
        let page=parse(&json!({"total":24,"items":[{"item":null},{"item":{"name":"A","duration_ms":122000,"artists":[{"name":"B"}]}},{"track":{"name":"C"}},{"item":{"name":"D","is_playable":false}}]}),20,true).unwrap();
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.rows[0].position, 21);
        assert_eq!(page.rows[0].extra, "2:02");
        assert_eq!(page.rows[1].position, 22);
        let lists=parse(&json!({"total":2,"items":[{"id":"abc","name":"Mix","items":{"total":42}},{"id":"../me","name":"skip"}]}),0,false).unwrap();
        assert_eq!(lists.rows.len(), 1);
        assert_eq!(lists.rows[0].extra, "42 tracks");
    }
}

#[test]
#[ignore = "run through tests/spotify-library.py with fake curl and keyring"]
fn spotify_loopback_login() {
    assert_eq!(std::env::var("LARPSTATION_SPOTIFY_FIXTURE").as_deref(), Ok("1"));
    let client = "a".repeat(32);
    let mut account = Account::default();
    account
        .connect(
            &client,
            |url| {
                let state = url.split_once("&state=").unwrap().1;
                assert!(url.contains("code_challenge_method=S256"));
                let mut browser = std::net::TcpStream::connect("127.0.0.1:43821").unwrap();
                write!(
                    browser,
                    "GET /callback?code=fixture&state={state} HTTP/1.1\r\nHost: 127.0.0.1:43821\r\n\r\n"
                )
                .unwrap();
            },
            || false,
        )
        .unwrap();
    assert!(account.saved());
    let lists = account.load(&client, "", 0).unwrap();
    assert_eq!(lists.rows[0].title, "Road trip");
    assert_eq!(account.refresh, "rotated");
    let mut account = Account::default();
    let tracks = account.load(&client, &lists.rows[0].id, 5).unwrap();
    assert_eq!(tracks.rows[0].position, 6);
    account
        .play(&client, "Mix", Some(tracks.rows[0].position))
        .unwrap();
    assert!(account.play(&client, "Mix", None).unwrap_err().contains("device"));
    account.disconnect().unwrap();
}
