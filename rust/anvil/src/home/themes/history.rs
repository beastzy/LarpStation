//! A YouTube lookup belongs to a Steam AppID, not to a particular title or
//! cache entry. Keep receipts outside the disposable audio cache.
use super::{cache, sources::Source, Game};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(super) struct History {
    root: PathBuf,
    cache: PathBuf,
}

#[derive(Debug, PartialEq)]
pub(super) enum Lookup {
    New,
    Missing,
    Ready(PathBuf),
}

impl History {
    pub fn new(settings: &Path, cache: &Path) -> Self {
        Self {
            root: settings.with_file_name("game-theme-history"),
            cache: cache.to_owned(),
        }
    }

    fn receipt(&self, id: &str) -> Option<PathBuf> {
        (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then(|| self.root.join(id))
    }

    pub fn lookup(&self, id: &str) -> Lookup {
        let Some(receipt) = self.receipt(id) else {
            return Lookup::Missing;
        };
        let name = match fs::read_to_string(receipt) {
            Ok(name) => name,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Lookup::New,
            Err(_) => return Lookup::Missing,
        };
        // A receipt must never redirect the decoder outside this game's cache.
        if name.len() != 16 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Lookup::Missing;
        }
        let path = self.cache.join(format!("{id}-{name}.ogg"));
        if path.is_file() {
            Lookup::Ready(path)
        } else {
            Lookup::Missing
        }
    }

    // Claim before starting the provider, even across two compositor processes.
    // A miss or interrupted lookup needs an explicit Rescan Music to retry.
    pub fn claim(&self, id: &str, source: &Source) -> io::Result<()> {
        let receipt = self.receipt(id).ok_or(io::ErrorKind::InvalidInput)?;
        let hash = cache::fingerprint(source).ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(&self.root)?;
        fs::File::options()
            .write(true)
            .create_new(true)
            .open(receipt)?
            .write_all(format!("{hash:016x}").as_bytes())
    }

    pub fn retry_missing(&self, games: &[Game]) {
        for (id, _) in games {
            if self.lookup(id) == Lookup::Missing {
                if let Some(path) = self.receipt(id) {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }

    // Previous library-wide versions left no record of unsuccessful searches.
    // Adopt that library once so upgrading doesn't send old titles again.
    pub fn initialize(&self, previous_games: &[Game]) {
        if self.root.exists() || fs::create_dir_all(&self.root).is_err() {
            return;
        }
        for (id, title) in previous_games {
            let _ = self.claim(id, &Source::Search(title.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adoption_rename_eviction_and_manual_retry_are_keyed_by_app_id() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../target/theme-history-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let settings = root.join("game-themes.json");
        let first = History::new(&settings, &root);
        let old = vec![("42".into(), "Demo".into()), ("43".into(), "Missing".into())];
        let source = Source::Search("Demo".into());
        let preview = cache::destination(&root, "42", &source).unwrap();
        fs::write(&preview, b"fixture").unwrap();
        first.initialize(&old);
        let next = History::new(&settings, &root);
        let games = vec![
            ("42".into(), "Changed title".into()),
            ("43".into(), "Missing".into()),
            ("44".into(), "New".into()),
        ];
        next.initialize(&games);
        assert_eq!(next.lookup("42"), Lookup::Ready(preview.clone()));
        assert_eq!(next.lookup("43"), Lookup::Missing);
        assert_eq!(next.lookup("44"), Lookup::New);
        assert!(next.claim("../bad", &source).is_err());
        next.claim("44", &source).unwrap();
        assert_eq!(
            first.claim("44", &source).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        next.retry_missing(&games);
        assert_eq!(first.lookup("42"), Lookup::Ready(preview));
        assert_eq!(first.lookup("43"), Lookup::New);
        assert_eq!(first.lookup("44"), Lookup::New);
        cache::trim(&root, 0);
        assert_eq!(first.lookup("42"), Lookup::Missing);
        fs::remove_dir_all(root).unwrap();
    }
}
