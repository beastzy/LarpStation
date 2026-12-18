//! One aggregate for the primary output. No file or console I/O on animation frames.
use smithay::utils::{Monotonic, Time};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

// Use cached connector state. Missing, unreadable, unknown or empty connector
// lists always fall back to normal probing, as do cards driving a display.
pub(super) fn all_disconnected(card: &Path) -> bool {
    let (Some(name), Ok(entries)) = (card.file_name().and_then(|s| s.to_str()), fs::read_dir(card)) else {
        return false;
    };
    let prefix = format!("{name}-");
    let mut found = false;
    for entry in entries {
        let Ok(entry) = entry else { return false };
        if !entry
            .file_name()
            .as_encoded_bytes()
            .starts_with(prefix.as_bytes())
        {
            continue;
        }
        if !fs::read_to_string(entry.path().join("status")).is_ok_and(|s| s.trim() == "disconnected") {
            return false;
        }
        found = true;
    }
    found
}

#[derive(Debug)]
pub(super) struct Timing {
    start: Time<Monotonic>,
    pub devices_ready: Duration,
    pub catalog_ready: Duration,
    pub deferred_cards: usize,
    pub ready: Duration,
    pub wallpaper: Option<Duration>,
    previous: Option<Duration>,
    intervals: usize,
    long_gaps: usize,
    longest_gap: Duration,
    pub longest_render: Duration,
}

impl Timing {
    pub fn new(start: Time<Monotonic>) -> Self {
        Self {
            start,
            devices_ready: Duration::ZERO,
            catalog_ready: Duration::ZERO,
            deferred_cards: 0,
            ready: Duration::ZERO,
            wallpaper: None,
            previous: None,
            intervals: 0,
            long_gaps: 0,
            longest_gap: Duration::ZERO,
            longest_render: Duration::ZERO,
        }
    }

    pub fn elapsed(&self, clock: Time<Monotonic>) -> Duration {
        Time::elapsed(&self.start, clock)
    }

    pub fn presented(&mut self, clock: Time<Monotonic>, period: Duration) {
        let elapsed = self.elapsed(clock);
        if self.wallpaper.is_none() {
            // Initialization and the intentional wallpaper hold aren't dropped frames.
            self.wallpaper = Some(elapsed);
            return;
        }
        if elapsed < self.ready {
            return;
        }
        if let Some(last) = self.previous.replace(elapsed) {
            let gap = elapsed.saturating_sub(last);
            self.intervals += 1;
            self.long_gaps += usize::from(gap > period + period / 2);
            self.longest_gap = self.longest_gap.max(gap);
        }
    }

    pub fn save(self, root: PathBuf, period: Duration) {
        let _ = std::thread::Builder::new().name("login-timing".into()).spawn(move || {
            let state = root.join("state");
            let report = format!(
                "wallpaper_ms={} devices_ready_ms={} deferred_cards={} catalog_ready_ms={} entrance_start_ms={} refresh_us={} intervals={} gaps_over_1.5_refresh={} longest_gap_us={} longest_render_us={}\n",
                self.wallpaper.unwrap_or_default().as_millis(), self.devices_ready.as_millis(),
                self.deferred_cards, self.catalog_ready.as_millis(), self.ready.as_millis(),
                period.as_micros(), self.intervals, self.long_gaps,
                self.longest_gap.as_micros(), self.longest_render.as_micros(),
            );
            if let Err(error) = std::fs::create_dir_all(&state)
                .and_then(|()| std::fs::write(state.join("login-timing.log"), report))
            {
                tracing::warn!(%error, "Could not save login timing");
            }
        });
    }
}

#[test]
fn excludes_wallpaper_hold_and_counts_long_intervals() {
    let ms = Duration::from_millis;
    let mut timing = Timing::new(ms(100).into());
    timing.ready = ms(500);
    for t in [150, 680, 690, 710, 720] {
        timing.presented(ms(t).into(), ms(10));
    }
    assert_eq!(timing.wallpaper, Some(ms(50)));
    assert_eq!(timing.intervals, 3);
    assert_eq!(timing.long_gaps, 1);
    assert_eq!(timing.longest_gap, ms(20));
}

#[test]
fn only_defer_known_disconnected_cards() {
    let card = std::env::temp_dir().join(format!("ps5-wc-card-{}", std::process::id()));
    fs::create_dir(&card).unwrap();
    assert!(!all_disconnected(&card));
    let port = |suffix: &str| {
        card.join(format!(
            "{}-{suffix}",
            card.file_name().unwrap().to_string_lossy()
        ))
    };
    let first = port("DP-1");
    let second = port("HDMI-A-1");
    fs::create_dir(&first).unwrap();
    fs::write(first.join("status"), "disconnected\n").unwrap();
    assert!(all_disconnected(&card));
    fs::create_dir(&second).unwrap();
    assert!(!all_disconnected(&card));
    for status in ["unknown", "connected", "disconnected"] {
        fs::write(second.join("status"), status).unwrap();
        assert_eq!(all_disconnected(&card), status == "disconnected");
    }
    fs::remove_dir_all(card).unwrap();
}
