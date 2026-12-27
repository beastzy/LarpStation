//! Short non-musical interface sounds. Built once on the mixer worker,
//! never on the input or display threads. No runtime files or services.
use super::{AudioSpec, Effect, FLOAT};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::home) enum Accent {
    Page,
    Enter,
    Leave,
    ToggleOn,
    ToggleOff,
    Adjust,
    Erase,
    Save,
    Resume,
    ReturnHome,
    Pin,
    Unpin,
}

impl Accent {
    pub(super) const ALL: [Self; 12] = [
        Self::Page,
        Self::Enter,
        Self::Leave,
        Self::ToggleOn,
        Self::ToggleOff,
        Self::Adjust,
        Self::Erase,
        Self::Save,
        Self::Resume,
        Self::ReturnHome,
        Self::Pin,
        Self::Unpin,
    ];

    pub(super) fn render(self) -> Effect {
        use Accent::*;
        // Duration in ms, resonator sweep in Hz, air, and output peak.
        let (ms, start, end, air, peak) = match self {
            Page => (180, 490., 770., 0.55, 0.095),
            Enter => (235, 370., 615., 0.36, 0.105),
            Leave => (190, 560., 330., 0.42, 0.09),
            ToggleOn => (106, 875., 1320., 0.09, 0.085),
            ToggleOff => (110, 900., 610., 0.09, 0.08),
            Adjust => (54, 1050., 970., 0.15, 0.06),
            Erase => (82, 770., 490., 0.19, 0.075),
            Save => (325, 800., 1040., 0.07, 0.12),
            Resume => (185, 315., 510., 0.6, 0.105),
            ReturnHome => (340, 420., 595., 0.42, 0.115),
            Pin => (155, 990., 1550., 0.12, 0.095),
            Unpin => (150, 880., 440., 0.18, 0.085),
        };
        const RATE: usize = 48_000;
        let len = RATE * ms / 1000;
        let mut data = Vec::with_capacity(len);
        let (mut low, mut high, mut max) = (0_f32, 0_f32, 0_f32);
        let mut seed = 0x138d_a42bu32;
        for i in 0..len {
            let t = i as f32 / RATE as f32;
            let u = i as f32 / (len - 1) as f32;
            let phase = TAU * t * (start + (end - start) * u * 0.5);
            let body = phase.sin() + 0.18 * (phase * 2.19).sin() * (1. - u);
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = (seed as i32) as f32 / i32::MAX as f32;
            low += 0.06 * (noise - low);
            high += 0.22 * (noise - high);
            let attack = (t / (0.002 + air * 0.04)).min(1.);
            let envelope = attack * attack * (3. - 2. * attack) * (1. - u).powi(3);
            let sample = envelope * ((1. - air) * body + air * (high - low));
            max = max.max(sample.abs());
            data.push(sample);
        }
        Effect {
            spec: AudioSpec {
                format: FLOAT,
                channels: 1,
                frequency: RATE as i32,
            },
            data,
            gain: peak / max.max(0.001),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accents_have_clean_edges_and_leave_room_for_music() {
        for cue in Accent::ALL {
            let effect = cue.render();
            assert_eq!(effect.data.first(), Some(&0.));
            assert_eq!(effect.data.last(), Some(&0.));
            let peak = effect
                .data
                .iter()
                .map(|x| x.abs() * effect.gain)
                .fold(0., f32::max);
            assert!((0.04..0.13).contains(&peak));
        }
    }
}
