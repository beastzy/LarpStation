use std::time::{Duration, Instant};

use super::visual::{carousel_easing, ENTRANCE_DURATION, WELCOME_DURATION};

const REVEAL_PAUSE: f64 = 0.1;
const ENTRANCE_START: f64 = WELCOME_DURATION + REVEAL_PAUSE;
const GREETER_ENTRANCE_START: f64 = 0.07;
// One presentation clock, relative to the first visible row. The far end
// of the row is still travelling when the header starts to appear.
const HEADER_START: f64 = 1.52;
const HEADER_END: f64 = 2.66;
// The reference shows the mic and pad at +1.37 s, about 1.30 s after
// the first moving tile. Their timing is independent of the longer row animation.
const NOTICES_START: f64 = 1.30;
const INFO_START: f64 = 2.91;
const END: f64 = 3.49;

#[derive(Debug, Default)]
pub(super) struct Intro {
    pub(super) started: Option<Instant>,
    pub(super) audio_deadline: Option<Instant>,
    pub(super) greeter_entrance: bool,
    pub(super) home_cue: bool,
    pub(super) notices: bool,
    pub(super) done: bool,
    pub(super) first_direction: Option<Instant>,
    pub(super) first_response: bool,
    particle_detail: u8,
    sustained_lateness: u8,
    detail_changed_at: f64,
}

#[derive(Clone, Copy)]
pub(super) struct Phase {
    pub(super) welcome: Option<f64>,
    pub(super) entrance: Option<f64>,
    pub(super) header: f64,
    pub(super) info: f64,
}

impl Intro {
    pub(super) fn elapsed(&self, now: Instant) -> Option<f64> {
        if self.audio_deadline.is_some() {
            return Some(0.);
        }
        self.started
            .map(|start| now.saturating_duration_since(start).as_secs_f64())
    }

    // Only the wallpaper is visible until the first usable audio output.
    // Preserve the ordinary timeline on warm starts. On slow starts align
    // the first moving frame and its chime without compressing the animation.
    pub(super) fn align_audio(&mut self, now: Instant, opened: Option<Instant>) -> bool {
        let Some(deadline) = self.audio_deadline else { return true };
        if opened.is_none() && now < deadline {
            return false;
        }
        self.audio_deadline = None;
        let release = opened.unwrap_or(deadline).min(deadline);
        if let Some(origin) = release.checked_sub(Duration::from_secs_f64(self.entrance_start())) {
            let start = self.started.get_or_insert(now);
            *start = (*start).max(origin);
        }
        true
    }

    pub(super) fn entrance_start(&self) -> f64 {
        if self.greeter_entrance { GREETER_ENTRANCE_START } else { ENTRANCE_START }
    }

    pub(super) fn notices_start(&self, ready: bool) -> f64 {
        self.entrance_start() + if ready { NOTICES_START } else { HEADER_END }
    }

    pub(super) fn end(&self) -> f64 {
        self.entrance_start() + END
    }

    pub(super) fn observe_welcome_render(&mut self, now: Instant, work: Duration, period: Duration) {
        let Some(elapsed) = self.elapsed(now) else {
            return;
        };
        // Ignore initialization and isolated stalls. Keep the chosen quality for the
        // rest of this short animation so the effect does not switch back and forth.
        if self.done
            || self.greeter_entrance
            || !(0.35..WELCOME_DURATION).contains(&elapsed)
            || self.particle_detail == 4
        {
            return;
        }
        self.sustained_lateness = if work > period.mul_f64(0.88) {
            self.sustained_lateness.saturating_add(1)
        } else {
            self.sustained_lateness.saturating_sub(1)
        };
        if self.sustained_lateness >= 5 && elapsed - self.detail_changed_at >= 0.24 {
            self.particle_detail += 1;
            self.detail_changed_at = elapsed;
            self.sustained_lateness = 0;
            tracing::debug!(
                detail = self.particle_detail,
                ?work,
                ?period,
                "Reduced Welcome particle work"
            );
        }
    }

    pub(super) fn particle_time(&self, elapsed: f64) -> f64 {
        if self.particle_detail == 4 {
            elapsed.min(self.detail_changed_at)
        } else {
            elapsed
        }
    }

    pub(super) fn particle_opacity(&self, index: usize, elapsed: f64) -> f64 {
        let stride = 1 << self.particle_detail.min(3);
        if index % stride == 0 {
            1.0
        } else if index % (stride / 2) == 0 && self.particle_detail < 4 {
            (1.0 - (elapsed - self.detail_changed_at) / 0.12).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub(super) fn phase(&self, now: Instant) -> Option<Phase> {
        if self.done {
            return None;
        }
        let elapsed = self.elapsed(now)?;
        let row_time = (elapsed - self.entrance_start()).max(0.);
        let fade = |start: f64, end: f64| carousel_easing((row_time - start) / (end - start));
        Some(Phase {
            welcome: (!self.greeter_entrance && elapsed < WELCOME_DURATION).then_some(elapsed),
            entrance: (row_time < ENTRANCE_DURATION).then_some(row_time),
            header: fade(HEADER_START, HEADER_END),
            info: fade(INFO_START, END),
        })
    }
}
