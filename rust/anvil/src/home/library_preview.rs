//! Home preview for the last slot on each carousel. Only the featured artwork
//! comes from the Home row. Counts include the entire unfiltered catalog.
use cairo::{Context, LineCap, LineJoin, LinearGradient, RadialGradient};
use std::f64::consts::PI;

use super::{
    image,
    native::{label, Align},
    rounded,
    visual::{paint_hub_panel, Layout, Rect},
    Entry, Home, Page,
};

const WHITE: (f64, f64, f64) = (1., 1., 1.);

impl Layout {
    pub(super) fn preview_bounds(self) -> Rect {
        let scale = self.font(1.);
        let (width, height) = (1360. * scale, 960. * scale);
        Rect(2060. - width / 2., self.y(1050.) - height / 2., width, height)
    }
}

impl Home {
    fn preview_catalog(&self) -> &[Entry] {
        if self.page == Page::Games {
            &self.games
        } else {
            &self.apps
        }
    }

    pub(super) fn paint_library_summary(&self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let catalog = self.preview_catalog();
        let installed = catalog.len();
        let favorites = catalog
            .iter()
            .filter(|item| self.favorites.contains(self.page, &item.id))
            .count();
        let (Rect(x, ..), _) = layout.buttons();
        let title = self.page.library_title().unwrap_or_default();
        label(
            cr,
            title,
            (x, layout.y(1110.)),
            layout.font(116.),
            450,
            WHITE,
            Align::Left,
        );
        let color = if self.high_contrast {
            WHITE
        } else {
            (0.80, 0.83, 0.89)
        };
        cr.save()?;
        cr.translate(x, layout.y(1220.));
        cr.scale(layout.font(1.), layout.font(1.));
        cr.set_line_cap(LineCap::Round);
        cr.set_line_join(LineJoin::Round);
        cr.set_line_width(4.);
        cr.set_source_rgb(color.0, color.1, color.2);
        cr.move_to(24., -23.);
        cr.line_to(24., 7.);
        cr.move_to(13., -3.);
        cr.line_to(24., 8.);
        cr.line_to(35., -3.);
        cr.move_to(3., 9.);
        cr.line_to(3., 20.);
        cr.line_to(45., 20.);
        cr.line_to(45., 9.);
        cr.stroke()?;
        label(
            cr,
            &format!("{installed} installed"),
            (71., 16.),
            46.,
            350,
            color,
            Align::Left,
        );

        let divider = 394. + 29. * f64::from(installed.max(1).ilog10());
        cr.rectangle(divider, -23., 2., 46.);
        cr.set_source_rgba(1., 1., 1., 0.30);
        cr.fill()?;
        cr.translate(divider + 81., 0.);
        for i in 0..10 {
            let theta = PI * (i as f64 / 5. - 0.5);
            let radius = if i % 2 == 0 { 26. } else { 13. };
            cr.line_to(theta.cos() * radius, theta.sin() * radius);
        }
        cr.close_path();
        cr.set_source_rgb(color.0, color.1, color.2);
        cr.stroke()?;
        let noun = if favorites == 1 { "favorite" } else { "favorites" };
        label(
            cr,
            &format!("{favorites} {noun}"),
            (48., 16.),
            46.,
            350,
            color,
            Align::Left,
        );
        cr.restore()
    }

    // Decode on the normal artwork worker. Only invalidate the preview when
    // one of its own three covers arrives, never for unrelated art or focus.
    pub(super) fn preview_ready_mask(&self) -> u64 {
        self.preview_catalog()
            .iter()
            .take(3)
            .enumerate()
            .fold(0, |mask, (i, entry)| {
                let ready = entry
                    .image
                    .as_ref()
                    .is_some_and(|path| matches!(self.art.get(path), Some(Some(_))));
                mask | (u64::from(ready) << i)
            })
    }

    pub(super) fn paint_library_preview(&mut self, cr: &Context, layout: Layout) -> Result<(), cairo::Error> {
        let games = self.page == Page::Games;
        let count = self.preview_catalog().len().min(3);
        if count == 0 {
            return Ok(());
        }
        let Rect(x, y, w, h) = layout.preview_bounds();
        cr.save()?;
        cr.translate(x + w / 2., y + h / 2.);
        cr.scale(layout.font(1.), layout.font(1.));
        // A low, soft shadow grounds the stack without dimming the library wave.
        cr.save()?;
        cr.translate(0., if games { 389. } else { 317. });
        cr.scale(580., 80.);
        let shadow = RadialGradient::new(0., 0., 0., 0., 0., 1.);
        shadow.add_color_stop_rgba(0., 0., 0., 0., 0.70);
        shadow.add_color_stop_rgba(1., 0., 0., 0., 0.);
        cr.set_source(shadow)?;
        cr.paint()?;
        cr.restore()?;

        // Paint the first entry last so that its artwork remains unobstructed.
        for i in (0..count).rev() {
            let entry = &self.preview_catalog()[i];
            let path = entry.image.clone();
            let initial = entry
                .label
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            let art = path.as_deref().and_then(|path| self.art(path));
            let (side, depth): (f64, f64) = match (count, i) {
                (2, 0) => (-0.52, 1.),
                (2, _) => (0.52, 1.),
                (_, 1) => (-1., 0.90),
                (_, 2) => (1., 0.90),
                _ => (0., 1.),
            };
            cr.save()?;
            cr.translate(side * if games { 304. } else { 346. }, 60. * side.abs());
            cr.rotate(side * 0.21);
            cr.scale(depth, depth);
            paint_cover(cr, games, art.as_ref(), &initial)?;
            cr.restore()?;
        }
        cr.restore()
    }
}

fn paint_cover(
    cr: &Context,
    games: bool,
    art: Option<&cairo::ImageSurface>,
    initial: &str,
) -> Result<(), cairo::Error> {
    let (w, h, radius) = if games {
        (432., 648., 24.)
    } else {
        (446., 446., 66.)
    };
    let (x, y) = (-w / 2., -h / 2.);
    for padding in [30., 22., 15., 9., 4.] {
        rounded(
            cr,
            x - padding,
            y - padding + 15.,
            w + padding * 2.,
            h + padding * 2.,
            radius + padding,
        );
        cr.set_source_rgba(0., 0., 0., 0.15);
        cr.fill()?;
    }
    paint_hub_panel(cr, Rect(x, y, w, h), radius)?;
    cr.save()?;
    rounded(cr, x, y, w, h, radius);
    cr.clip();
    if let Some(art) = art {
        let inset = if games { 0. } else { 104. };
        image(
            cr,
            art,
            (x + inset, y + inset, w - 2. * inset, h - 2. * inset),
            games,
        )?;
    } else {
        label(cr, initial, (0., 52.), 150., 400, WHITE, Align::Center);
    }
    let gloss = LinearGradient::new(x, y, -x, -y);
    gloss.add_color_stop_rgba(0., 1., 1., 1., 0.14);
    gloss.add_color_stop_rgba(0.48, 1., 1., 1., 0.);
    gloss.add_color_stop_rgba(1., 0., 0., 0., 0.08);
    cr.set_source(gloss)?;
    cr.paint()?;
    cr.restore()?;
    rounded(cr, x, y, w, h, radius);
    cr.set_line_width(2.);
    cr.set_source_rgba(1., 1., 1., 0.24);
    cr.stroke()
}
