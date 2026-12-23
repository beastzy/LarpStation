//! Resolve the active player on the audio worker. Never probe the system or
//! decode icons in a frame callback.
use super::{command, Media};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::home) struct Stream {
    pub index: u32,
    pub volume: u16,
    pub muted: bool,
    pub process: String,
    pub name: String,
    icon: String,
}

fn streams(json: &str) -> Vec<Stream> {
    let Ok(Value::Array(items)) = serde_json::from_str(json) else {
        return vec![];
    };
    items
        .iter()
        .filter_map(|v| {
            let props = &v["properties"];
            let prop = |key: &str| props[key].as_str().unwrap_or("").trim();
            let name = prop("application.name");
            let process = prop("application.process.binary");
            // Ignore our own music, notification sounds and inactive outputs.
            if v["corked"] != false
                || name.is_empty()
                || prop("application.process.id").parse::<u32>().ok() == Some(std::process::id())
                || matches!(prop("media.role"), "event" | "notification" | "filter")
                || matches!(
                    process.to_ascii_lowercase().as_str(),
                    "larpstation" | "ps5-wc" | "spotify" | "speech-dispatcher"
                )
                || matches!(
                    name.to_ascii_lowercase().as_str(),
                    "spotify" | "larpstation" | "ps5-wc"
                )
            {
                return None;
            }
            let levels = v["volume"].as_object()?.values().filter_map(|c| {
                c["value_percent"]
                    .as_str()?
                    .strip_suffix('%')?
                    .parse::<u16>()
                    .ok()
            });
            let volume = levels.max()?;
            Some(Stream {
                index: u32::try_from(v["index"].as_u64()?).ok()?,
                volume,
                muted: v["mute"].as_bool()?,
                process: process.to_owned(),
                name: name.chars().filter(|c| !c.is_control()).take(72).collect(),
                icon: prop("application.icon_name").into(),
            })
        })
        .collect()
}

fn matching(instance: &str, stream: &Stream) -> bool {
    let app = instance
        .split(".instance")
        .next()
        .unwrap_or(instance)
        .to_ascii_lowercase();
    app.eq_ignore_ascii_case(&stream.process)
        || app.eq_ignore_ascii_case(&stream.name)
        || (app == "firefox" && matches!(stream.process.as_str(), "zen" | "zen-bin" | "firefox-bin"))
        || (app == "chromium" && matches!(stream.process.as_str(), "brave" | "chrome" | "vivaldi"))
}

fn select(
    spotify: Option<Media>,
    other: Option<Media>,
    inputs: &[Stream],
    previous: Option<&Media>,
) -> Option<Media> {
    // A paused browser should never displace Spotify. Conversely, check the
    // other players even when Spotify still publishes its last song.
    if let Some(mut track) = other.filter(|t| t.playing) {
        let mut matching_inputs = inputs.iter().filter(|s| matching(&track.player, s)).peekable();
        if matching_inputs.peek().is_none() {
            return Some(track);
        }
        if let Some(input) = matching_inputs.find(|s| !s.muted && s.volume > 0) {
            track.app_name = input.name.clone();
            return Some(track);
        }
    }
    let input = inputs
        .iter()
        .filter(|s| !s.muted && s.volume > 0)
        .max_by_key(|s| s.index);
    // Keep an explicitly muted stream reachable until the user leaves Music.
    let muted = previous.and_then(|m| m.stream.as_ref()).and_then(|last| {
        inputs
            .iter()
            .find(|s| s.index == last.index && s.process == last.process)
    });
    if let Some(input) = input.or(muted) {
        return Some(Media {
            player: format!("sink.{}", input.index),
            app_name: input.name.clone(),
            playing: !input.muted && input.volume > 0,
            title: input.name.clone(),
            artist: "Application audio".into(),
            stream: Some(input.clone()),
            ..Default::default()
        });
    }
    spotify
}

#[derive(Default)]
pub(super) struct Sources {
    icon_key: String,
    icon: Option<PathBuf>,
    accent: Option<[u8; 3]>,
}

impl Sources {
    pub fn current(&mut self, spotify: Option<Media>, previous: Option<&Media>) -> Option<Media> {
        let inputs = command("pactl", &["-f", "json", "list", "sink-inputs"])
            .map(|s| streams(&s))
            .unwrap_or_default();
        let mut track = select(spotify, super::media(), &inputs, previous)?;
        if track.is_spotify() {
            return Some(track);
        }
        let input = track
            .stream
            .as_ref()
            .or_else(|| inputs.iter().find(|s| matching(&track.player, s)));
        let app = track.player.split(".instance").next().unwrap_or_default();
        let icon = input
            .map(|s| {
                if s.icon.is_empty() {
                    s.process.as_str()
                } else {
                    &s.icon
                }
            })
            .unwrap_or(app);
        if self.icon_key != icon {
            self.icon_key = icon.into();
            self.icon = None;
            self.accent = None;
            if !icon.is_empty()
                && icon.len() <= 128
                && icon
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            {
                self.icon = crate::home::native::IconTheme::new().path(icon);
                self.accent = self.icon.as_deref().and_then(icon_color);
            }
        }
        if track.artwork.is_none() {
            track.artwork = self.icon.clone();
        }
        track.accent = self.accent;
        Some(track)
    }
}

