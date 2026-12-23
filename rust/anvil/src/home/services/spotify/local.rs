//! Best-effort playlist metadata for the Linux desktop client, which often
//! omits MPRIS Playlists. Never open the live DB with a database engine (it
//! would take Spotify's lock). Only retain names referenced by the root list.
//! No prefs, accounts, credentials, audio files, or network requests.
mod records;
use super::Playlist;
use std::{collections::HashMap, env, fs, path::PathBuf};

fn profile() -> Option<(PathBuf, String)> {
    let home = PathBuf::from(env::var_os("HOME")?);
    let cache = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".cache"));
    let mut profiles = [
        cache.join("spotify/Users"),
        home.join(".var/app/com.spotify.Client/cache/spotify/Users"),
        home.join("snap/spotify/common/.cache/spotify/Users"),
    ]
    .into_iter()
    .filter_map(|dir| fs::read_dir(dir).ok())
    .flatten()
    .flatten()
    .filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let user = name.strip_suffix("-user")?;
        let db = entry.path().join("primary.ldb");
        (db.is_dir() && !user.is_empty()).then(|| (db, user.to_owned()))
    });
    let first = profiles.next()?;
    // Never guess between different local accounts.
    profiles.next().is_none().then_some(first)
}

// Spotify stores a protobuf list of playlist URIs in the root entry. Read
// only the length-delimited fields used here, ignoring unknown fields.
fn fields(mut data: &[u8], number: u64) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || loop {
        let tag = records::varint(&mut data)?;
        match tag & 7 {
            0 => {
                records::varint(&mut data)?;
            }
            1 => data = data.get(8..)?,
            2 => {
                let bytes = records::bytes(&mut data)?;
                if tag >> 3 == number {
                    return Some(bytes);
                }
            }
            5 => data = data.get(4..)?,
            _ => return None,
        }
    })
}

#[derive(Default)]
struct Index {
    root: (u64, Vec<String>),
    titles: HashMap<String, (u64, String)>,
}

impl Index {
    fn entry(&mut self, root: &[u8], seq: u64, key: &[u8], value: &[u8]) {
        if let Some(mut k) = key.strip_prefix(b"!pl#slc#") {
            if records::bytes(&mut k) != Some(root) || k != b"#" || seq < self.root.0 {
                return;
            }
            let mut ids = Vec::new();
            for item in fields(value, 5).flat_map(|block| fields(block, 3)) {
                if let Some(uri) = fields(item, 1).next().and_then(|b| std::str::from_utf8(b).ok()) {
                    if super::valid_playlist_uri(uri) && ids.len() < 1000 {
                        ids.push(uri.to_owned());
                    }
                }
            }
            self.root = (seq, ids);
        } else if let Some(mut k) = key.strip_prefix(b"!pl#attr#") {
            let Some(uri) = records::bytes(&mut k).and_then(|b| std::str::from_utf8(b).ok()) else {
                return;
            };
            if k != b"#" || !super::valid_playlist_uri(uri) || self.titles.len() >= 20000 {
                return;
            }
            let latest = self.titles.entry(uri.to_owned()).or_default();
            if seq < latest.0 {
                return;
            }
            let title = fields(value, 1)
                .next()
                .and_then(|b| std::str::from_utf8(b).ok())
                .unwrap_or("")
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(160)
                .collect();
            *latest = (seq, title);
        }
    }

    fn playlists(mut self) -> Vec<Playlist> {
        self.root
            .1
            .into_iter()
            .filter_map(|path| {
                let (_, title) = self.titles.remove(&path)?;
                (!title.is_empty()).then_some(Playlist { path, title })
            })
            .collect()
    }
}

pub(super) fn read() -> Vec<Playlist> {
    let Some((dir, user)) = profile() else {
        return vec![];
    };
    let root = format!("spotify:user:{user}:rootlist");
    let mut index = Index::default();
    records::read(&dir, |seq, key, val| index.entry(root.as_bytes(), seq, key, val));
    index.playlists()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a local Spotify playlist saved on this device"]
    fn local_spotify_metadata() {
        let lists = read();
        eprintln!("{} named playlists in the local library", lists.len());
        assert!(!lists.is_empty());
        assert!(lists
            .iter()
            .all(|p| !p.title.is_empty() && super::super::valid_playlist_uri(&p.path)));
    }

    #[test]
    fn only_saved_playlists_in_latest_root_are_shown() {
        let mut idx = Index::default();
        let mut add = |seq, id: &str, name: &[u8]| {
            idx.entry(
                b"me",
                seq,
                format!("!pl#attr#'spotify:playlist:{id}#").as_bytes(),
                name,
            )
        };
        add(8, "1234567890123456789012", b"\x0a\x03Mix");
        add(2, "1234567890123456789012", b"\x0a\x03Old");
        add(4, "aaaaaaaaaaaaaaaaaaaaaa", b"\x0a\x04More");
        let root = b"\x2a\x2b\x1a\x29\x0a\x27spotify:playlist:1234567890123456789012";
        idx.entry(b"me", 9, b"!pl#slc#\x02me#", root);
        idx.entry(b"me", 6, b"!pl#slc#\x02me#", b"");
        idx.entry(b"me", 10, b"!pl#slc#\x03alt#", b"");
        let items = idx.playlists();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Mix");
    }
}
