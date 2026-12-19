//! Opt-in title lookup. No cookies, user configuration or shell interpolation.
use serde_json::Value;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(super) const CANCELLED: &str = "Cancelled";
const MISSING: &str = "Install yt-dlp";
const UNAVAILABLE: &str = "Search failed";
const LIMIT: u64 = 32 * 1024 * 1024;

fn words(title: &str) -> String {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn game_title(title: &str) -> String {
    let title = words(title);
    let mut title = title.as_str();
    for suffix in [
        " playtest",
        " demo",
        " deluxe edition",
        " definitive edition",
        " remastered",
        " game of the year edition",
        " part i",
        " part 1",
    ] {
        title = title.strip_suffix(suffix).unwrap_or(title);
    }
    title.to_string()
}

fn candidate(game: &str, item: &Value) -> Option<(u32, String)> {
    let id = item["id"].as_str()?;
    if id.len() != 11
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        || !matches!(item["duration"].as_f64()?, 30.0..=599.99)
        || !matches!(
            item.get("live_status").and_then(Value::as_str),
            None | Some("not_live")
        )
    {
        return None;
    }
    let title = words(item["title"].as_str()?);
    let contains = |term: &str| title.split_whitespace().any(|s| s == term);
    if game.is_empty() || !game.split_whitespace().all(contains) {
        return None;
    }
    if [
        "cover",
        "remix",
        "extended",
        "loop",
        "hours",
        "hour",
        "gameplay",
        "tutorial",
        "reaction",
        "walkthrough",
        "trailer",
        "slowed",
        "sped",
        "karaoke",
        "medley",
        "review",
        "commentary",
        "arrangement",
        "reverb",
        "concert",
        "boss",
        "battle",
        "compilation",
        "lyrics",
        "ai",
    ]
    .into_iter()
    .any(|w| contains(w) && !game.split_whitespace().any(|s| s == w))
    {
        return None;
    }
    let mut score = if title.contains("main theme") {
        60
    } else if [
        "title screen",
        "title theme",
        "main menu",
        "menu music",
        "opening theme",
    ]
    .iter()
    .any(|s| title.contains(s))
    {
        45
    } else if contains("theme") && (contains("ost") || contains("soundtrack")) {
        30
    } else {
        return None;
    };
    if game == title {
        return None;
    }
    if contains("ost") || contains("soundtrack") {
        score += 10;
    }
    if contains("official") {
        score += 6;
    }
    let channel = item["channel"].as_str().unwrap_or("").to_lowercase();
    if channel.ends_with("vevo") {
        score += 20;
    }
    if channel.ends_with(" - topic") {
        score += 4;
    }
    Some((score, id.to_owned()))
}

fn executable() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .filter(|p| p.is_absolute())
        .chain([gio::glib::home_dir().join(".local/bin")])
        .map(|p| p.join("yt-dlp"))
        .find(|p| p.is_file())
}

fn run(
    command: &mut Command,
    file: &mut File,
    seconds: u64,
    valid: &impl Fn() -> bool,
) -> Result<(), &'static str> {
    if !valid() {
        return Err(CANCELLED);
    }
    file.set_len(0).map_err(|_| UNAVAILABLE)?;
    file.rewind().map_err(|_| UNAVAILABLE)?;
    let output = file.try_clone().map_err(|_| UNAVAILABLE)?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| MISSING)?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let cancelled = !valid();
        let size = file.metadata().map(|m| m.len()).unwrap_or(u64::MAX);
        if cancelled || Instant::now() >= deadline || size > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancelled { CANCELLED } else { UNAVAILABLE });
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() && file.metadata().is_ok_and(|m| (1..=LIMIT).contains(&m.len())) {
                    Ok(())
                } else {
                    Err(UNAVAILABLE)
                }
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(80)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(UNAVAILABLE);
            }
        }
    }
}

pub(super) fn fetch(title: &str, mut output: File, valid: &impl Fn() -> bool) -> Result<(), &'static str> {
    let program = executable().ok_or(MISSING)?;
    let game = game_title(title);
    if game.is_empty() || game.len() > 220 {
        return Err("No matching theme");
    }
    let base = || {
        let mut command = Command::new(&program);
        command.args([
            "--ignore-config",
            "--no-cache-dir",
            "--no-progress",
            "--no-warnings",
            "--no-playlist",
            "--retries",
            "0",
            "--extractor-retries",
            "0",
            "--fragment-retries",
            "0",
            "--socket-timeout",
            "5",
        ]);
        command
    };
    let mut query = base();
    query
        .args([
            "--flat-playlist",
            "--skip-download",
            "--print",
            "%(.{id,title,duration,channel,live_status})j",
        ])
        .arg(format!("ytsearch10:{game} main theme OST"));
    run(&mut query, &mut output, 12, valid)?;
    output.seek(SeekFrom::Start(0)).map_err(|_| UNAVAILABLE)?;
    let mut data = String::new();
    (&mut output)
        .take(128 * 1024)
        .read_to_string(&mut data)
        .map_err(|_| UNAVAILABLE)?;
    let mut choices: Vec<_> = data
        .lines()
        .filter_map(|line| candidate(&game, &serde_json::from_str(line).ok()?))
        .collect();
    choices.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    if choices.is_empty() {
        return Err("No matching theme");
    }
    for (_, id) in choices.into_iter().take(2) {
        let mut media = base();
        media
            .args([
                "--quiet",
                "--no-part",
                "--max-filesize",
                "32M",
                "--match-filter",
                "duration >= 30 & duration < 600 & !is_live",
                "--format",
                "bestaudio[protocol=https][ext=m4a]/bestaudio[protocol=https][ext=webm]",
                "--output",
                "-",
            ])
            .arg(format!("https://www.youtube.com/watch?v={id}"));
        match run(&mut media, &mut output, 18, valid) {
            Ok(()) => return Ok(()),
            Err(UNAVAILABLE) => continue,
            Err(reason) => return Err(reason),
        }
    }
    Err("Audio unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn ranking_requires_the_game_and_theme_and_rejects_unrelated_media() {
        let game = game_title("Example™: Legend II Playtest");
        let score = |title: &str, duration: u64| {
            candidate(
                &game,
                &json!({"id":"a_bCDef-012","title":title,"duration":duration}),
            )
            .map(|c| c.0)
        };
        let official = score("Example Legend II (Main Theme) | Official Soundtrack", 122).unwrap();
        assert!(official > score("Example Legend II - Title Screen Music", 85).unwrap());
        for invalid in [
            "Example Legend II Main Theme (Cover)",
            "Example Legend II Trailer",
            "Example Legend Main Theme",
            "Legend II main theme",
            "Example Legend II Gameplay",
            "Example Legend II: Main Theme Remix",
        ] {
            assert_eq!(score(invalid, 110), None);
        }
        assert_eq!(score("Example Legend II Main Theme", 600), None);
        assert_eq!(score("Example Legend II Main Theme", 15), None);
        assert_eq!(game_title("The Last of Us™ Part I"), "the last of us");
    }
}
