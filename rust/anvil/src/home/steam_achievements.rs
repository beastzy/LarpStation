//! Read Steam's local achievement cache for the selected account.
use std::{collections::BTreeMap, fs::File, io::Read, os::unix::fs::MetadataExt, path::Path, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct GameProgress {
    pub unlocked: Option<usize>,
    pub total: Option<usize>,
}

impl GameProgress {
    pub(super) fn percent(self) -> Option<usize> {
        let (earned, total) = self.unlocked.zip(self.total)?;
        if total == 0 || earned > total { return None; }
        if earned == total { return Some(100); }
        Some(((earned as f64 / total as f64 * 100.).round() as usize).min(99))
    }
}

#[test]
fn incomplete_achievement_sets_never_read_as_complete() {
    let percent = |earned, total| GameProgress { unlocked: Some(earned), total: Some(total) }.percent();
    assert_eq!(percent(0, 0), None);
    assert_eq!(percent(0, 56), Some(0));
    assert_eq!(percent(7, 56), Some(13));
    assert_eq!(percent(199, 200), Some(99));
    assert_eq!(percent(200, 200), Some(100));
    assert_eq!(percent(201, 200), None);
    assert_eq!(GameProgress::default().percent(), None);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Achievement {
    pub key: String,
    pub title: String,
    pub description: String,
    pub earned: Option<bool>,
    pub timestamp: Option<u64>,
}

pub(super) type Details = BTreeMap<u32, Arc<[Achievement]>>;

type Fields<'a> = Vec<(&'a str, Value<'a>)>;

enum Value<'a> {
    Object(Fields<'a>),
    Number(u64),
    Text(&'a str),
    Other,
}

fn field<'tree, 'data>(fields: &'tree Fields<'data>, key: &str) -> Option<&'tree Value<'data>> {
    fields
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, value)| value)
}

fn object<'tree, 'data>(fields: &'tree Fields<'data>, key: &str) -> Option<&'tree Fields<'data>> {
    match field(fields, key)? {
        Value::Object(children) => Some(children),
        _ => None,
    }
}

fn number(fields: &Fields<'_>, key: &str) -> Option<u64> {
    match field(fields, key)? {
        Value::Number(number) => Some(*number),
        _ => None,
    }
}

fn take<'a>(input: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (value, remaining) = input.split_at_checked(length)?;
    *input = remaining;
    Some(value)
}

fn nul_string<'a>(input: &mut &'a [u8]) -> Option<&'a str> {
    let end = input.iter().position(|&byte| byte == 0)?;
    let (string, remaining) = input.split_at(end);
    *input = remaining.get(1..)?;
    Some(std::str::from_utf8(string).unwrap_or_default())
}

// Binary KeyValues records carry a one-byte type followed by a NUL-terminated
// key. Unknown or truncated records are rejected without affecting other games.
fn fields<'a>(input: &mut &'a [u8], depth: usize) -> Option<Fields<'a>> {
    if depth == 0 {
        return None;
    }
    let mut output = Vec::new();
    loop {
        let (&kind, remaining) = input.split_first()?;
        *input = remaining;
        if matches!(kind, 8 | 11) {
            return Some(output);
        }
        let key = nul_string(input)?;
        let value = match kind {
            0 => Value::Object(fields(input, depth - 1)?),
            1 => Value::Text(nul_string(input)?),
            2 => Value::Number(u64::from(u32::from_le_bytes(take(input, 4)?.try_into().ok()?))),
            7 | 10 => Value::Number(u64::from_le_bytes(take(input, 8)?.try_into().ok()?)),
            3 | 4 | 6 => {
                take(input, 4)?;
                Value::Other
            }
            _ => return None,
        };
        output.push((key, value));
    }
}

fn read_cache(path: &Path) -> Option<Vec<u8>> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    ((bytes.len() as u64) <= LIMIT).then_some(bytes)
}

fn bit_mask(entries: &Fields<'_>, include: impl Fn(&Value<'_>) -> bool) -> u32 {
    entries.iter().fold(0, |mask, (key, value)| {
        if !include(value) {
            return mask;
        }
        key.parse::<u32>()
            .ok()
            .and_then(|bit| 1u32.checked_shl(bit))
            .map_or(mask, |bit| mask | bit)
    })
}