// Select the most prominent saturated hue. Keep it bright enough for dark
// surfaces and black transport symbols, even for predominantly dark icons.
fn icon_color(path: &std::path::Path) -> Option<[u8; 3]> {
    let image = crate::home::native::load_art(path)?;
    let mut bins = [[0u64; 4]; 24];
    let step = (image.width().max(image.height()) as usize / 48).max(1);
    let stride = image.stride() as usize;
    image
        .with_data(|pixels| {
            for row in pixels.chunks_exact(stride).step_by(step) {
                for pixel in row.chunks_exact(4).step_by(step) {
                    let [b, g, r, a] = u32::from_ne_bytes(pixel.try_into().unwrap()).to_le_bytes();
                    let (lo, hi) = (r.min(g).min(b), r.max(g).max(b));
                    if a < 200 || hi - lo < 40 {
                        continue;
                    }
                    let hue =
                        ((3f64).sqrt() * (g as f64 - b as f64)).atan2(2. * r as f64 - g as f64 - b as f64);
                    let bin = &mut bins[((hue / std::f64::consts::TAU + 0.5) * 23.).round() as usize];
                    let weight = u64::from(hi - lo);
                    bin[0] += weight;
                    for (i, c) in [r, g, b].into_iter().enumerate() {
                        bin[1 + i] += u64::from(c) * weight;
                    }
                }
            }
        })
        .ok()?;
    let [n, r, g, b] = bins.into_iter().max_by_key(|bin| bin[0])?;
    (n > 0).then(|| [r, g, b].map(|x| (x / n) as u8))
}

pub(super) fn adjust(index: u32, change: i8) -> Option<String> {
    let index = index.to_string();
    match change {
        0 => command("pactl", &["set-sink-input-mute", &index, "toggle"]),
        _ => command(
            "pactl",
            &["set-sink-input-volume", &index, &format!("{change:+}%")],
        ),
    }
}

pub(in crate::home) fn preview_source(volume: bool) -> Media {
    if volume {
        let input = Stream {
            index: 31,
            name: "Discord".into(),
            process: "discord".into(),
            icon: String::new(),
            volume: 68,
            muted: false,
        };
        select(None, None, &[input], None).unwrap()
    } else {
        Media {
            player: "firefox.instance_1_112".into(),
            app_name: "Firefox".into(),
            playing: true,
            title: "Nightfall in Tokyo".into(),
            artist: "City Walks".into(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "read-only check with an active non-Spotify player"]
    fn active_desktop_player() {
        let mut sources = Sources::default();
        let source = sources
            .current(None, None)
            .expect("start an external player first");
        assert!(source.playing);
        assert!(!source.is_spotify());
        eprintln!(
            "Detected {} with {} controls",
            source.name(),
            if source.stream.is_some() {
                "stream"
            } else {
                "player"
            }
        );
    }

    fn input() -> Stream {
        Stream {
            index: 8,
            volume: 72,
            muted: false,
            process: "zen".into(),
            name: "Zen".into(),
            icon: String::new(),
        }
    }
    #[test]
    fn active_player_beats_paused_spotify_and_stops_falling_back_to_a_paused_browser() {
        let spotify = Media {
            player: "spotify".into(),
            ..Default::default()
        };
        let mut browser = Media {
            player: "firefox.instance_1_112".into(),
            playing: true,
            ..Default::default()
        };
        let now = select(Some(spotify.clone()), Some(browser.clone()), &[input()], None).unwrap();
        assert_eq!(now.app_name, "Zen");
        assert_eq!(now.player, browser.player);
        browser.playing = false;
        assert_eq!(
            select(Some(spotify.clone()), Some(browser.clone()), &[], None),
            Some(spotify)
        );
        assert!(select(None, Some(browser), &[], None).is_none());
    }
    #[test]
    fn streams_skip_shell_and_corked_audio_and_keep_muted_control() {
        let mut v = serde_json::json!({"index":8,"mute":false,"corked":false,
            "volume":{"front-left":{"value_percent":"72%"}},"properties":{"application.name":"Zen","application.process.binary":"zen"}});
        let first = streams(&format!("[{v}]"));
        assert_eq!(first, vec![input()]);
        let last = select(None, None, &first, None).unwrap();
        v["mute"] = true.into();
        let muted = streams(&format!("[{v}]"));
        assert!(select(None, None, &muted, None).is_none());
        assert_eq!(
            select(None, None, &muted, Some(&last))
                .unwrap()
                .stream
                .unwrap()
                .index,
            8
        );
        v["corked"] = true.into();
        assert!(streams(&format!("[{v}]")).is_empty());
        v["corked"] = false.into();
        v["properties"]["application.process.id"] = std::process::id().to_string().into();
        assert!(streams(&format!("[{v}]")).is_empty());
    }
}
