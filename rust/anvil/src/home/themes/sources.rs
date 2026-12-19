//! Resolve local files first. Search is a separate opt-in from direct HTTPS mappings.
use super::Options;
use crate::home::{field, steam_directory};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

pub(super) fn data() -> PathBuf {
    gio::glib::user_data_dir().join("ps5-wc/music")
}

fn key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn audio(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "ogg" | "opus" | "flac" | "wav" | "mp3" | "m4a" | "aac"
        )
    })
}

fn files(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten().take(4096) {
        if out.len() >= 5000 {
            return;
        }
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && depth > 0 {
            files(&entry.path(), depth - 1, out);
        } else if kind.is_file() && audio(&entry.path()) {
            out.push(entry.path());
        }
    }
}

fn music_dir() -> PathBuf {
    let home = gio::glib::home_dir();
    gio::glib::user_special_dir(gio::glib::UserDirectory::Music)
        .filter(|p| p != &home)
        .unwrap_or_else(|| home.join("Music"))
}

fn title_rank(path: &Path) -> u8 {
    let name = key(&path.file_stem().unwrap_or_default().to_string_lossy());
    if name.contains("maintheme") || name.contains("titlescreen") || name.contains("titletheme") {
        0
    } else if name.contains("mainmenu") || name.ends_with("theme") || name.ends_with("title") {
        1
    } else if name.starts_with("01") || name.starts_with("101") {
        2
    } else {
        3
    }
}

#[derive(Debug, Clone, Hash, Eq, PartialEq)]
pub(super) enum Source {
    File(PathBuf),
    Https(String),
    Search(String),
}

pub(super) struct Index {
    steam: Vec<PathBuf>,
    albums: HashMap<String, Vec<PathBuf>>,
    pub(super) data: PathBuf,
    urls: serde_json::Value,
}

impl Index {
    pub fn scan() -> Self {
        let mut steam = Vec::new();
        if let Some(base) = steam_directory() {
            if let Ok(vdf) = fs::read_to_string(base.join("steamapps/libraryfolders.vdf")) {
                steam.extend(
                    vdf.lines()
                        .filter_map(|line| field(line, "path"))
                        .map(PathBuf::from),
                );
            }
            steam.push(base);
        }
        steam.sort();
        steam.dedup();
        let data = data();
        let urls = fs::read(data.join("sources.json"))
            .ok()
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default();
        let mut index = Self {
            steam,
            data,
            urls,
            albums: HashMap::new(),
        };
        let roots = index
            .steam
            .iter()
            .map(|p| p.join("steamapps/music"))
            .chain([music_dir(), index.data.clone()])
            .collect::<Vec<_>>();
        for root in roots {
            for entry in fs::read_dir(root).into_iter().flatten().flatten() {
                if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let name = key(&entry.file_name().to_string_lossy());
                let album = [
                    "originalgamesoundtrack",
                    "originalsoundtrack",
                    "soundtrack",
                    "ost",
                ]
                .iter()
                .find_map(|suffix| name.strip_suffix(suffix))
                .unwrap_or(&name);
                if album != name {
                    index.albums.entry(name.clone()).or_default().push(entry.path());
                }
                index
                    .albums
                    .entry(album.to_owned())
                    .or_default()
                    .push(entry.path());
            }
        }
        index
    }

    pub fn browse(&self, id: &str, title: &str) -> Vec<PathBuf> {
        let mut paths = self.tracks(id, title);
        let recommended = paths.len();
        files(&music_dir(), 4, &mut paths);
        files(&self.data, 3, &mut paths);
        for dir in &self.steam {
            files(&dir.join("steamapps/music"), 4, &mut paths);
        }
        paths[recommended..].sort();
        let mut unique = std::collections::HashSet::new();
        paths.retain(|p| unique.insert(p.clone()));
        paths
    }

