//! The existing five-second Welcome timer drives the playlist. Decode the
//! next screenshot on the artwork worker while the current image is still.
use super::{Home, Instant, PathBuf};
use cairo::ImageSurface;
use std::collections::VecDeque;

const CROSSFADE: f64 = 1.1;

#[derive(Default, Debug)]
pub(super) struct Slides {
    queue: VecDeque<PathBuf>,
    current: usize,
    frames: [Option<(Instant, ImageSurface)>; 2],
}

impl Slides {
    fn progress(&self, now: Instant) -> f64 {
        let Some((at, _)) = &self.frames[self.current] else {
            return 1.;
        };
        let t = (now.saturating_duration_since(*at).as_secs_f64() / CROSSFADE).min(1.);
        t * t * (3. - 2. * t)
    }

    pub(super) fn fading(&self, now: Instant) -> bool {
        self.progress(now) < 1.
    }
}

impl Home {
    pub(super) fn start_slides(&mut self) {
        let mut slides = Slides::default();
        if self.hubs.album.slideshow {
            slides.queue = self.favorite_screenshots().cloned().collect();
            if let Some(next) = slides.queue.front() {
                self.art(next);
            }
        }
        self.hubs.welcome.slides = slides;
    }

    pub(super) fn advance_slides(&mut self, now: Instant) {
        let slides = &mut self.hubs.welcome.slides;
        let Some(path) = slides.queue.front() else { return };
        let ready = self.art.get(path).cloned();
        if ready.is_none() && self.queued_art.contains(path) {
            return;
        }
        if let Some(Some(image)) = ready {
            let slides = &mut self.hubs.welcome.slides;
            slides.current ^= 1;
            slides.frames[slides.current] = Some((now, image));
            if slides.queue.len() == 1 {
                slides.queue.clear();
            } else {
                slides.queue.rotate_left(1);
            }
            self.changed();
        } else {
            // A failed or removed file must not blank a working slide.
            slides.queue.pop_front();
        }
        if let Some(next) = self.hubs.welcome.slides.queue.front().cloned() {
            self.art(&next);
        }
    }

    pub(in crate::home) fn showcase_slides(
        &self,
        now: Instant,
    ) -> impl Iterator<Item = (usize, Instant, &ImageSurface, f64)> {
        let slides = &self.hubs.welcome.slides;
        let mix = if self.reduced_motion {
            1.
        } else {
            slides.progress(now)
        };
        [slides.current, slides.current ^ 1]
            .into_iter()
            .filter_map(move |i| {
                let (at, frame) = slides.frames[i].as_ref()?;
                if i != slides.current && mix >= 1. {
                    return None;
                }
                Some((i, *at, frame, if i == slides.current { mix } else { 1. }))
            })
    }
}
