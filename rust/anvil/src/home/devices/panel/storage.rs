//! Read-only snapshot. Steam owns its files, so use its per-library manifests
//! instead of traversing game payloads, save data or compatibility prefixes.
use super::{Item, Job, Report, Row};
use crate::home::{field, steam_directory, steamgrid};
use smithay::reexports::rustix::fs::statvfs;
use std::{
    collections::HashSet,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

fn bytes(value: u64) -> String {
    let mut n = value as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if n < 1024. || unit == "TiB" {
            return if unit == "B" {
                format!("{value} B")
            } else {
                format!("{n:.1} {unit}")
            };
        }
        n /= 1024.;
    }
    unreachable!()
}

fn disk(path: &Path, name: &str) -> Option<Row> {
    let v = statvfs(path).ok()?;
    let total = v.f_blocks.saturating_mul(v.f_frsize);
    if total == 0 {
        return None;
    }
    let free = v.f_bavail.saturating_mul(v.f_frsize);
    let mut row = Row::new(
        name,
        &format!("{} free of {}", bytes(free), bytes(total)),
        Item::Info,
    );
    row.bar = Some(1. - (free as f64 / total as f64).min(1.));
    Some(row)
}

fn library(path: &Path, job: &Job) -> Option<Row> {
    let mut games = vec![];
    let mut total = 0u64;
    for entry in fs::read_dir(path.join("steamapps")).ok()?.flatten() {
        if job.cancelled() {
            return None;
        }
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_prefix("appmanifest_"))
            .and_then(|s| s.strip_suffix(".acf"))
            .filter(|s| s.parse::<u32>().is_ok())
        else {
            continue;
        };
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(data) = fs::read_to_string(entry.path()) else {
            continue;
        };
        let size = data
            .lines()
            .find_map(|s| field(s, "SizeOnDisk"))
            .and_then(|n| n.parse::<u64>().ok())
            .unwrap_or_default();
        if size == 0 {
            continue;
        }
        total = total.saturating_add(size);
        let title = data
            .lines()
            .find_map(|s| field(s, "name"))
            .unwrap_or_else(|| format!("App {id}"));
        games.push((size, Row::new(&title, &bytes(size), Item::Info)));
    }
    if games.is_empty() {
        return None;
    }
    games.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    let title = format!("Steam   ·   {}", path.display());
    let detail = format!("{} installed   ·   {}   ›", games.len(), bytes(total));
    Some(Row::new(
        &title,
        &detail,
        Item::Library(games.into_iter().map(|(_, r)| r).collect()),
    ))
}

#[derive(Default)]
struct Usage {
    seen: HashSet<(u64, u64)>,
    incomplete: bool,
    replay: u64,
}

impl Usage {
    fn measure(&mut self, path: &Path, recordings: bool, job: &Job) -> u64 {
        let mut todo = vec![(path.to_owned(), false)];
        let mut size = 0u64;
        while let Some((dir, replay)) = todo.pop() {
            if job.cancelled() {
                break;
            }
            let items = match fs::read_dir(&dir) {
                Ok(items) => items,
                Err(e) => {
                    self.incomplete |= e.kind() != std::io::ErrorKind::NotFound;
                    continue;
                }
            };
            for item in items {
                if job.cancelled() {
                    return size;
                }
                let Ok(entry) = item else {
                    self.incomplete = true;
                    continue;
                };
                let Ok(meta) = entry.metadata() else {
                    self.incomplete = true;
                    continue;
                };
                if meta.is_dir() {
                    let ring = replay
                        || (recordings && entry.file_name().as_encoded_bytes().starts_with(b".replay-"));
                    todo.push((entry.path(), ring));
                } else if meta.is_file() && (meta.nlink() <= 1 || self.seen.insert((meta.dev(), meta.ino())))
                {
                    let allocated = meta.blocks().saturating_mul(512);
                    let counter = if replay { &mut self.replay } else { &mut size };
                    *counter = counter.saturating_add(allocated);
                }
            }
        }
        size
    }
}

