//! Gallery references stay relative to the installation. Neither favoriting nor
//! changing the wallpaper duplicates or alters a capture.
use super::*;
use std::path::{Component, Path};

#[derive(Default, Debug)]
pub(super) struct Album {
    pub(super) favorites: BTreeSet<PathBuf>,
    pub(super) background: Option<PathBuf>,
    pub(super) revision: u64,
    pub(super) slideshow: bool,
}

impl Album {
    pub(super) fn load(root: &Path, json: &str) -> Self {
        let Ok(data) = serde_json::from_str::<serde_json::Value>(json) else {
            return Self::default();
        };
        let capture = |value: &serde_json::Value| {
            let relative = Path::new(value.as_str()?);
            let mut parts = relative.components();
            let Component::Normal(dir) = parts.next()? else {
                return None;
            };
            let ext = relative.extension()?;
            if !((dir == "screenshots" && ext == "png") || (dir == "recordings" && ext == "mp4"))
                || !matches!(parts.next(), Some(Component::Normal(_)))
                || !matches!(parts.next(), Some(Component::Normal(_)))
                || parts.next().is_some()
            {
                return None;
            }
            Some(root.join("state").join(relative))
        };
        Self {
            favorites: data["favorites"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(capture)
                .collect(),
            background: capture(&data["wallpaper"])
                .filter(|path| path.starts_with(root.join("state/screenshots")) && path.is_file()),
            revision: 0,
            slideshow: data["slideshow"].as_bool().unwrap_or(false),
        }
    }

    pub(super) fn encode(&self, root: &Path) -> String {
        let state = root.join("state");
        let relative = |p: &PathBuf| p.strip_prefix(&state).ok()?.to_str().map(String::from);
        serde_json::json!({
            "slideshow": self.slideshow,
            "favorites": self.favorites.iter().filter_map(relative).collect::<Vec<_>>(),
            "wallpaper": self.background.as_ref().and_then(relative),
        })
        .to_string()
    }
}

const ACTIONS: [Rect; 2] = [Rect(355., 626., 276., 55.), Rect(649., 626., 276., 55.)];

pub(super) fn favorite_badge(cr: &Context, Rect(x, y, w, _): Rect) -> Result<(), cairo::Error> {
    cr.save()?;
    cr.translate(x + w - 23., y + 23.);
    cr.new_path();
    cr.arc(0., 0., 16., 0., std::f64::consts::TAU);
    cr.set_source_rgba(0.02, 0.025, 0.04, 0.8);
    cr.fill()?;
    cr.move_to(0., 8.);
    cr.curve_to(-18., -4., -5., -13., 0., -5.);
    cr.curve_to(5., -13., 18., -4., 0., 8.);
    cr.set_source_rgb(1., 1., 1.);
    cr.fill()?;
    cr.restore()
}

impl Home {
    pub(super) fn favorite_screenshots(&self) -> impl Iterator<Item = &PathBuf> {
        self.hubs
            .media
            .iter()
            .filter(|item| !item.video && self.hubs.album.favorites.contains(&item.path))
            .map(|item| &item.path)
    }

    pub(super) fn toggle_capture_favorite(&mut self, item: &Media) {
        let set = &mut self.hubs.album.favorites;
        let add = !set.remove(&item.path);
        if add {
            set.insert(item.path.clone());
        }
        if self.save_hubs() {
            self.cue(if add { Cue::CheckOn } else { Cue::CheckOff });
        } else if add {
            self.hubs.album.favorites.remove(&item.path);
        } else {
            self.hubs.album.favorites.insert(item.path.clone());
        }
    }

    fn is_background(&self, item: &Media) -> bool {
        self.hubs.is_gallery_wallpaper(&item.path)
    }

    fn set_background(&mut self, item: &Media) {
        let reset = self.is_background(item);
        if !reset && (item.video || !item.path.is_file() || self.art(&item.path).is_none()) {
            self.notice = Some("Screenshot is not available yet".into());
            self.changed();
            return;
        }
        let old = (self.hubs.theme, self.hubs.album.background.clone());
        self.hubs.theme = if reset { 0 } else { GALLERY_THEME };
        self.hubs.album.background = (!reset).then(|| item.path.clone());
        if !self.save_hubs() {
            (self.hubs.theme, self.hubs.album.background) = old;
            self.notice = Some("Could not save the background".into());
            return;
        }
        self.hubs.album.revision = self.hubs.album.revision.wrapping_add(1);
        self.scene.invalidate_welcome_cards();
        self.hub_back();
        self.notice = Some(
            if reset {
                "Welcome background reset"
            } else {
                "Welcome background updated"
            }
            .into(),
        );
    }