    fn tracks(&self, id: &str, title: &str) -> Vec<PathBuf> {
        let mut tracks = vec![];
        for album in self.albums.get(&key(title)).into_iter().flatten() {
            files(album, 3, &mut tracks);
        }
        files(&self.data.join("steam").join(id), 2, &mut tracks);
        for library in &self.steam {
            let base = library.join("steamapps");
            let Ok(manifest) = fs::read_to_string(base.join(format!("appmanifest_{id}.acf"))) else {
                continue;
            };
            let Some(name) = manifest.lines().find_map(|line| field(line, "installdir")) else {
                continue;
            };
            if !matches!(
                Path::new(&name).components().collect::<Vec<_>>().as_slice(),
                [std::path::Component::Normal(_)]
            ) {
                continue;
            }
            let game = base.join("common").join(name);
            for dir in fs::read_dir(&game).into_iter().flatten().flatten() {
                if !dir.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let folder = key(&dir.file_name().to_string_lossy());
                if folder == "music" || folder == "ost" || folder.ends_with("soundtrack") {
                    files(&dir.path(), 2, &mut tracks);
                }
            }
        }
        tracks.sort_by_cached_key(|p| (title_rank(p), p.clone()));
        tracks
    }

    pub fn resolve(&self, id: &str, title: &str, options: &Options) -> Option<Source> {
        if let Some(path) = options.choices.get(id) {
            return (!path.as_os_str().is_empty() && path.is_file()).then(|| Source::File(path.clone()));
        }
        // Explicit user imports take priority over heuristics, even with scanning disabled.
        for ext in ["ogg", "flac", "mp3", "wav", "opus", "m4a", "aac"] {
            let file = self.data.join(format!("steam/{id}.{ext}"));
            if file.is_file() {
                return Some(Source::File(file));
            }
        }
        if !options.discover {
            return None;
        }
        if let Some(path) = self.tracks(id, title).into_iter().find(|p| title_rank(p) < 3) {
            return Some(Source::File(path));
        }
        if !options.online {
            return None;
        }
        if let Some(url) = self.urls.get(id).and_then(serde_json::Value::as_str) {
            return url.starts_with("https://").then(|| Source::Https(url.to_owned()));
        }
        options.search.then(|| Source::Search(title.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefer_local_themes_and_require_opt_in_for_https() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../target/theme-match-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let dir = root.join("Example OST");
        fs::create_dir(&dir).unwrap();
        let cfg = root.join("options.json");
        let mut opts = Options::read(&cfg);
        let mut index = Index {
            steam: vec![],
            albums: HashMap::new(),
            data: root.clone(),
            urls: serde_json::json!({"42":"https://example.org/theme.ogg","43":"file:///tmp/a"}),
        };
        assert!(index.resolve("42", "Example", &opts).is_none());
        opts.online = true;
        assert!(matches!(
            index.resolve("42", "Example", &opts),
            Some(Source::Https(_))
        ));
        assert!(index.resolve("43", "Example", &opts).is_none());
        assert!(index.resolve("44", "Example", &opts).is_none());
        opts.search = true;
        assert!(matches!(
            index.resolve("44", "Example", &opts),
            Some(Source::Search(_))
        ));
        assert!(matches!(
            index.resolve("42", "Example", &opts),
            Some(Source::Https(_))
        ));
        assert!(index.resolve("43", "Example", &opts).is_none());
        index.albums.insert("example".into(), vec![dir.clone()]);
        fs::write(dir.join("01 Intro.mp3"), b"x").unwrap();
        let main = dir.join("03 Main Theme.flac");
        fs::write(&main, b"x").unwrap();
        assert_eq!(index.resolve("42", "Example", &opts), Some(Source::File(main)));
        fs::create_dir(root.join("steam")).unwrap();
        let direct = root.join("steam/42.ogg");
        fs::write(&direct, b"x").unwrap();
        opts.discover = false;
        assert_eq!(index.resolve("42", "Example", &opts), Some(Source::File(direct)));
        opts.choices.insert("42".into(), PathBuf::new());
        opts.write(&cfg).unwrap();
        assert!(index.resolve("42", "Example", &Options::read(&cfg)).is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