fn timed_unlocks(stat: &Fields<'_>) -> Option<u32> {
    object(stat, "AchievementTimes").map(|times| {
        bit_mask(
            times,
            |value| matches!(value, Value::Number(timestamp) if *timestamp > 0),
        )
    })
}

fn text<'a>(obj: &Fields<'a>, key: &str) -> Option<&'a str> {
    match field(obj, key)? {
        Value::Text(s) if !s.trim().is_empty() => Some(s.trim()),
        Value::Object(locales) => text(locales, "english"),
        _ => None,
    }
}

fn achievement(
    bit: &Fields<'_>,
    stat_id: &str,
    index: u32,
    earned: Option<bool>,
    timestamp: Option<u64>,
) -> Achievement {
    let display = object(bit, "display").unwrap_or(bit);
    let hidden = earned != Some(true)
        && [bit, display]
            .iter()
            .any(|fields| number(fields, "hidden").unwrap_or(0) != 0 || text(fields, "hidden") == Some("1"));
    let key = text(bit, "name")
        .filter(|name| name.len() <= 256 && !name.chars().any(char::is_control))
        .map(str::to_owned)
        .unwrap_or_else(|| format!("#{stat_id}.{index}"));
    let (title, description) = if hidden {
        (
            "Hidden achievement",
            "Details will appear when you unlock this achievement.",
        )
    } else {
        (
            text(display, "name").unwrap_or("Steam achievement"),
            text(display, "desc").unwrap_or_default(),
        )
    };
    // Keep line counts bounded even for multi-paragraph publisher descriptions.
    let single_line = |value: &str, limit| {
        value
            .chars()
            .take(limit)
            .map(|c| if c.is_whitespace() { ' ' } else { c })
            .collect::<String>()
    };
    Achievement {
        key,
        title: single_line(title, 128),
        description: single_line(description, 512),
        earned,
        timestamp: timestamp.filter(|&t| earned == Some(true) && t > 0),
    }
}

fn game_progress(
    app: u32,
    schema: Option<&[u8]>,
    cached: Option<&[u8]>,
    details: &mut Vec<Achievement>,
) -> Option<GameProgress> {
    let schema = schema.and_then(|mut bytes| fields(&mut bytes, 32));
    let app_key = app.to_string();
    let stats = schema
        .as_ref()
        .and_then(|schema| object(schema, &app_key))
        .and_then(|app| object(app, "stats"));
    let cached = cached.and_then(|mut bytes| fields(&mut bytes, 32));
    let cache = cached.as_ref().and_then(|cached| object(cached, "cache"));

    if let Some(stats) = stats {
        let mut total = 0;
        let mut unlocked = 0;
        for (id, value) in stats {
            let Value::Object(stat) = value else { continue };
            let Some(bits) = object(stat, "bits") else {
                continue;
            };
            let declared = bit_mask(bits, |value| matches!(value, Value::Object(_)));
            total += declared.count_ones() as usize;
            let player = cache.and_then(|cache| object(cache, id));
            let flags = player
                .and_then(|stat| {
                    number(stat, "data")
                        .map(|flags| flags as u32)
                        .or_else(|| timed_unlocks(stat))
                })
                .unwrap_or_default();
            unlocked += (declared & flags).count_ones() as usize;
            if id.len() > 64 || id.chars().any(char::is_control) {
                continue;
            }
            let times = player.and_then(|stat| object(stat, "AchievementTimes"));
            let mut pending = declared;
            for (key, bit) in bits {
                let Value::Object(bit) = bit else { continue };
                let Some(index) = key.parse::<u32>().ok().filter(|&i| i < 32) else {
                    continue;
                };
                let mask = 1u32 << index;
                if pending & mask == 0 {
                    continue;
                }
                pending &= !mask;
                let earned = cache.map(|_| flags & mask != 0);
                details.push(achievement(
                    bit,
                    id,
                    index,
                    earned,
                    times.and_then(|t| number(t, key)),
                ));
            }
        }
        return Some(GameProgress {
            unlocked: (total == 0 || cache.is_some()).then_some(unlocked),
            total: Some(total),
        });
    }

    // Without a schema, Steam can still identify achievement bits through
    // its unlock timestamps. Ordinary numeric stats are never counted.
    let mut unlocked = None;
    for (_, value) in cache? {
        let Value::Object(stat) = value else { continue };
        if let Some(bits) = timed_unlocks(stat) {
            let current = number(stat, "data").map_or(bits, |flags| bits & flags as u32);
            *unlocked.get_or_insert(0) += current.count_ones() as usize;
        }
    }
    unlocked.map(|unlocked| GameProgress {
        unlocked: Some(unlocked),
        total: None,
    })
}

