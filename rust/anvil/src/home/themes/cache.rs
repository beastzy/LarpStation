//! Only derived previews live in this cache. Never modify source tracks.
use super::{
    mixer::{Clip, RATE, SECONDS},
    sources::Source,
};
use std::{
    fs::{self, File},
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::SystemTime,
};

pub(super) fn directory() -> PathBuf {
    gio::glib::user_cache_dir().join("ps5-wc/game-themes")
}

pub(super) fn entries(dir: &Path) -> Vec<(SystemTime, PathBuf, u64)> {
    let mut files = vec![];
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some((id, hash)) = name
            .to_str()
            .and_then(|n| n.strip_suffix(".ogg"))
            .and_then(|n| n.split_once('-'))
        else {
            continue;
        };
        if id.parse::<u64>().is_err() || hash.len() != 16 || u64::from_str_radix(hash, 16).is_err() {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                files.push((
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    entry.path(),
                    meta.len(),
                ));
            }
        }
    }
    files
}

pub(super) fn trim(dir: &Path, limit: u64) -> u64 {
    let mut files = entries(dir);
    files.sort();
    let mut bytes: u64 = files.iter().map(|f| f.2).sum();
    for (_, path, size) in files {
        if bytes <= limit {
            break;
        }
        if fs::remove_file(path).is_ok() {
            bytes -= size;
        }
    }
    bytes
}

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn temporary(dir: &Path, suffix: &str) -> Option<(Temporary, File)> {
    let path = dir.join(format!(
        ".{}-{}.{suffix}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?
            .as_nanos()
    ));
    let file = File::options()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&path)
        .ok()?;
    Some((Temporary(path), file))
}

fn destination(dir: &Path, id: &str, source: &Source) -> Option<PathBuf> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hash);
    if let Source::File(path) = source {
        let meta = path.metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        meta.len().hash(&mut hash);
        meta.modified().ok().hash(&mut hash);
    }
    Some(dir.join(format!("{id}-{:016x}.ogg", hash.finish())))
}

pub(super) fn cached(dir: &Path, id: &str, source: &Source) -> bool {
    destination(dir, id, source).is_some_and(|path| path.is_file())
}

#[cfg(test)]
pub(super) fn preview(dir: &Path, id: &str, source: &Source) -> Option<PathBuf> {
    prepare(dir, id, source, &|| true).ok()
}

pub(super) fn prepare(
    dir: &Path,
    id: &str,
    source: &Source,
    valid: &impl Fn() -> bool,
) -> Result<PathBuf, &'static str> {
    let path = destination(dir, id, source).ok_or("File unavailable")?;
    if path.is_file() {
        return Ok(path);
    }
    fs::create_dir_all(dir).map_err(|_| "Cache unavailable")?;
    let download = match source {
        Source::File(file) => return encode(dir, file, path).ok_or("Conversion failed"),
        Source::Search(title) => {
            let (tmp, file) = temporary(dir, "download").ok_or("Cache unavailable")?;
            super::search::fetch(title, file, valid)?;
            tmp
        }
        Source::Https(url) => download_url(dir, url).ok_or("Link unavailable")?,
    };
    if !valid() {
        return Err(super::search::CANCELLED);
    }
    encode(dir, &download.0, path).ok_or("Conversion failed")
}

fn download_url(dir: &Path, url: &str) -> Option<Temporary> {
    let (tmp, file) = temporary(dir, "download")?;

    let status = Command::new("curl")
        .args([
            "-q",
            "-fsS",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--location",
            "--max-redirs",
            "3",
            "--connect-timeout",
            "4",
            "--max-time",
            "18",
            "--max-filesize",
            "33554432",
            "--globoff",
            "--url",
        ])
        .arg(url)
        .stdout(file)
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }
    Some(tmp)
}

fn encode(dir: &Path, input: &Path, path: PathBuf) -> Option<PathBuf> {
    let (temp, output) = temporary(dir, "ogg")?;
    // No playlists, embedded video, external references, credentials or interactive prompts.
    let status = Command::new("timeout")
        .args([
            "-k",
            "2",
            "24",
            "nice",
            "-n",
            "15",
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "mp3,ogg,wav,flac,mov,aac,matroska,webm",
            "-t",
            "60",
            "-i",
        ])
        .arg(input)
        .args([
            "-map",
            "0:a:0",
            "-vn",
            "-sn",
            "-dn",
            "-map_metadata",
            "-1",
            "-t",
            "60",
            "-af",
            "loudnorm=I=-15:TP=-1.5:LRA=11",
            "-ac",
            "2",
            "-ar",
            "44100",
            "-c:a",
            "libvorbis",
            "-b:a",
            "128k",
            "-f",
            "ogg",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(Stdio::null())
        .status()
        .ok()?;
    if !status.success() || temp.0.metadata().ok()?.len() < 1024 {
        return None;
    }
    fs::rename(&temp.0, &path).ok()?;
    Some(path)
}

pub(super) fn decode(path: &Path) -> Option<Clip> {
    let samples = crate::home::audio::preview_samples(path, RATE, SECONDS)?;
    Clip::new(samples)
}