pub(super) fn scan(root: &Path, job: &Job) -> Report {
    let mut list = vec![];
    let mut disks = HashSet::new();
    if let Some(r) = disk(root, "LarpStation drive") {
        list.push(r);
        if let Ok(meta) = root.metadata() {
            disks.insert(meta.dev());
        }
    }
    if let Some(steam) = steam_directory() {
        let mut paths = vec![steam.clone()];
        if let Ok(vdf) = fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")) {
            paths.extend(
                vdf.lines()
                    .filter_map(|l| field(l, "path"))
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute()),
            );
        }
        let mut seen = HashSet::new();
        for path in paths {
            if job.cancelled() {
                return Err("Cancelled");
            }
            let Ok(path) = path.canonicalize() else { continue };
            if !seen.insert(path.clone()) {
                continue;
            }
            if let Ok(meta) = path.metadata() {
                if disks.insert(meta.dev()) {
                    if let Some(row) = disk(&path, &format!("Drive   ·   {}", path.display())) {
                        list.push(row);
                    }
                }
            }
            if let Some(row) = library(&path, job) {
                list.push(row);
            }
        }
    }
    let mut usage = Usage::default();
    for (name, path, recordings) in [
        ("Screenshots", root.join("state/screenshots"), false),
        ("Recordings", root.join("state/recordings"), true),
        (
            "Game theme cache",
            gio::glib::user_cache_dir().join("ps5-wc/game-themes"),
            false,
        ),
        ("Artwork cache", steamgrid::cache(), false),
        ("Rust build output", root.join("rust/target"), false),
    ] {
        let size = usage.measure(&path, recordings, job);
        list.push(Row::new(name, &bytes(size), Item::Info));
        if recordings {
            list.push(Row::new("Replay buffer", &bytes(usage.replay), Item::Info));
        }
    }
    let note = if usage.incomplete {
        "Some files could not be read. Sizes are estimates."
    } else {
        "Read only   ·   Select a Steam library to browse installed titles."
    };
    Ok((list, note.into()))
}

pub(super) fn preview() -> Vec<Row> {
    let mut drive = Row::new("LarpStation drive", "160.0 GiB free of 512.0 GiB", Item::Info);
    drive.bar = Some(0.6875);
    vec![
        drive,
        Row::new(
            "Steam   ·   Main library",
            "8 installed   ·   184.0 GiB   ›",
            Item::Info,
        ),
        Row::new("Screenshots", "124.6 MiB", Item::Info),
        Row::new("Recordings", "3.8 GiB", Item::Info),
        Row::new("Replay buffer", "0 B", Item::Info),
        Row::new("Game theme cache", "12.2 MiB", Item::Info),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::symlink, sync::Arc};
    #[test]
    fn storage_skips_links_separates_replay_and_sorts_manifests() {
        let root = std::env::temp_dir().join(format!("wc-storage-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let job = Job {
            stop: Arc::default(),
            send: smithay::reexports::calloop::channel::channel().0,
        };
        let captures = root.join("captures");
        fs::create_dir_all(captures.join(".replay-1")).unwrap();
        let f = captures.join("video.mp4");
        fs::write(&f, [1u8; 8192]).unwrap();
        fs::hard_link(&f, captures.join("copy")).unwrap();
        symlink(&root, captures.join("loop")).unwrap();
        let replay = captures.join(".replay-1/part.mkv");
        fs::write(&replay, [2u8; 4096]).unwrap();
        let mut usage = Usage::default();
        assert_eq!(
            usage.measure(&captures, true, &job),
            f.metadata().unwrap().blocks() * 512
        );
        assert_eq!(usage.replay, replay.metadata().unwrap().blocks() * 512);
        assert!(!usage.incomplete);
        fs::create_dir(root.join("steamapps")).unwrap();
        for n in [1, 3, 2] {
            fs::write(
                root.join(format!("steamapps/appmanifest_{n}.acf")),
                format!("\"name\" \"Game {n}\"\n\"SizeOnDisk\" \"{n}\""),
            )
            .unwrap();
        }
        let row = library(&root, &job).unwrap();
        assert!(row.detail.contains("6 B"));
        let Item::Library(games) = row.item else { panic!() };
        assert_eq!(games[0].name, "Game 3");
        assert!(disk(&root, "disk").unwrap().bar.is_some());
        fs::remove_dir_all(&root).unwrap();
    }
}
