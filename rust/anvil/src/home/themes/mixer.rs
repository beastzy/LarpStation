//! PCM previews are prepared off the audio thread. Mix into the existing
//! stereo Home stream so device handoff, ducking and launch fades stay intact.
use std::{sync::Arc, time::Duration};

pub(super) const RATE: usize = 44_100;
pub(super) const SECONDS: usize = 60;

#[derive(Debug)]
pub(crate) struct Clip {
    pub(super) samples: Vec<f32>,
    repeat: usize,
}

impl Clip {
    pub(super) fn new(mut samples: Vec<f32>) -> Option<Self> {
        if samples.len() < RATE * 2 || samples.len() % 2 != 0 || samples.iter().any(|s| !s.is_finite()) {
            return None;
        }
        let frames = samples.len() / 2;
        // Blend the loop seam once, then skip the already-blended head on repeat.
        let repeat = (RATE / 2).min(frames / 4);
        for frame in 0..repeat {
            let t = frame as f32 / repeat as f32;
            for ch in 0..2 {
                let end = 2 * (frames - repeat + frame) + ch;
                samples[end] = samples[end] * (1. - t) + samples[frame * 2 + ch] * t;
            }
        }
        Some(Self {
            samples,
            repeat: repeat * 2,
        })
    }
}

struct Voice {
    clip: Arc<Clip>,
    cursor: usize,
    volume: f32,
}

impl Voice {
    fn next(&mut self) -> [f32; 3] {
        let data = &self.clip.samples;
        let frame = [
            data[self.cursor] * self.volume,
            data[self.cursor + 1] * self.volume,
            0.,
        ];
        self.cursor += 2;
        if self.cursor == data.len() {
            self.cursor = self.clip.repeat;
        }
        frame
    }
}

// The third channel stores how much of the continuous Home stream to keep.
// Even under repeated interruptions, retain just one full track and a short
// tail. Never accumulate a full decoded track for every unfinished fade.
const HOME: [f32; 3] = [0., 0., 1.];

#[derive(Default)]
pub(crate) struct Mixer {
    voice: Option<Voice>,
    tail: std::vec::IntoIter<[f32; 3]>,
    duration: usize,
}

impl Mixer {
    pub(crate) fn select(&mut self, clip: Option<Arc<Clip>>, volume: f32, fade: Duration) {
        if let (Some(old), Some(new)) = (&self.voice, &clip) {
            if Arc::ptr_eq(&old.clip, new) && old.volume == volume {
                return;
            }
        }
        if clip.is_none() && self.voice.is_none() {
            return;
        }
        let frames = (fade.as_secs_f64() * RATE as f64).round() as usize;
        let tail: Vec<_> = (0..frames).map(|_| self.next()).collect();
        self.tail = tail.into_iter();
        self.duration = frames;
        self.voice = clip.map(|clip| Voice {
            clip,
            cursor: 0,
            volume,
        });
    }

    fn next(&mut self) -> [f32; 3] {
        let mut incoming = self.voice.as_mut().map_or(HOME, Voice::next);
        if let Some(outgoing) = self.tail.next() {
            let weight = (self.tail.len() + 1) as f32 / self.duration as f32;
            for i in 0..3 {
                incoming[i] += (outgoing[i] - incoming[i]) * weight;
            }
        }
        incoming
    }

    pub(crate) fn mix(&mut self, home: &mut [f32]) {
        if self.voice.is_none() && self.tail.len() == 0 {
            return;
        }
        for frame in home.chunks_exact_mut(2) {
            let [left, right, keep] = self.next();
            frame[0] = frame[0] * keep + left;
            frame[1] = frame[1] * keep + right;
        }
    }
}

pub(crate) enum Command {
    Focus {
        serial: u64,
        due: std::time::Instant,
        fade: Duration,
        volume: f32,
    },
    Ready(u64, Arc<Clip>),
}

#[derive(Default)]
pub(crate) struct Schedule {
    serial: u64,
    due: Option<std::time::Instant>,
    clip: Option<Arc<Clip>>,
    volume: f32,
    fade: Duration,
}

impl Schedule {
    pub(crate) fn receive(&mut self, command: Command) {
        match command {
            Command::Focus {
                serial,
                due,
                fade,
                volume,
            } => {
                *self = Self {
                    serial,
                    due: Some(due),
                    fade,
                    volume,
                    clip: None,
                };
            }
            Command::Ready(serial, clip) if serial == self.serial => {
                self.clip = Some(clip);
                self.due.get_or_insert_with(std::time::Instant::now);
            }
            _ => {}
        }
    }

    pub(crate) fn apply(&mut self, mixer: &mut Mixer, now: std::time::Instant) {
        if self.due.is_some_and(|due| due <= now) {
            mixer.select(self.clip.take(), self.volume, self.fade);
            self.due = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_fades_preserve_level_and_return_to_home() {
        let mut mix = Mixer::default();
        let clip = |a| Some(Arc::new(Clip::new(vec![a; 2 * RATE]).unwrap()));
        let fade = Duration::from_secs(1);
        mix.select(clip(1.), 1., fade);
        let mut half = vec![0.; RATE];
        mix.mix(&mut half);
        assert_eq!(half[0], 0.);
        assert!((half[RATE - 1] - 0.5).abs() < 0.001);
        mix.select(clip(-1.), 1., fade);
        let mut full = vec![0.; RATE * 3];
        mix.mix(&mut full);
        assert_eq!(full[0], 0.5);
        assert_eq!(full[RATE * 2], -1.);
        mix.select(None, 1., fade);
        full.fill(0.2);
        mix.mix(&mut full);
        assert_eq!(full[0], -1.);
        assert_eq!(full[RATE * 2], 0.2);
        assert!(mix.voice.is_none() && mix.tail.len() == 0);
    }

    #[test]
    fn only_the_settled_tile_can_change_the_stream() {
        let now = std::time::Instant::now();
        let mut mixer = Mixer::default();
        let mut schedule = Schedule::default();
        let focus = |serial| Command::Focus {
            serial,
            due: now + Duration::from_millis(800),
            fade: Duration::ZERO,
            volume: 0.5,
        };
        let ready = |n, s| Command::Ready(n, Arc::new(Clip::new(vec![s; RATE * 2]).unwrap()));
        schedule.receive(focus(1));
        schedule.receive(ready(1, 1.));
        schedule.receive(focus(2));
        schedule.receive(ready(2, 0.5));
        schedule.receive(ready(1, 1.));
        schedule.apply(&mut mixer, now + Duration::from_millis(799));
        assert_eq!(mixer.next(), HOME);
        schedule.apply(&mut mixer, now + Duration::from_millis(800));
        assert_eq!(mixer.next(), [0.25, 0.25, 0.]);
        schedule.receive(focus(3));
        schedule.apply(&mut mixer, now + Duration::from_secs(1));
        assert_eq!(mixer.next(), HOME);
    }
}
