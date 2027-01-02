use std::{collections::HashMap, fs, time::Duration};

use smithay::input::pointer::CursorIcon;
use tracing::warn;
use xcursor::{
    parser::{parse_xcursor, Image},
    CursorTheme,
};

static FALLBACK_CURSOR_DATA: &[u8] = include_bytes!("../resources/cursor.rgba");

pub struct Cursor {
    name: String,
    theme: CursorTheme,
    size: u32,
    frames: HashMap<(CursorIcon, u32), Vec<Image>>,
}

impl Cursor {
    pub fn load() -> Self {
        let name = std::env::var("XCURSOR_THEME").unwrap_or_else(|_| "default".into());
        let size = std::env::var("XCURSOR_SIZE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(24);
        Self {
            theme: CursorTheme::load(&name),
            name,
            size,
            frames: HashMap::new(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    /// Cache only the requested size, including all frames of animated cursors.
    pub fn image(&mut self, icon: CursorIcon, scale: u32, time: Duration) -> (usize, &Image) {
        let size = self.size.saturating_mul(scale);
        let frames = self.frames.entry((icon, scale)).or_insert_with(|| {
            let names = std::iter::once(icon.name())
                .chain(icon.alt_names().iter().copied())
                .chain(["default", "left_ptr"]);
            for name in names {
                let Some(path) = self.theme.load_icon(name) else {
                    continue;
                };
                let Ok(bytes) = fs::read(path) else { continue };
                let Some(mut images) = parse_xcursor(&bytes) else {
                    continue;
                };
                let Some(nearest) = images.iter().map(|img| img.size).min_by_key(|n| n.abs_diff(size)) else {
                    continue;
                };
                images.retain(|img| img.size == nearest);
                return images;
            }
            warn!(?icon, "Unable to load Xcursor, using fallback cursor");
            vec![Image {
                size: 32,
                width: 64,
                height: 64,
                xhot: 1,
                yhot: 1,
                delay: 1,
                pixels_rgba: Vec::from(FALLBACK_CURSOR_DATA),
                pixels_argb: vec![],
            }]
        });
        if frames.len() > 1 {
            let duration: u128 = frames.iter().map(|image| u128::from(image.delay)).sum();
            if duration != 0 {
                let mut ms = time.as_millis() % duration;
                for (index, image) in frames.iter().enumerate() {
                    if ms < u128::from(image.delay) {
                        return (index, image);
                    }
                    ms -= u128::from(image.delay);
                }
            }
        }
        (0, &frames[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the bundled theme on XCURSOR_PATH"]
    fn bibata_shapes_sizes_and_hotspots() {
        let mut cursor = Cursor::load();
        let arrow = cursor.image(CursorIcon::Default, 1, Duration::ZERO).1;
        assert_eq!(
            (arrow.width, arrow.height, arrow.xhot, arrow.yhot),
            (24, 24, 5, 1)
        );
        let pixels = arrow.pixels_rgba.clone();
        let large = cursor.image(CursorIcon::Default, 2, Duration::ZERO).1;
        assert_eq!(
            (large.width, large.height, large.xhot, large.yhot),
            (48, 48, 10, 3)
        );
        for shape in [CursorIcon::Pointer, CursorIcon::Text, CursorIcon::EwResize] {
            assert_ne!(cursor.image(shape, 1, Duration::ZERO).1.pixels_rgba, pixels);
        }
        let delay = cursor.image(CursorIcon::Wait, 1, Duration::ZERO).1.delay;
        assert_eq!(
            cursor
                .image(CursorIcon::Wait, 1, Duration::from_millis(delay.into()))
                .0,
            1
        );
    }
}
