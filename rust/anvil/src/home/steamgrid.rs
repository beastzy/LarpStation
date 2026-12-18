//! Optional, independent artwork provider. Only enabled by installing a
//! personal key. Steam's own files always have priority and are never edited.
use super::{Entry, GAME_LIMIT};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

pub(super) fn cache() -> PathBuf {
    gio::glib::user_cache_dir().join("ps5-wc/steamgriddb")
}

fn request(url: &str, key: Option<&str>) -> Option<Vec<u8>> {
    let mut command = Command::new("curl");
    command.args([
        "-q",
        "-fsS",
        "--proto",
        "=https",
        "--connect-timeout",
        "4",
        "--max-time",
        "12",
        "--max-filesize",
        if key.is_some() { "262144" } else { "8388608" },
        "--globoff",
        "--url",
        url,
    ]);
    // The bearer token must not appear in the process list or reach the CDN.
    if key.is_some() {
        command.args(["-H", "@-"]);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(token) = key {
        let _ = writeln!(child.stdin.take()?, "Authorization: Bearer {token}");
    }
    let output = child.wait_with_output().ok()?;
    output.status.success().then_some(output.stdout)
}

fn link(data: &serde_json::Value) -> Option<&str> {
    data.get("data")?.as_array()?.iter().find_map(|entry| {
        let url = entry.get("url")?.as_str()?;
        (url.starts_with("https://cdn2.steamgriddb.com/") || url.starts_with("https://cdn.steamgriddb.com/"))
            .then_some(url)
    })
}

fn fetch(id: &str, kind: &str, destination: &Path, key: &str) -> Option<()> {
    let filter = if kind == "grids" {
        "&dimensions=600x900"
    } else {
        ""
    };
    let url=format!("https://www.steamgriddb.com/api/v2/{kind}/steam/{id}?types=static&nsfw=false&humor=false&epilepsy=false&limit=5{filter}");
    let list: serde_json::Value = serde_json::from_slice(&request(&url, Some(key))?).ok()?;
    let bytes = request(link(&list)?, None)?;
    let reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .ok()?;
    let (w, h) = reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 12_000_000 {
        return None;
    }
    image::load_from_memory(&bytes).ok()?;
    fs::create_dir_all(destination.parent()?).ok()?;
    let tmp = destination.with_extension(format!("{}.part", std::process::id()));
    fs::write(&tmp, bytes).ok()?;
    fs::rename(tmp, destination).ok()
}

pub(super) fn install<B: crate::state::Backend + 'static>(state: &mut crate::AnvilState<B>) {
    let key_path = gio::glib::user_config_dir().join("ps5-wc/steamgriddb.key");
    let Ok(key) = fs::read_to_string(key_path) else {
        return;
    };
    let token = key.trim();
    if token.is_empty()
        || token.len() > 256
        || !token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
    {
        return;
    }
    let jobs = missing(&state.home.games);
    if jobs.is_empty() {
        return;
    }
    let (done, updates) = super::channel::<()>();
    if state
        .handle
        .insert_source(updates, |event, _, state| {
            if let super::Event::Msg(()) = event {
                if let Some(tx) = &state.home.game_catalog_requests {
                    let _ = tx.send(state.home.library.revision);
                }
            }
        })
        .is_err()
    {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("steamgrid-art".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(6));
            let mut changed = false;
            for (id, kind, path) in jobs {
                changed |= fetch(&id, kind, &path, key.trim()).is_some();
                std::thread::sleep(Duration::from_millis(750));
            }
            if changed {
                let _ = done.send(());
            }
        });
}

fn missing(games: &[Entry]) -> Vec<(String, &'static str, PathBuf)> {
    let mut jobs = Vec::new();
    let cache = cache();
    for entry in games.iter().take(GAME_LIMIT) {
        if entry.id.parse::<u32>().is_err() {
            continue;
        }
        for (kind, file, art) in [
            ("heroes", "library_hero.jpg", &entry.hero),
            ("grids", "library_capsule.jpg", &entry.image),
            ("logos", "logo.png", &entry.logo),
        ] {
            if art.as_ref().and_then(|p| p.file_name()).is_some_and(|s| {
                let name = s.to_string_lossy();
                name.ends_with(file) || (kind == "grids" && name.ends_with("library_600x900.jpg"))
            }) {
                continue;
            }
            let path = cache.join(&entry.id).join(file);
            if !path.exists() {
                jobs.push((entry.id.clone(), kind, path));
            }
        }
    }
    jobs
}

#[test]
fn only_use_known_art_hosts() {
    let data = serde_json::json!({"data":[{"url":"https://cdn2.steamgriddb.com.invalid/hero.png"},{"url":"https://cdn2.steamgriddb.com/hero.png"}]});
    assert_eq!(link(&data), Some("https://cdn2.steamgriddb.com/hero.png"));
}