// Reuse immutable display data between polls. Never send the binary cache to the renderer.
#[derive(Default, PartialEq, Eq)]
struct StatsFiles {
    schema: Option<FileStamp>,
    player: Option<FileStamp>,
}

#[derive(PartialEq, Eq)]
pub(super) struct FileStamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl From<std::fs::Metadata> for FileStamp {
    fn from(meta: std::fs::Metadata) -> Self {
        Self {
            device: meta.dev(),
            inode: meta.ino(),
            size: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        }
    }
}

#[derive(Default)]
pub(super) struct AchievementCache {
    pub details: Details,
    account: Option<u32>,
    games: BTreeMap<u32, (StatsFiles, Option<GameProgress>)>,
}

impl AchievementCache {
    // During gameplay, avoid walking the whole library until a player file changes.
    pub(super) fn player_changed(&self, steam: &Path, app: u32) -> bool {
        let Some(account) = self.account else { return false };
        let path = steam.join(format!("appcache/stats/UserGameStats_{account}_{app}.bin"));
        let stamp = std::fs::metadata(path).ok().map(FileStamp::from);
        self.games.get(&app).and_then(|(files, _)| files.player.as_ref()) != stamp.as_ref()
    }

    pub(super) fn read(&mut self, steam: &Path, account: u32) -> BTreeMap<u32, GameProgress> {
        if self.account != Some(account) {
            self.account = Some(account);
            self.games.clear();
            self.details.clear();
        }
        let dir = steam.join("appcache/stats");
        let prefix = format!("UserGameStats_{account}_");
        let mut files = BTreeMap::<u32, StatsFiles>::new();
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let filename = entry.file_name();
            let Some(name) = filename.to_str().and_then(|s| s.strip_suffix(".bin")) else {
                continue;
            };
            let (id, schema) = if let Some(id) = name.strip_prefix("UserGameStatsSchema_") {
                (id, true)
            } else if let Some(id) = name.strip_prefix(&prefix) {
                (id, false)
            } else {
                continue;
            };
            let Ok(app) = id.parse::<u32>() else { continue };
            let Ok(meta) = std::fs::metadata(entry.path()) else {
                continue;
            };
            let stamp = FileStamp::from(meta);
            let pair = files.entry(app).or_default();
            if schema {
                pair.schema = Some(stamp)
            } else {
                pair.player = Some(stamp)
            }
        }
        self.games.retain(|id, _| files.contains_key(id));
        self.details.retain(|id, _| files.contains_key(id));
        let mut results = BTreeMap::new();
        for (app, pair) in files {
            let progress = if let Some((_, progress)) = self.games.get(&app).filter(|(old, _)| *old == pair) {
                *progress
            } else {
                let schema = pair
                    .schema
                    .as_ref()
                    .and_then(|_| read_cache(&dir.join(format!("UserGameStatsSchema_{app}.bin"))));
                let player = pair
                    .player
                    .as_ref()
                    .and_then(|_| read_cache(&dir.join(format!("{prefix}{app}.bin"))));
                let mut details = Vec::new();
                let progress = game_progress(app, schema.as_deref(), player.as_deref(), &mut details);
                if details.is_empty() {
                    self.details.remove(&app);
                } else {
                    self.details.insert(app, details.into());
                }
                // Retry a file that disappeared or could not be read during this poll.
                if pair.schema.is_some() == schema.is_some() && pair.player.is_some() == player.is_some() {
                    self.games.insert(app, (pair, progress));
                } else {
                    self.games.remove(&app);
                }
                progress
            };
            if let Some(progress) = progress {
                if progress.unlocked.zip(progress.total).is_some_and(|(earned, total)| earned > total) {
                    self.details.remove(&app);
                    continue;
                }
                results.insert(app, progress);
            }
        }
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_details_stay_secret_until_earned() {
        let bit = vec![
            ("name", Value::Text("SECRET")),
            (
                "display",
                Value::Object(vec![
                    ("name", Value::Text("Spoiler")),
                    ("desc", Value::Text("Secret task")),
                    ("hidden", Value::Number(1)),
                ]),
            ),
        ];
        for earned in [None, Some(false)] {
            let item = achievement(&bit, "1", 0, earned, None);
            assert_eq!(item.title, "Hidden achievement");
            assert!(!item.description.contains("Secret task"));
            assert_eq!(item.key, "SECRET");
        }
        let item = achievement(&bit, "1", 0, Some(true), None);
        assert_eq!(item.title, "Spoiler");
        assert_eq!(item.description, "Secret task");
    }