    pub(super) fn press_image(&mut self, item: &Media, preview: bool, sym: Keysym) {
        match sym {
            Keysym::Escape => self.hub_back(),
            Keysym::Left | Keysym::Right => {
                self.hubs.row = usize::from(sym == Keysym::Right);
                self.changed();
            }
            Keysym::F8 if !preview => self.toggle_capture_favorite(item),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => match (preview, self.hubs.row) {
                (true, 0) => self.set_background(item),
                (true, _) => self.hub_back(),
                (false, 0) => self.open_hub(View::Wallpaper(item.clone())),
                (false, _) => self.toggle_capture_favorite(item),
            },
            _ => (),
        }
    }

    pub(super) fn click_image(&mut self, x: f64, y: f64) {
        if let Some(i) = ACTIONS.iter().position(|r| r.contains(x, y)) {
            self.hubs.row = i;
            self.press_hubs(Keysym::Return);
        }
    }

    pub(super) fn paint_image(
        &mut self,
        cr: &Context,
        layout: Layout,
        item: &Media,
        preview: bool,
    ) -> Result<(), cairo::Error> {
        let art = self.art(&item.path);
        let reset = self.is_background(item);
        cr.set_source_rgb(0.01, 0.013, 0.023);
        cr.paint()?;
        if preview {
            // Use the actual output aspect and the same cover transform as Welcome.
            let wallpaper = if reset {
                self.art(&self.hubs.wallpaper.clone())
            } else {
                art.clone()
            };
            self.paint_welcome_backdrop(cr, layout, wallpaper.as_ref())?;
            let shade = cairo::LinearGradient::new(0., 0., 0., layout.height);
            for (stop, alpha) in [(0., 0.76), (0.22, 0.), (0.7, 0.), (1., 0.88)] {
                shade.add_color_stop_rgba(stop, 0., 0., 0., alpha);
            }
            cr.set_source(shade)?;
            cr.paint()?;
        }
        cr.save()?;
        layout.content_transform(cr);
        label(cr, "‹ Back", (72., 76.), 22., 500, WHITE, Align::Left);
        let heading = if preview {
            "Welcome background"
        } else {
            "Screenshot"
        };
        label(cr, heading, (188., 76.), 30., 400, WHITE, Align::Left);
        if !preview {
            if let Some(art) = &art {
                image(cr, art, (72., 105., 1136., 458.), false)?;
            } else {
                let text = if self.queued_art.contains(&item.path) {
                    "Loading screenshot…"
                } else {
                    "Screenshot unavailable"
                };
                label(cr, text, (640., 346.), 24., 400, GREY, Align::Center);
            }
        }
        let favorite = self.hubs.album.favorites.contains(&item.path);
        let labels = if preview {
            [if reset { "Reset background" } else { "Apply" }, "Cancel"]
        } else {
            [
                if reset {
                    "Reset background"
                } else {
                    "Use on Welcome"
                },
                if favorite {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                },
            ]
        };
        let detail = if preview {
            "Preview".into()
        } else {
            self.media_label(item)
        };
        label(
            cr,
            self.notice.as_ref().unwrap_or(&detail),
            (640., 597.),
            18.,
            450,
            WHITE,
            Align::Center,
        );
        for (i, rect @ Rect(x, y, w, h)) in ACTIONS.iter().copied().enumerate() {
            let active = self.hubs.row == i;
            if active {
                rect.fill(cr, h / 2., (0.96, 0.97, 1., 1.))?;
                self.focus_ring(cr, Rect(x - 4., y - 4., w + 8., h + 8.), h / 2. + 4.)?;
            } else {
                paint_hub_panel(cr, rect, h / 2.)?;
            }
            label(
                cr,
                labels[i],
                (x + w / 2., y + 35.),
                19.,
                550,
                if active { (0.05, 0.06, 0.08) } else { WHITE },
                Align::Center,
            );
        }
        cr.restore()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_captures() -> Home {
        let mut home = Home::new_before_catalog();
        home.root = super::super::tests::root();
        home.intro.done = true;
        home.swap_confirm = false;
        let path = home.root.join("state/screenshots/Steam-42/game.png");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        ::image::RgbImage::new(6, 4).save(path).unwrap();
        home.hubs = Hubs::load(&home.root);
        home.update_media(crate::capture::media_library(&home.root));
        home.open_gallery();
        home
    }

    #[test]
    fn preview_cancel_apply_reload_reset_and_missing_file() {
        let mut home = with_captures();
        let file = home.hubs.media[0].path.clone();
        for key in [Keysym::Return, Keysym::Return, Keysym::Right, Keysym::Return] {
            home.press_gamepad(key);
        }
        assert!(matches!(home.hubs.view(), Some(View::Image(_))));
        assert!(!home.root.join("state/hubs.conf").exists());
        for _ in 0..2 {
            home.press_gamepad(Keysym::Return);
            home.press_gamepad(Keysym::Return);
            assert_eq!(home.welcome_wallpaper_path().as_ref(), Some(&file));
            assert_eq!(Hubs::load(&home.root).album.background.as_ref(), Some(&file));
            assert!(!fs::read_to_string(home.root.join("state/hubs.conf"))
                .unwrap()
                .contains(home.root.to_str().unwrap()));
            home.click_hubs(440., 650.);
            home.click_hubs(440., 650.);
            assert_eq!(Hubs::load(&home.root).theme, 0);
            assert!(file.is_file());
        }
        home.press_gamepad(Keysym::Return);
        home.press_gamepad(Keysym::Return);
        fs::remove_file(file).unwrap();
        home.update_media(Vec::new());
        assert!(home.welcome_uses_wave());
        assert_eq!(Hubs::load(&home.root).theme, BLACK_WAVE);
        fs::remove_dir_all(home.root).unwrap();
    }

    #[test]
    fn wallpaper_stays_resident_across_full_search_pages() {
        let mut home = with_captures();
        let file = home.hubs.media[0].path.clone();
        for _ in 0..3 {
            home.press_gamepad(Keysym::Return);
        }
        for i in 0..20 {
            home.art(&file.with_file_name(format!("other-{i}.png")));
        }
        assert!(home.art[&file].is_some());
        assert_eq!(home.media_art.len(), crate::home::GRID_CAPACITY + 1);
        fs::remove_dir_all(home.root).unwrap();
    }

    #[test]
    fn album_and_selection_follow_paths_across_refresh_and_removal() {
        let mut home = with_captures();
        let file = home.hubs.media[0].path.clone();
        home.press_gamepad(Keysym::F8);
        assert!(Hubs::load(&home.root).album.favorites.contains(&file));
        home.press_gamepad(Keysym::Return);
        fs::copy(&file, file.with_file_name("second.png")).unwrap();
        let mut library = crate::capture::media_library(&home.root);
        library.sort_by_key(|m| m.path == file);
        home.update_media(library);
        home.press_gamepad(Keysym::Escape);
        assert_eq!(home.hubs.row, 1);
        home.press_gamepad(Keysym::ISO_Left_Tab);
        assert_eq!(home.hubs.filtered_media(None).count(), 1);
        home.press_gamepad(Keysym::Return);
        home.press_gamepad(Keysym::Right);
        home.press_gamepad(Keysym::Return);
        home.press_gamepad(Keysym::Escape);
        assert_eq!(home.hubs.filtered_media(None).count(), 0);
        assert_eq!(home.hubs.row, 0);
        assert!(Hubs::load(&home.root).album.favorites.is_empty());
        assert!(file.is_file());
        fs::remove_dir_all(home.root).unwrap();
    }

    #[test]
    fn invalid_wallpaper_does_not_replace_a_saved_theme() {
        let mut home = with_captures();
        fs::write(&home.hubs.media[0].path, b"not a png").unwrap();
        for _ in 0..3 {
            home.press_gamepad(Keysym::Return);
        }
        assert!(home.notice.is_some());
        assert_eq!(home.hubs.theme, 0);
        assert!(home.hubs.album.background.is_none());
        let invalid = r#"{"favorites":["screenshots/../file.png","/etc/passwd","recordings/Local/a.png"],"wallpaper":"../file.png"}"#;
        let album = Album::load(&home.root, invalid);
        assert!(album.favorites.is_empty() && album.background.is_none());
        fs::remove_dir_all(home.root).unwrap();
    }
}