    #[test]
    fn counts_each_game_and_excludes_stale_unlocks_and_other_accounts() {
        let steam = std::env::temp_dir().join(format!(
            "ps5-wc-achievements-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let dir = steam.join("appcache/stats");
        std::fs::create_dir_all(&dir).unwrap();
        let schema = b"\x0042\0\x00stats\0\x001\0\x00bits\0\x000\0\x00display\0\x00name\0\x01english\0First Win\0\x08\x08\x08\x001\0\x08\x002\0\x08\x08\x08\x08\x08\x08";
        // Bits 0 and 1 are unlocked. Bit 1 has no timestamp, and the stale
        // timestamp for bit 2 must not count as an unlock.
        let stats = b"\x00cache\0\x001\0\x02data\0\x03\0\0\0\x00AchievementTimes\0\x020\0\x14\0\0\0\x022\0\x28\0\0\0\x08\x08\x08\x08";
        std::fs::write(dir.join("UserGameStatsSchema_42.bin"), schema).unwrap();
        std::fs::write(dir.join("UserGameStats_1_42.bin"), stats).unwrap();
        std::fs::write(dir.join("UserGameStats_2_99.bin"), stats).unwrap();
        std::fs::write(dir.join("UserGameStats_1_99.bin"), &stats[..12]).unwrap();

        let other_schema = [&b"\x0043"[..], &schema[3..]].concat();
        std::fs::write(dir.join("UserGameStatsSchema_43.bin"), other_schema).unwrap();
        std::fs::write(dir.join("UserGameStats_2_43.bin"), stats).unwrap();
        std::fs::write(dir.join("UserGameStats_1_44.bin"), stats).unwrap();

        let mut cache = AchievementCache::default();
        let first = cache.read(&steam, 1);
        assert_eq!(
            first,
            BTreeMap::from([
                (
                    42,
                    GameProgress {
                        unlocked: Some(2),
                        total: Some(3)
                    }
                ),
                (
                    43,
                    GameProgress {
                        unlocked: None,
                        total: Some(3)
                    }
                ),
                (
                    44,
                    GameProgress {
                        unlocked: Some(1),
                        total: None
                    }
                ),
            ])
        );
        let items = cache.details[&42].clone();
        assert_eq!(items[0].title, "First Win");
        assert_eq!(items[0].earned, Some(true));
        assert_eq!(items[0].timestamp, Some(20));
        assert_eq!(items[2].earned, Some(false));
        assert_eq!(items[2].timestamp, None);
        assert_eq!(cache.details[&43][0].earned, None);
        assert_eq!(cache.read(&steam, 1), first);
        assert!(Arc::ptr_eq(&items, &cache.details[&42]));
        assert!(!cache.player_changed(&steam, 42));
        assert!(!cache.player_changed(&steam, 43));
        let replacement = dir.join("replacement");
        let mut updated = stats.to_vec();
        let unlock_mask = updated.iter().position(|&byte| byte == 3).unwrap();
        updated[unlock_mask] = 0;
        std::fs::write(&replacement, updated).unwrap();
        std::fs::rename(replacement, dir.join("UserGameStats_1_42.bin")).unwrap();
        assert!(cache.player_changed(&steam, 42));
        assert_eq!(cache.read(&steam, 1)[&42].unlocked, Some(0));
        assert!(!cache.player_changed(&steam, 42));
        std::fs::remove_file(dir.join("UserGameStats_1_42.bin")).unwrap();
        assert_eq!(cache.read(&steam, 1)[&42].unlocked, None);
        assert_eq!(cache.read(&steam, 2)[&43].unlocked, Some(2));
        assert_eq!(cache.details[&42][0].earned, None);
        assert_eq!(cache.details[&43][0].earned, Some(true));
        assert!(!cache.read(&steam, 2).contains_key(&44));
        std::fs::remove_dir_all(steam).unwrap();
    }
}
