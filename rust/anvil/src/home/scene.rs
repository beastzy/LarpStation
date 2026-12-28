//! Persistent renderer textures for the regions of Home that change independently.
mod login;
mod search;
mod settings;

use std::{cell::Cell, collections::{HashMap, VecDeque}, time::Instant};

use cairo::{Context, Format, ImageSurface, Operator};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                utils::CropRenderElement,
                Kind, Wrap,
            },
            ImportAll, ImportMem, Renderer,
        },
    },
    utils::{Logical, Rectangle, Size, Transform},
};

use crate::render::CustomRenderElements;

use super::{
    control::VignetteEdge,
    focus_sheen,
    library::Grid,
    visual::{self, Layout, Rect, DESIGN_WIDTH, SELECTED},
    Home, Overlay, Page,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Revision {
    state: u64,
    frame: Option<Instant>,
    detail: u64,
}

impl Revision {
    fn fixed(state: u64, detail: u64) -> Self {
        Self {
            state,
            frame: None,
            detail,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Scene {
    background: Option<Layer>,
    welcome_word: Option<Layer>,
    welcome_word_bounds: (f64, f64),
    welcome_particles: Vec<Option<Layer>>,
    header: Option<Layer>,
    activity_heading: Option<Layer>,
    activity_cards: Option<Layer>,
    carousel_focus: Option<Layer>,
    focus_sheen: Option<Layer>,
    focus_border: Option<Layer>,
    pub(super) border_animating: bool,
    carousel_title: Option<Layer>,
    carousel_tiles: [Vec<Option<Layer>>; 2],
    details_cache: VecDeque<(DetailKey, Option<Layer>)>,
    carousel_achievements: VecDeque<((super::steam_achievements::GameProgress, bool), Option<Layer>)>,
    hero_cache: VecDeque<(usize, Option<Layer>)>,
    notices: Option<Layer>,
    capture_notice: Option<Layer>,
    banner: Option<Layer>,
    volume_notice: Option<Layer>,
    control: Option<Layer>,
    control_panel: Option<Layer>,
    switcher_badge: Option<Layer>,
    rail_covers: VecDeque<((usize, super::control::RailKey), Option<Layer>)>,
    rail_veil: Option<Layer>,
    live_cards: [Option<Layer>; 3],
    control_scrim: Option<Layer>,
    control_vignette: [Option<Layer>; VignetteEdge::ALL.len()],
    launch_cover: Option<Layer>,
    launch_status: Option<Layer>,
    panels: Option<Layer>,
    hub_background: Option<Layer>,
    settings: settings::SettingsLayers,
    search: Option<search::SearchLayers>,
    login: Option<login::Pending>,
    login_failed: bool,
    login_preview: login::Preview,
    welcome_cards: Option<Layer>,
    welcome_library: Option<Layer>,
    welcome_focus: Option<Layer>,
    welcome_backdrop: Option<Layer>,
    hub_header: Option<Layer>,
    hub_footer: Option<Layer>,
    hub_shade: Option<Layer>,
    hub_recent: Option<Layer>,
    showcase_clock: Option<Layer>,
    showcase_slides: [Option<Layer>; 2],
    current_tile: Option<PresentedTile>,
    outgoing_tile: Option<PresentedTile>,
    last_blend: f64,
    library_tiles: HashMap<usize, Layer>,
    library_focus: Option<Layer>,
    library_heading: Option<Layer>,
    library_background: Option<Layer>,
    library_preview: [Option<Layer>; 2],
}

// Keep the exact textures shown on the previous tile. Rapid input only moves
// the carousel until the final selection has met its presentation deadline.
#[derive(Debug)]
struct PresentedTile {
    selection: (Page, usize),
    backdrop: Layer,
    details: [Option<(Layer, Region)>; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DetailKey {
    page: Page,
    index: usize,
    focus: usize,
    running: bool,
    contrast: bool,
    logo: bool,
}

#[derive(Clone, Debug)]
struct Layer {
    raster: (i32, i32),
    opaque: bool,
    revision: Option<Revision>,
    buffer: MemoryRenderBuffer,
    focus: Option<focus_sheen::Area>,
}

impl Layer {
    fn new(raster: (i32, i32), opaque: bool) -> Self {
        let buffer = MemoryRenderBuffer::new(
            Fourcc::Argb8888,
            raster,
            1,
            Transform::Normal,
            opaque.then(|| vec![Rectangle::from_size(raster.into())]),
        );
        Self {
            raster,
            opaque,
            revision: None,
            buffer,
            focus: None,
        }
    }

    fn upload(
        &mut self,
        rev: Revision,
        paint: impl FnOnce(&Context) -> Result<(), cairo::Error>,
    ) -> Result<(), cairo::Error> {
        if self.revision == Some(rev) {
            return Ok(());
        }
        let (width, height) = self.raster;
        let stride = Format::ARgb32.stride_for_width(width as u32)?;
        let mut focus = None;
        self.buffer.render().draw(|pixels| {
            debug_assert_eq!(pixels.len(), stride as usize * height as usize);
            // Cairo and its context are dropped before the draw closure releases
            // the mutable buffer. Neither is returned or stored by the painter.
            let surface = unsafe {
                ImageSurface::create_for_data_unsafe(
                    pixels.as_mut_ptr(),
                    Format::ARgb32,
                    width,
                    height,
                    stride,
                )?
            };
            let cr = Context::new(&surface)?;
            if !self.opaque {
                cr.set_operator(Operator::Clear);
                cr.paint()?;
                cr.set_operator(Operator::Over);
            }
            focus = focus_sheen::paint_with_focus(&cr, paint)?;
            surface.flush();
            Ok::<_, cairo::Error>(vec![Rectangle::from_size(self.raster.into())])
        })?;
        self.revision = Some(rev);
        self.focus = focus;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
struct Region {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

fn raster_size(region: Region, divisor: f64) -> (i32, i32) {
    (
        (f64::from(region.width) / divisor).ceil().max(1.0) as i32,
        (f64::from(region.height) / divisor).ceil().max(1.0) as i32,
    )
}

#[derive(Clone, Copy)]
struct PlacedFocus {
    area: focus_sheen::Area,
    index: usize,
    opacity: f64,
}

#[derive(Clone, Copy)]
struct Output<'a> {
    width: i32,
    height: i32,
    scale: f64,
    focus: Option<&'a Cell<Option<PlacedFocus>>>,
}

impl Output<'_> {
    fn mark_focus(self, focus: PlacedFocus) {
        if let Some(target) = self.focus {
            if target.get().is_none() {
                target.set(Some(focus));
            }
        }
    }

    // Keep every source pixel visible in the center crop. The renderer scales
    // this texture to the output during the fade, without first upscaling it
    // on the CPU and transferring those extra pixels.
    fn backdrop_divisor(self, art: Option<&ImageSurface>) -> f64 {
        art.map_or(1.0, |art| {
            (f64::from(self.width) / f64::from(art.width()))
                .max(f64::from(self.height) / f64::from(art.height()))
                .max(1.0)
        })
    }

    // The Library card extends beyond the right edge before the user pans.
    fn strip(self, Rect(x, y, w, h): Rect, shift: i32) -> Region {
        let factor = f64::from(self.width) / DESIGN_WIDTH;
        let left = (x * factor).floor() as i32;
        let top = (y * factor).floor() as i32;
        Region {
            x: left - shift, y: top,
            width: ((x + w) * factor).ceil() as i32 - left,
            height: ((y + h) * factor).ceil() as i32 - top,
        }
    }

    fn band(self, y: f64, bottom: f64) -> Region {
        self.region(0.0, y, DESIGN_WIDTH, bottom)
    }

    fn region(self, x: f64, y: f64, right: f64, bottom: f64) -> Region {
        let factor = f64::from(self.width) / DESIGN_WIDTH;
        let left = (x * factor).floor().clamp(0.0, f64::from(self.width - 1)) as i32;
        let top = (y * factor).floor().clamp(0.0, f64::from(self.height - 1)) as i32;
        let right = (right * factor)
            .ceil()
            .clamp(f64::from(left + 1), f64::from(self.width)) as i32;
        let bottom = (bottom * factor)
            .ceil()
            .clamp(f64::from(top + 1), f64::from(self.height)) as i32;
        Region {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }

    fn add<R>(
        self,
        elements: &mut Vec<CustomRenderElements<R>>,
        renderer: &mut R,
        slot: &mut Option<Layer>,
        region: Region,
        divisor: impl Into<f64>,
        opaque: bool,
        rev: Revision,
        alpha: f64,
        offset: f64,
        paint: impl FnOnce(&Context) -> Result<(), cairo::Error>,
    ) where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        if alpha <= 0.0 {
            return;
        }
        let raster = raster_size(region, divisor.into());
        let layer = match slot {
            Some(layer) if layer.raster == raster && layer.opaque == opaque => layer,
            _ => slot.insert(Layer::new(raster, opaque)),
        };
        if let Err(error) = layer.upload(rev, |cr| {
            let factor = f64::from(self.width) / DESIGN_WIDTH;
            cr.scale(
                f64::from(raster.0) / f64::from(region.width),
                f64::from(raster.1) / f64::from(region.height),
            );
            cr.translate(-f64::from(region.x), -f64::from(region.y));
            cr.scale(factor, factor);
            paint(cr)
        }) {
            tracing::warn!(%error, "Could not paint Home texture");
            return;
        }
        let at_y = f64::from(region.y) + offset * f64::from(self.width) / DESIGN_WIDTH;
        let covers_edges = region.width == self.width && region.y + region.height == self.height
            && offset == 0.0;
        self.add_element(
            elements,
            renderer,
            layer,
            (f64::from(region.x), at_y),
            (f64::from(region.width), f64::from(region.height)),
            alpha,
            covers_edges,
            None,
        );
    }

    fn add_element<R>(
        self,
        elements: &mut Vec<CustomRenderElements<R>>,
        renderer: &mut R,
        layer: &Layer,
        at: (f64, f64),
        extent: (f64, f64),
        alpha: f64,
        covers_edges: bool,
        source: Option<Rectangle<f64, Logical>>,
    ) where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        let logical = |pixels: f64| {
            let size = pixels / self.scale;
            // Round viewport-spanning bands up so fractional scale can't leave a seam.
            if covers_edges {
                size.ceil() as i32
            } else {
                (size.round() as i32).max(1)
            }
        };
        let size = Size::<i32, Logical>::from((logical(extent.0), logical(extent.1)));
        let (w, h) = layer.raster;
        let element = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            at,
            &layer.buffer,
            Some(alpha as f32),
            source.or_else(|| Some(Rectangle::from_size((f64::from(w), f64::from(h)).into()))),
            Some(size),
            Kind::Unspecified,
        );
        match element {
            Ok(element) => {
                if let Some(area) = layer.focus.filter(|_| source.is_none() && self.focus.is_some()) {
                    let units = DESIGN_WIDTH / f64::from(self.width);
                    let area = area.map((at.0 * units, at.1 * units), (
                        extent.0 * units / f64::from(w), extent.1 * units / f64::from(h),
                    ));
                    self.mark_focus(PlacedFocus { area, index: elements.len(), opacity: alpha });
                }
                elements.push(CustomRenderElements::Home(element));
            }
            Err(error) => tracing::warn!(?error, "Could not upload Home texture"),
        }
    }
}

fn lru<K: PartialEq>(
    cache: &mut VecDeque<(K, Option<Layer>)>,
    key: K,
    capacity: usize,
) -> &mut Option<Layer> {
    let layer = cache.iter().position(|(candidate, _)| *candidate == key)
        .and_then(|index| cache.remove(index))
        .and_then(|(_, layer)| layer);
    cache.push_front((key, layer));
    cache.truncate(capacity);
    &mut cache.front_mut().unwrap().1
}

impl Scene {
    pub(super) fn invalidate_welcome_cards(&mut self) {
        if let Some(pending) = &mut self.login {
            pending.stale_cards = true;
        }
        self.welcome_cards = None;
        self.hub_recent = None;
        self.welcome_library = None;
    }

    pub(super) fn invalidate_games(&mut self) {
        self.invalidate_welcome_cards();
        self.carousel_tiles[0].clear();
        self.activity_cards = None;
        self.library_preview[0] = None;
        self.carousel_title = None;
        self.details_cache.retain(|(key, _)| key.page != Page::Games);
        self.hero_cache.clear();
        self.current_tile = None;
        self.outgoing_tile = None;
    }

    pub(super) fn invalidate_apps(&mut self) {
        self.carousel_tiles[1].clear();
        self.library_preview[1] = None;
        self.carousel_title = None;
        self.details_cache.retain(|(key, _)| key.page != Page::Apps);
        self.current_tile = None;
        self.outgoing_tile = None;
    }

    pub(super) fn render<R>(
        &mut self,
        home: &mut Home,
        renderer: &mut R,
        size: (i32, i32),
        scale: f64,
        now: Instant,
        time: &str,
        minute: u64,
    ) -> Vec<CustomRenderElements<R>>
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        let phase = home.focus_sheen_phase(now);
        let focus = Cell::new(None);
        let output = Output {
            width: size.0,
            height: size.1,
            scale,
            focus: Some(&focus),
        };
        let layout = Layout {
            height: DESIGN_WIDTH * f64::from(size.1) / f64::from(size.0),
        };
        let mut elements = self.render_scene(home, renderer, output, layout, now, time, minute);
        // The scene is front-to-back. Only the foremost focused control gets
        // a moving border. Its content stays cached between refreshes.
        self.border_animating = false;
        let Some(focus) = focus.get() else { return elements };
        if let Some(Rect(x, y, w, h)) = focus.area.border_bounds() {
            let Rect(left, top, width, height) = focus.area.clip;
            let bounds = output.region(
                (x - 4.).max(left), (y - 4.).max(top),
                (x + w + 4.).min(left + width), (y + h + 4.).min(top + height),
            );
            self.border_animating = !home.reduced_motion && !home.high_contrast
                && home.intro.done && home.notice.is_none() && (home.visible || home.control_open());
            let tick = if self.border_animating { home.orbit_phase(now) } else { 0 };
            let len = elements.len();
            output.add(
                &mut elements, renderer, &mut self.focus_border, bounds, 1, false,
                Revision { frame: self.border_animating.then_some(now),
                    ..Revision::fixed(home.version, u64::from(home.high_contrast)) },
                focus.opacity, 0., |cr| focus.area.paint_border(cr, tick, home.high_contrast),
            );
            if elements.len() > len {
                elements[focus.index.min(len)..].rotate_right(1);
            }
        }
        if let Some(phase) = phase {
            let Rect(x, y, w, h) = focus.area.bounds;
            let Rect(left, top, width, height) = focus.area.clip;
            let bounds = output.region(x.max(left), y.max(top), (x + w).min(left + width), (y + h).min(top + height));
            let len = elements.len();
            output.add(
                &mut elements, renderer, &mut self.focus_sheen, bounds, 1, false,
                Revision { frame: Some(now), ..Revision::fixed(home.version, 0) },
                1., 0., |cr| focus_sheen::paint(cr, focus.area, phase, focus.opacity),
            );
            if elements.len() > len {
                elements[focus.index.min(len)..].rotate_right(1);
            }
        }
        elements
    }

    fn render_scene<R>(
        &mut self,
        home: &mut Home,
        renderer: &mut R,
        output: Output<'_>,
        layout: Layout,
        now: Instant,
        time: &str,
        minute: u64,
    ) -> Vec<CustomRenderElements<R>>
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        let size = (output.width, output.height);
        let scale = output.scale;
        let whole = output.band(0.0, layout.height);
        let mut elements = Vec::with_capacity(5);
        if let (Some(alpha), Some((message, _, revision))) = (home.banner_alpha(now), &home.banner) {
            let x = DESIGN_WIDTH - 894.;
            let y = layout.y(210.);
            let bounds = output.region(x, y, x + 840., y + 102.);
            output.add(
                &mut elements, renderer, &mut self.banner, bounds, 1, false,
                Revision::fixed(*revision, 0), alpha, -16. * (1. - alpha),
                |cr| home.paint_banner(cr, Rect(x, y, 840., 102.), message),
            );
        }
        if let Some((notice, alpha)) = home.status.volume_at(now) {
            use super::status::VolumeNotice;
            let x = DESIGN_WIDTH - VolumeNotice::WIDTH - 54.;
            let y = layout.y(115.);
            let bounds = output.region(x, y, x + VolumeNotice::WIDTH, y + VolumeNotice::HEIGHT);
            output.add(
                &mut elements, renderer, &mut self.volume_notice, bounds, 1, false,
                Revision::fixed(u64::from(notice.percent), u64::from(notice.muted)),
                if home.reduced_motion { 1. } else { alpha }, 0.,
                |cr| notice.paint(cr, x, y),
            );
        }
        if let Some((notice, alpha)) = home.status.capture_at(now) {
            use super::CaptureNotice;
            let x = (DESIGN_WIDTH - CaptureNotice::WIDTH) / 2.0;
            let y = layout.y(50.0);
            let bounds = output.region(x, y, x + CaptureNotice::WIDTH, y + CaptureNotice::HEIGHT);
            output.add(
                &mut elements, renderer, &mut self.capture_notice, bounds, 1, false,
                Revision::fixed(notice as u64, 0), if home.reduced_motion { 1.0 } else { alpha }, 0.0,
                |cr| notice.paint(cr, x, y),
            );
        }
        if !home.uses_keyboard() && home.launch.is_none() {
            return elements;
        }
        let intro = home.intro_at(now);
        // A refresh can finish past the fade. Drop the preview on navigation
        // so that an old layout can never replace interactive widgets.
        if (self.login.is_some() || self.login_preview.cards.is_some())
            && (!home.welcome_selected() || home.overlay != Overlay::None
                || (intro.is_none() && (self.login.is_none() || home.welcome_phase(now).entered > 0.)))
        {
            self.login = None;
            self.login_preview = login::Preview::default();
        }
        let version = home.version;

        if let Some((serial, alpha)) = home.launch_cover_alpha(now) {
            if let Some((key, opacity)) = home.launch_status(now) {
                output.add(
                    &mut elements, renderer, &mut self.launch_status,
                    output.band(layout.y(1480.), layout.height), 1, false,
                    Revision::fixed(serial, key), opacity, 0.,
                    |cr| home.paint_launch_status(cr, layout),
                );
            }
            let mut cover = Vec::with_capacity(1);
            let art = home.launch_art();
            output.add(
                &mut cover,
                renderer,
                &mut self.launch_cover,
                whole,
                output.backdrop_divisor(art.as_ref()),
                true,
                Revision::fixed(serial, u64::from(art.is_some())),
                alpha,
                0.0,
                |cr| visual::paint_launch_cover(cr, layout, art.as_ref()),
            );
            if let Some(CustomRenderElements::Home(element)) = cover.pop() {
                let crop = Rectangle::from_size(size.into());
                if let Some(element) = CropRenderElement::from_element(element, scale, crop) {
                    elements.push(CustomRenderElements::Cover(element));
                }
            }
            if !home.visible {
                return elements;
            }
        } else {
            self.launch_cover = None;
            self.launch_status = None;
        }

        if let Some((alpha, id)) = home.status.opacity(now, home.do_not_disturb).filter(|_| home.banner_alpha(now).is_none()) {
            let alpha = if home.reduced_motion { 1.0 } else { alpha };
            let bounds = output.region(2585.0, layout.y(207.0) - 2.0, 2840.0, layout.y(220.0) + 265.0);
            output.add(
                &mut elements,
                renderer,
                &mut self.notices,
                bounds,
                1,
                false,
                Revision::fixed(id, home.status.revision),
                alpha,
                0.0,
                |cr| home.paint_peripherals(cr, layout),
            );
        }
        let control_open = home.overlay == Overlay::Control;
        if control_open {
            let progress = home.control_progress(now);
            if home.showing_live_cards() {
                // Paint each card at its destination size once. The renderer interpolates
                // its extent and position without rerasterizing artwork during focus changes.
                let factor = f64::from(output.width) / DESIGN_WIDTH;
                let cards: Vec<_> = home.live_rects(layout, None)
                    .zip(home.live_rects(layout, Some(now))).collect();
                for ((card, Rect(_, _, w, h)), (_, Rect(x, y, width, height))) in cards {
                    let pad = 12.;
                    let raster = (((w + 2. * pad) * factor).ceil() as i32,
                                  ((h + 2. * pad) * factor).ceil() as i32);
                    let slot = &mut self.live_cards[card as usize];
                    if slot.as_ref().is_none_or(|layer| layer.raster != raster) {
                        *slot = Some(Layer::new(raster, false));
                    }
                    let layer = slot.as_mut().unwrap();
                    let dy = layout.y(34.) * (1. - progress);
                    let before = elements.len();
                    if card == super::control::LiveCard::Game {
                        if let Some(surface) = &home.control_game_surface {
                            // Leave space for the pinned goal above and its title below.
                            let bounds = Rectangle::new(
                                (((x + width * 0.05) * factor).round() as i32,
                                 ((y + dy + height * 0.13) * factor).round() as i32).into(),
                                ((width * 0.90 * factor).round() as i32,
                                 (height * 0.34 * factor).round() as i32).into(),
                            );
                            elements.extend(crate::render::game_preview(
                                renderer, surface, bounds, scale, progress as f32,
                            ));
                        }
                    }
                    let preview = elements.len() > before;
                    let detail = if card == super::control::LiveCard::Recording {
                        home.live_second()
                    } else {
                        u64::from(preview)
                    };
                    if let Err(error) = layer.upload(Revision::fixed(version, detail), |cr| {
                        cr.scale(factor, factor);
                        home.paint_live_card(cr, layout, card, Rect(pad, pad, w, h), preview)
                    }) {
                        tracing::warn!(%error, "Could not draw Control Center card");
                        continue;
                    }
                    let sx = width / w;
                    let sy = height / h;
                    output.add_element(&mut elements, renderer, layer,
                        ((x - pad * sx) * factor, (y - pad * sy + dy) * factor),
                        (f64::from(raster.0) * sx, f64::from(raster.1) * sy), progress, false, None);
                }
            } else if home.has_control_panel() {
                let progress = progress.min(home.panel_progress(now));
                if home.rail_visible() {
                    // Reuse cover textures at their largest size. During a slide
                    // only the destination rectangles and opacity change.
                    let factor = f64::from(output.width) / DESIGN_WIDTH;
                    let pixels = (f64::from(output.height) / 1080.).min(1.5 * factor);
                    let tile_height = if home.control_panel == Some(super::control::Panel::Switcher) { 394. } else { 368. };
                    let raster = ((318. * pixels).ceil() as i32, (tile_height * pixels).ceil() as i32);
                    for (i, Rect(x, y, size, _), alpha) in home.rail_tiles(layout, Some(now)) {
                        if alpha <= 0.0 { continue; }
                        let ratio = size / 294.;
                        let dy = layout.y(34.) * (1. - progress);
                        let opacity = progress * alpha;
                        let before = elements.len();
                        if let Some(surface) = home.switcher_surface(i) {
                            // The client fits between the rounded corners and logo.
                            let loc = ((x * factor).round() as i32,
                                ((y + dy + ratio * 49.) * factor).round() as i32);
                            let extent = ((size * factor).round() as i32,
                                (ratio * 170. * factor).round() as i32);
                            let bounds = Rectangle::new(loc.into(), extent.into());
                            elements.extend(crate::render::game_preview(
                                renderer, surface, bounds, scale, opacity as f32,
                            ));
                        }
                        let live = elements.len() > before;
                        // Front-to-back order keeps the focus animation behind the icon.
                        if let Some(Rect(bx, by, side, _)) = home.switcher_badge(i, Rect(x, y, size, size)) {
                            let px = (68. * pixels).ceil().max(1.) as i32;
                            let badge = match &mut self.switcher_badge {
                                Some(layer) if layer.raster == (px, px) => layer,
                                _ => self.switcher_badge.insert(Layer::new((px, px), false)),
                            };
                            if let Err(error) = badge.upload(Revision::fixed(version, home.art_revision),
                                |cr| home.paint_switcher_badge(cr, i, f64::from(px))) {
                                tracing::warn!(%error, "Could not draw Switcher badge");
                            } else {
                                output.add_element(&mut elements, renderer, badge,
                                    (bx * factor, (by + dy) * factor),
                                    (side * factor, side * factor), opacity, false, None);
                            }
                        }
                        let key = (i, home.rail_tile_key(i, live));
                        let slot = lru(&mut self.rail_covers, key, 10);
                        if slot.as_ref().is_none_or(|layer| layer.raster != raster) {
                            *slot = Some(Layer::new(raster, false));
                        }
                        let layer = slot.as_mut().unwrap();
                        if let Err(error) = layer.upload(Revision::fixed(0,home.art_revision), |cr| {
                            cr.scale(pixels,pixels);
                            cr.translate(12.,12.);
                            home.paint_rail_tile(cr, i, live)
                        }) {
                            tracing::warn!(%error, "Could not draw Control Center tile");
                            continue;
                        }
                        output.add_element(&mut elements, renderer, layer,
                            ((x - ratio*12.)*factor,(y - ratio*12. + dy)*factor),
                            (318.*ratio*factor,tile_height*ratio*factor),opacity,false,None);
                    }
                }
                let (left, right) = (480., 2340.);
                let panel = output.region(left, home.panel_top(layout), right, layout.y(1577.0));
                output.add(
                    &mut elements,
                    renderer,
                    &mut self.control_panel,
                    panel,
                    1,
                    false,
                    Revision::fixed(version, home.live_second()),
                    progress,
                    layout.y(34.0) * (1.0 - progress),
                    |cr| home.paint_control_panel(cr, layout),
                );
            }
            let dock = output.band(layout.control_top(), layout.height);
            output.add(
                &mut elements,
                renderer,
                &mut self.control,
                dock,
                1,
                false,
                Revision::fixed(version, 0),
                progress,
                layout.y(22.0) * (1.0 - progress),
                |cr| home.paint_control(cr, layout),
            );
            output.add(
                &mut elements,
                renderer,
                &mut self.control_scrim,
                output.band(layout.control_scrim_top(), layout.height),
                1,
                false,
                Revision::fixed(0, 0),
                1.0,
                0.0,
                |cr| home.paint_control_scrim(cr, layout),
            );
            // Cache only the perimeter so the clear center needs no blending.
            for (slot, edge) in self.control_vignette.iter_mut().zip(VignetteEdge::ALL) {
                let Rect(x, y, w, h) = edge.bounds(layout);
                output.add(
                    &mut elements,
                    renderer,
                    slot,
                    output.region(x, y, x + w, y + h),
                    2,
                    false,
                    Revision::fixed(0, 0),
                    progress,
                    0.0,
                    |cr| edge.paint(cr, layout),
                );
            }
            if home.panel_hides_details() {
                output.add(&mut elements,renderer,&mut self.rail_veil,whole,6,false,
                    Revision::fixed(0,0),progress.min(home.panel_progress(now)),0.,
                    |cr| home.paint_rail_veil(cr,layout));
            }
            if !home.visible {
                return elements;
            }
        }

        let output = if control_open { Output { focus: None, ..output } } else { output };

        if let Some(elapsed) = intro
            .filter(|_| !control_open)
            .and_then(|phase| phase.welcome)
        {
            self.render_welcome(
                home,
                renderer,
                &mut elements,
                output,
                layout,
                whole,
                elapsed,
            );
            return elements;
        }

        if home.visible && home.theme_menu_open() {
            output.add(
                &mut elements, renderer, &mut self.panels, whole, 1, false,
                Revision::fixed(version, 0), 1., 0.,
                |cr| home.paint_themes(cr, layout),
            );
            output.add(
                &mut elements, renderer, &mut self.hub_background, whole, 1, true,
                Revision::fixed(0, 0), 1., 0.,
                |cr| home.paint_warm_gradient(cr, layout),
            );
            return elements;
        }
        if home.visible && home.overlay == Overlay::Search && home.notice.is_none() {
            self.search.get_or_insert_with(Default::default).render(
                home, renderer, &mut elements, output, layout,
            );
            output.add(
                &mut elements, renderer, &mut self.hub_background, whole, 1, true,
                Revision::fixed(0, 0), 1., 0.,
                |cr| home.paint_warm_gradient(cr, layout),
            );
            return elements;
        }
        self.search = None;

        if home.visible && home.overlay == Overlay::Hubs {
            let progress = home.hub_progress(now);
            output.add(
                &mut elements,
                renderer,
                &mut self.panels,
                whole,
                1,
                false,
                Revision::fixed(version, 0),
                progress,
                layout.y(24.0) * (1.0 - progress),
                |cr| home.paint_hubs(cr, layout),
            );
            output.add(
                &mut elements,
                renderer,
                &mut self.hub_background,
                whole,
                output.backdrop_divisor(None),
                true,
                Revision::fixed(0, 0),
                1.0,
                0.0,
                |cr| home.paint_warm_gradient(cr, layout),
            );
            return elements;
        }

        if home.library.open && matches!(home.overlay, Overlay::None | Overlay::Control)
            && home.notice.is_none()
        {
            self.render_library(home, renderer, &mut elements, output, layout, whole, now, time, minute);
            return elements;
        }
        if !home.library.open {
            self.library_tiles.clear();
            self.library_focus = None;
            self.library_heading = None;
        }

        if home.visible && home.page == Page::Settings
            && matches!(home.overlay, Overlay::None | Overlay::Control) && home.notice.is_none()
        {
            self.render_settings(home, renderer, &mut elements, output, layout, now, time, minute);
            output.add(
                &mut elements, renderer, &mut self.hub_background, whole, 1, true,
                Revision::fixed(0, 0), 1., 0.,
                |cr| home.paint_warm_gradient(cr, layout),
            );
            return elements;
        }
        if home.page != Page::Settings && self.settings.groups.is_some() {
            self.settings = Default::default();
        }

        if !home.visible
            || (!control_open && home.overlay != Overlay::None)
            || home.page == Page::Settings
            || home.notice.is_some()
        {
            output.add(
                &mut elements,
                renderer,
                &mut self.panels,
                whole,
                1,
                home.visible,
                Revision::fixed(version, minute),
                1.0,
                0.0,
                |cr| home.paint_full(cr, layout, time, now),
            );
            return elements;
        }

        self.panels = None;
        self.welcome_word = None;
        self.welcome_particles.clear();
        let page_offset = home.activity_offset(layout, now);
        let hub = home.welcome_phase(now);
        let carousel_alpha = (1.0 - hub.entered * 1.4).max(0.0);
        let header = intro.map_or(1.0, |phase| phase.header) * carousel_alpha;
        let mut info = intro.map_or(1.0, |phase| phase.info);
        if control_open && home.showing_live_cards() {
            info *= 1. - home.control_progress(now);
        } else if control_open && home.panel_hides_details() {
            info *= 1.0 - home.panel_progress(now);
        }
        let entrance = intro.and_then(|phase| phase.entrance);
        if (intro.is_some() || self.login.is_some()) && home.welcome_selected() && !control_open {
            self.prepare_login(home, renderer, output, layout, time, minute,
                entrance.unwrap_or(visual::ENTRANCE_DURATION));
        }
        let moving = entrance.is_some()
            || home
                .carousel_motion
                .as_ref()
                .is_some_and(|motion| motion.travelling(now));
        output.add(
            &mut elements,
            renderer,
            &mut self.header,
            output.band(0.0, layout.y(213.0)),
            1,
            false,
            Revision::fixed(home.header_revision(), minute),
            header,
            page_offset,
            |cr| home.paint_header(cr, layout, time),
        );
        let index = home.selected();
        let selection = (home.page, index);
        let progress = home.carousel_motion.as_ref().map_or(1.0, |motion| {
            motion.backdrop_progress(now)
        });
        if self.current_tile.as_ref().is_some_and(|tile| tile.selection != selection) {
            let last = self.current_tile.take();
            if self.outgoing_tile.is_none() || self.last_blend >= 0.5 {
                self.outgoing_tile = last;
            }
        }
        if progress >= 1.0 || self.outgoing_tile.as_ref().is_some_and(|tile| {
            tile.selection.0 != home.page || tile.selection == selection
        }) {
            self.outgoing_tile = None;
        }
        let blend = if self.outgoing_tile.is_some() { progress } else { 1.0 };
        self.last_blend = blend;
        let opacity = info * blend * (1.0 - hub.hidden);
        if hub.entered > 0.0 {
            let chrome = opacity * hub.entered * if control_open { 1. - home.control_progress(now) } else { 1. };
            output.add(
                &mut elements, renderer, &mut self.hub_header, output.band(0., layout.height * 0.28),
                1, false, Revision::fixed(version, minute), chrome, -layout.y(42.) * (1. - hub.entered),
                |cr| home.paint_welcome_header(cr, layout, time),
            );
            output.add(
                &mut elements, renderer, &mut self.hub_footer, output.band(layout.height * 0.86, layout.height),
                1, false, Revision::fixed(home.welcome_footer_mode(), u64::from(home.swap_confirm)), chrome, layout.y(42.) * (1. - hub.entered),
                |cr| home.paint_welcome_footer(cr, layout),
            );
            output.add(
                &mut elements, renderer, &mut self.showcase_clock,
                output.region(2100., 0., DESIGN_WIDTH, layout.height * 0.19),
                1, false, Revision::fixed(0, minute), hub.clock, 0.,
                |cr| home.paint_showcase(cr, layout, time),
            );
        }
        let offset = page_offset + if control_open { 0.0 } else { layout.y(27.0) * (1.0 - info) };
        if home.activity_row(now) && opacity > 0. {
            let focused = home.activity_focus(layout);
            output.add(
                &mut elements, renderer, &mut self.activity_heading,
                output.band(layout.y(1600.), layout.y(1760.)), 1, false,
                Revision::fixed(u64::from(focused.is_some()), 0), opacity, offset,
                |cr| home.paint_activity_heading(cr, layout),
            );
            // The cards start below the output. Move the cached texture together
            // with the Play controls and place the animated border independently.
            if page_offset < 0. {
                if let Some(Rect(x,y,w,h)) = focused.filter(|r| r.1 + offset < layout.height) {
                    output.mark_focus(PlacedFocus {
                        area: focus_sheen::Area {
                            bounds: Rect(x, y+offset, w, h), border_gap: Some(0.), radius: 24.,
                            clip: Rect(0., 0., DESIGN_WIDTH, layout.height),
                        },
                        index: elements.len(), opacity,
                    });
                }
                output.add(
                    &mut elements, renderer, &mut self.activity_cards,
                    output.strip(Home::activity_bounds(layout), 0), 1, false,
                    Revision::fixed(home.activity_revision(), home.art_revision), opacity, offset,
                    |cr| home.paint_activity_cards(cr, layout),
                );
            }
        }
        let mut details = [None, None, None];
        if let Some((left, top, right, logo)) =
            (opacity > 0.0).then(|| home.info_bounds(layout)).flatten()
        {
            let key = DetailKey {
                page: home.page,
                index,
                focus: home.action_focus.min(3),
                running: home.carousel_entry(index).is_some_and(|entry| home.running_games.contains(&entry.id)),
                contrast: home.high_contrast,
                logo,
            };
            let slot = lru(&mut self.details_cache, key, 4);
            let bounds = output.region(left - 6., top, right, layout.home_controls_bottom() + 12.);
            output.add(
                &mut elements,
                renderer,
                slot,
                bounds,
                1,
                false,
                Revision::fixed(0, 0),
                opacity,
                offset,
                |cr| home.paint_info(cr, layout),
            );
            details[0] = slot.clone().map(|layer| (layer, bounds));
        }
        // Keep the ordinary first-paint fallback if no snapshot has ever
        // completed. Once visible, cards stay on screen across invalidations.
        if opacity > 0.0 {
            if home.welcome_selected() {
                // Rasterize the strip once. Translate its texture and the independent
                // focus layer together, including the portion beyond the right edge.
                let offset = if control_open {
                    // Leave room for the dock without changing the resting grid.
                    -layout.y(70.) * home.control_progress(now)
                } else {
                    offset
                } + hub.offset(layout);
                let factor = f64::from(output.width) / DESIGN_WIDTH;
                let shift = (home.welcome_offset(now) * factor).round() as i32;
                if let Some((index, rect @ Rect(x, y, w, h))) = home.welcome_focus_rect(layout) {
                    let bounds = output.strip(Rect(x - 12., y - 12., w + 24., h + 24.), shift);
                    output.add(
                        &mut elements, renderer, &mut self.welcome_focus, bounds, 1, false,
                        Revision::fixed(index as u64, u64::from(home.high_contrast) + 2 * u64::from(home.welcome_lifted())),
                        opacity, offset, |cr| {
                            cr.translate(-f64::from(shift) / factor, 0.);
                            home.paint_welcome_focus(cr, rect)
                        },
                    );
                    details[1] = self.welcome_focus.clone().map(|layer| (layer, bounds));
                }
                if hub.entered > 0. {
                    if let Some(rect) = home.recent_detail_rect(layout) {
                        output.add(
                            &mut elements, renderer, &mut self.hub_recent, output.strip(rect, shift),
                            1, false, Revision::fixed(0, 0), opacity * hub.entered, offset,
                            |cr| {
                                cr.translate(-f64::from(shift) / factor, 0.);
                                home.paint_recent_detail(cr, layout, rect)
                            },
                        );
                    }
                }
                // Keep each buffer narrower than the output even on 4K panels.
                // The ordinary game information slot is unused on Welcome.
                if let Some(rect) = home.welcome_library_rect(layout) {
                    let bounds = output.strip(rect, shift);
                    let library = login::display_slot(&mut self.welcome_library, &mut self.login_preview.library);
                    output.add(
                        &mut elements, renderer, library, bounds, 1, false,
                        Revision::fixed(0, 0), opacity, offset, |cr| {
                            cr.translate(-f64::from(shift) / factor, 0.);
                            home.paint_welcome_library(cr, layout, rect)
                        },
                    );
                    details[0] = library.clone().map(|layer| (layer, bounds));
                }
                let bounds = output.strip(home.welcome_bounds(layout), shift);
                let cards = login::display_slot(&mut self.welcome_cards, &mut self.login_preview.cards);
                output.add(
                    &mut elements, renderer, cards, bounds, 1, false,
                    Revision::fixed(0, 0), opacity, offset,
                    |cr| {
                        cr.translate(-f64::from(shift) / factor, 0.);
                        home.paint_welcome_cards(cr, layout)
                    },
                );
                details[2] = cards.clone().map(|layer| (layer, bounds));
            } else if home.library_tile_selected() && !home.entries().is_empty() {
                let Rect(x, y, w, h) = layout.preview_bounds();
                let bounds = output.region(x, y, x + w, y + h);
                let slot = &mut self.library_preview[usize::from(home.page == Page::Apps)];
                output.add(
                    &mut elements, renderer, slot, bounds, 1, false,
                    Revision::fixed(home.preview_ready_mask(), 0), opacity, offset,
                    |cr| home.paint_library_preview(cr, layout),
                );
                details[1] = slot.clone().map(|layer| (layer, bounds));
            } else if let Some(achievements) = home.carousel_achievement_progress() {
                let Rect(x, y, w, h) = Home::carousel_achievement_rect(layout);
                let bounds = output.region(x, y, x + w, y + h);
                // Distinct values need distinct buffers while both cards are visible.
                let slot = lru(&mut self.carousel_achievements, (achievements, home.high_contrast), 2);
                output.add(
                    &mut elements, renderer, slot, bounds, 1, false, Revision::fixed(0, 0),
                    opacity, offset, |cr| home.paint_carousel_achievements(cr, layout, achievements),
                );
                details[1] = slot.clone().map(|layer| (layer, bounds));
            }
        }
        if let Some(previous) = &self.outgoing_tile {
            for (layer, region) in previous.details.iter().flatten() {
                Output { focus: None, ..output }.add_element(
                    &mut elements, renderer, layer,
                    (f64::from(region.x), f64::from(region.y) + offset * f64::from(output.width) / DESIGN_WIDTH),
                    (f64::from(region.width), f64::from(region.height)),
                    info * (1.0 - blend), false, None,
                );
            }
        }
        if hub.shade > 0.0 {
            output.add(
                &mut elements, renderer, &mut self.hub_shade, whole, 8, false,
                Revision::fixed(0, 0), hub.shade, 0.,
                |cr| home.paint_welcome_shade(cr, layout),
            );
        }
        self.render_carousel(
            home,
            renderer,
            &mut elements,
            output,
            layout,
            now,
            entrance,
            moving,
            carousel_alpha,
            page_offset,
        );
        // Apps share one wave texture throughout navigation. Only the metadata fades.
        if let Some(previous) = self.outgoing_tile.as_ref().filter(|_| home.page == Page::Games) {
            output.add_element(
                &mut elements, renderer, &previous.backdrop, (0.0, 0.0),
                (f64::from(whole.width), f64::from(whole.height)),
                1.0 - blend, true, None,
            );
            if blend == 0.0 {
                return elements;
            }
        }
        // Layers are front to back. Keep the real Home wallpaper underneath
        // until the first favorite has loaded, and through the wake transition.
        if hub.clock > 0. {
            for (slot, start, surface, alpha) in home.showcase_slides(now) {
                output.add(
                    &mut elements, renderer, &mut self.showcase_slides[slot], whole,
                    output.backdrop_divisor(Some(surface)), true,
                    Revision { state: 0, frame: Some(start), detail: 0 },
                    hub.clock * alpha, 0.,
                    |cr| home.paint_welcome_backdrop(cr, layout, Some(surface)),
                );
            }
        } else {
            self.showcase_slides = [None, None];
        }
        let backdrop = if home.uses_library_backdrop() {
            self.render_library_backdrop(home, renderer, &mut elements, output, layout, whole);
            self.library_background.as_ref()
        } else if home.welcome_selected() {
            let wallpaper = home.welcome_wallpaper();
            let divisor = wallpaper.as_ref().map_or(2.0, |art| output.backdrop_divisor(Some(art)));
            output.add(
                &mut elements, renderer, &mut self.welcome_backdrop, whole, divisor, true,
                Revision::fixed(home.welcome_theme(), u64::from(wallpaper.is_some())),
                1.0, 0.0,
                |cr| home.paint_welcome_backdrop(cr, layout, wallpaper.as_ref()),
            );
            self.welcome_backdrop.as_ref()
        } else {
            let (background, hero) = home.background_art();
            let divisor = output.backdrop_divisor(background.as_ref());
            let slot = if hero {
                // Retain neighboring art for the fade, with a smaller cache at 4K.
                let large = raster_size(whole, divisor);
                let capacity = if large.0 * large.1 > 3_000_000 { 2 } else { 3 };
                lru(&mut self.hero_cache, home.game, capacity)
            } else {
                &mut self.background
            };
            output.add(
                &mut elements, renderer, slot, whole, divisor, true,
                Revision::fixed(1, u64::from(background.is_some())),
                1.0, 0.0,
                |cr| home.paint_background_art(cr, layout, background.as_ref(), hero),
            );
            slot.as_ref()
        };
        self.current_tile = backdrop.cloned().map(|backdrop| PresentedTile { selection, backdrop, details });
        elements
    }

    fn render_welcome<R>(
        &mut self,
        home: &mut Home,
        renderer: &mut R,
        elements: &mut Vec<CustomRenderElements<R>>,
        output: Output<'_>,
        layout: Layout,
        whole: Region,
        elapsed: f64,
    ) where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        let factor = f64::from(output.width) / DESIGN_WIDTH;
        self.welcome_particles
            .resize_with(home.particles.len(), Default::default);
        let particle_time = home.intro.particle_time(elapsed);
        for (index, particle, x, y, alpha) in
            visual::visible_particles(layout, particle_time, &home.particles)
        {
            let alpha = alpha * home.intro.particle_opacity(index, elapsed);
            if alpha <= 0.0 {
                continue;
            }
            let x = x * factor;
            let y = y * factor;
            let radius = particle.extent() * factor + 1.0;
            if x + radius < 0.0
                || y + radius < 0.0
                || x - radius >= f64::from(output.width)
                || y - radius >= f64::from(output.height)
            {
                continue;
            }
            let logical = (radius * 2.0 / output.scale).ceil().max(1.0) as i32;
            let physical = f64::from(logical) * output.scale;
            let side = physical.ceil() as i32 + 4;
            let center = f64::from(side) / 2.0;
            let layer = match &mut self.welcome_particles[index] {
                Some(layer) if layer.raster == (side, side) => layer,
                slot => slot.insert(Layer::new((side, side), false)),
            };
            if let Err(error) = layer.upload(Revision::fixed(0, 0), |cr| {
                cr.translate(center, center);
                cr.scale(factor, factor);
                particle.paint(cr, 0.0, 0.0, 1.0)
            }) {
                tracing::warn!(%error, "Could not paint Welcome particle");
                continue;
            }
            let left = (x - physical / 2.0).round();
            let top = (y - physical / 2.0).round();
            // Move sampling within the padded sprite so tiny particles retain
            // subpixel movement on every output scale.
            let from = Rectangle::new(
                (center + left - x, center + top - y).into(),
                (physical.round(), physical.round()).into(),
            );
            match MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                (left, top),
                &layer.buffer,
                Some(alpha as f32),
                Some(from),
                Some((logical, logical).into()),
                Kind::Unspecified,
            ) {
                Ok(element) => elements.push(CustomRenderElements::Home(element)),
                Err(error) => tracing::warn!(?error, "Could not upload Welcome particle"),
            }
        }
        let reveal = visual::welcome_reveal(elapsed);
        if reveal > 0.0 {
            let count = elements.len();
            let bounds = &mut self.welcome_word_bounds;
            let band = output.band(layout.height * 0.42, layout.height * 0.58);
            output.add(
                elements,
                renderer,
                &mut self.welcome_word,
                band,
                1,
                false,
                Revision::fixed(0, 0),
                1.0,
                0.0,
                |cr| {
                    *bounds = visual::paint_welcome_word(cr, layout, 5.0)?;
                    Ok(())
                },
            );
            if elements.len() > count {
                if let Some(CustomRenderElements::Home(word)) = elements.pop() {
                    let edge = (bounds.0 + bounds.1 * reveal) * factor;
                    let right = edge.floor() as i32;
                    let crop = Rectangle::from_size((right, output.height).into());
                    if let Some(word) = CropRenderElement::from_element(Wrap::from(word), output.scale, crop)
                    {
                        elements.push(CustomRenderElements::HomeClip(word));
                    }
                    // Blend the last column so the reveal moves smoothly even
                    // when the words advance by less than one pixel per refresh.
                    let fraction = edge.fract();
                    if reveal < 1.0 && fraction > 0.0 {
                        if let Some(layer) = &self.welcome_word {
                            let count = elements.len();
                            output.add_element(
                                elements,
                                renderer,
                                layer,
                                (f64::from(band.x), f64::from(band.y)),
                                (f64::from(band.width), f64::from(band.height)),
                                fraction,
                                false,
                                None,
                            );
                            if elements.len() > count {
                                if let Some(CustomRenderElements::Home(word)) = elements.pop() {
                                    let strip = Rectangle::new((right, 0).into(), (1, output.height).into());
                                    if let Some(word) =
                                        CropRenderElement::from_element(Wrap::from(word), output.scale, strip)
                                    {
                                        elements.push(CustomRenderElements::HomeClip(word));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        output.add(
            elements,
            renderer,
            &mut self.hub_background,
            whole,
            1,
            true,
            Revision::fixed(0, 0),
            1.0,
            0.0,
            |cr| home.paint_warm_gradient(cr, layout),
        );
    }

    fn render_library<R>(
        &mut self,
        home: &mut Home,
        renderer: &mut R,
        elements: &mut Vec<CustomRenderElements<R>>,
        output: Output<'_>,
        layout: Layout,
        whole: Region,
        now: Instant,
        time: &str,
        minute: u64,
    ) where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        let grid = Grid::new(layout, home.page);
        let count = home.library_count();
        let offset = home.library.offset_at(now);
        let library_revision = home.library.view_revision;
        let games = home.page == Page::Games;
        let factor = f64::from(output.width) / DESIGN_WIDTH;
        let side = (grid.size() * factor).round().max(1.0) as i32;
        let crop_top = (grid.top * factor).round() as i32;
        let viewport = Rectangle::new((0, crop_top).into(), (output.width, output.height - crop_top).into());

        output.add(
            elements, renderer, &mut self.header, output.band(0.0, layout.y(220.)), 1, false,
            Revision::fixed(home.header_revision(), minute), 1.0, 0.0,
            |cr| home.paint_header(cr, layout, time),
        );
        output.add(
            elements, renderer, &mut self.library_heading,
            output.band(layout.y(198.), if count == 0 { layout.height * 0.62 } else { grid.sort().1 + grid.sort().3 + 12. }), 1, false,
            Revision::fixed(home.version, library_revision), 1.0, 0.0,
            |cr| home.paint_library_heading(cr, grid),
        );
        let visible = grid.visible(count, offset);
        self.library_tiles.retain(|index, _| visible.contains(index));
        for index in visible {
            let alpha = home.library.opacity(now, index, games);
            if alpha <= 0.0 {
                continue;
            }
            let focused = home.library_focused(index);
            let Rect(x, y, _, _) = grid.cell(index, offset);
            let at = ((x * factor).round(), (y * factor).round());
            let extent = (f64::from(side), f64::from(side));
            let cell = Rect(0.0, 0.0, grid.size(), grid.size());
            if focused && !games {
                // An app has no focus-specific label or scrim. Place its border
                // directly instead of uploading an empty tile-sized texture.
                let (bounds, radius) = grid.app_outline(cell, home.high_contrast);
                let scale = extent.0 / factor / grid.size();
                let area = focus_sheen::Area {
                    bounds, radius, clip: cell, border_gap: Some(0.),
                }.map((at.0 / factor, at.1 / factor), (scale, scale));
                output.mark_focus(PlacedFocus { area, index: elements.len(), opacity: alpha });
            }
            let mut place = |layer: &Layer| {
                let last = elements.len();
                output.add_element(elements, renderer, layer, at, extent, alpha, false, None);
                if elements.len() == last {
                    return;
                }
                if let Some(target) = output.focus {
                    if let Some(mut focus) = target.get().filter(|focus| focus.index == last) {
                        let Rect(x, y, w, h) = focus.area.clip;
                        let top = y.max(grid.top);
                        focus.area.clip = Rect(x, top, w, (y + h - top).max(0.));
                        target.set((focus.area.clip.3 > 0.).then_some(focus));
                    }
                }
                if let Some(CustomRenderElements::Home(tile)) = elements.pop() {
                    if let Some(tile) = CropRenderElement::from_element(Wrap::from(tile), output.scale, viewport) {
                        elements.push(CustomRenderElements::HomeClip(tile));
                    }
                }
            };
            if focused && games {
                let ring = self.library_focus.get_or_insert_with(|| Layer::new((side, side), false));
                let revision = Revision::fixed(library_revision, 2 + 2 * index as u64 + u64::from(home.high_contrast));
                match ring.upload(revision, |cr| {
                    cr.scale(f64::from(side) / grid.size(), f64::from(side) / grid.size());
                    home.paint_library_focus(cr, grid, cell)
                }) {
                    Ok(()) => place(ring),
                    Err(error) => tracing::warn!(%error, "Could not paint library focus ring"),
                }
            }
            // Focus moves independently of the artwork and label on both pages.
            let layer = self.library_tiles.entry(index).or_insert_with(|| Layer::new((side, side), false));
            if layer.revision == Some(Revision::fixed(library_revision, 1)) {
                place(layer);
                continue;
            }
            let art_path = home.library_entry(index).unwrap().image.clone();
            let art = art_path.as_deref().and_then(|path| home.art(path));
            if let Err(error) = layer.upload(Revision::fixed(library_revision, u64::from(art.is_some())), |cr| {
                cr.scale(f64::from(side) / grid.size(), f64::from(side) / grid.size());
                home.paint_library_cell(cr, grid, cell, home.library_entry(index).unwrap(), art.as_ref())
            }) {
                tracing::warn!(%error, "Could not paint library tile");
            } else {
                place(layer);
            }
        }
        self.render_library_backdrop(home, renderer, elements, output, layout, whole);
    }

    // Keep the same texture on screen when entering or leaving either library.
    fn render_library_backdrop<R>(
        &mut self,
        home: &mut Home,
        renderer: &mut R,
        elements: &mut Vec<CustomRenderElements<R>>,
        output: Output<'_>,
        layout: Layout,
        whole: Region,
    ) where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        let wave = home.library_background();
        let divisor = if wave.is_some() {
            output.backdrop_divisor(wave.as_ref())
        } else {
            f64::from(whole.width.max(whole.height))
        };
        output.add(
            elements, renderer, &mut self.library_background, whole, divisor, true,
            Revision::fixed(0, u64::from(wave.is_some())), 1., 0.,
            |cr| Home::paint_library_background(cr, layout, wave.as_ref()),
        );
    }

    fn render_carousel<R>(
        &mut self,
        home: &mut Home,
        renderer: &mut R,
        elements: &mut Vec<CustomRenderElements<R>>,
        output: Output<'_>,
        layout: Layout,
        now: Instant,
        entrance: Option<f64>,
        moving: bool,
        opacity: f64,
        page_offset: f64,
    ) where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        if opacity <= 0. { return; }
        let count = home.carousel_count();
        let pose = home.carousel_pose(now);
        let factor = f64::from(output.width) / DESIGN_WIDTH;
        let ring_visible = home.carousel_focused() && opacity >= 1.;
        let phase = home.carousel_orbit(now);
        let page = usize::from(home.page == Page::Apps);
        let cache = &mut self.carousel_tiles[page];
        let first_frame = cache.is_empty();
        cache.resize_with(count + 1, Default::default);
        // Small incoming tiles need extra transparent texels for fractional
        // source correction. Two texels clipped their edges at 165% scale.
        const PAD: i32 = 20;
        let base = SELECTED;
        let side = ((base * factor).round() as i32).max(1);
        let tile = |home: &mut Home, slot: &mut Option<Layer>, index: usize, hidden: bool| {
            if slot.as_ref().is_some_and(|layer| layer.revision == Some(Revision::fixed(1, 0))) {
                return Ok(true);
            }
            let ready = match home.carousel_entry(index) {
                Some(entry) if entry.image.is_none() => true,
                entry => {
                    let icon = entry.and_then(|entry| entry.image.clone())
                        .unwrap_or_else(|| home.asset("icons/game-library.png"));
                    if hidden {
                        // Never request a file or paint a placeholder speculatively.
                        home.art.get(&icon).is_some_and(Option::is_some)
                    } else {
                        home.art(&icon).is_some()
                    }
                }
            };
            if hidden && !ready { return Ok(false); }
            let layer = slot.get_or_insert_with(|| Layer::new((side + 2 * PAD, side + 2 * PAD), false));
            layer.upload(Revision::fixed(u64::from(ready), 0), |cr| {
                cr.translate(f64::from(PAD), f64::from(PAD));
                cr.scale(f64::from(side) / base, f64::from(side) / base);
                let entry = home.carousel_entry(index).cloned();
                home.paint_tile_body(cr, Rect(0.0, 0.0, base, base), entry.as_ref(), 0.0)
            })?;
            Ok::<_, cairo::Error>(true)
        };
        // Reuse the tile artwork as it scales. Keep game titles in their own
        // cached layer so the moving focus border does not redraw the text.
        let layer_start = elements.len();
        let mut focus_tiles = Vec::new();
        for (index, Rect(x, y, size, _), grow) in layout.tiles(pose, count, entrance) {
            let y = y + page_offset;
            let rect = Rect(x, y, size, size);
            if ring_visible && index == home.selected() {
                output.mark_focus(PlacedFocus {
                    area: focus_sheen::Area {
                        bounds: rect,
                        border_gap: None,
                        radius: 34.,
                        clip: Rect(0., 0., DESIGN_WIDTH, layout.height),
                    },
                    index: layer_start,
                    opacity: grow,
                });
            }
            let entry = home.carousel_entry(index);
            if index == home.selected() {
                if let Some(title) = home.carousel_title(index) {
                    let (x, y, alpha) = visual::carousel_title_position(rect, grow);
                    if alpha > 0.0 {
                        let width = (visual::CAROUSEL_TITLE_WIDTH * factor).ceil() as i32;
                        let height = (visual::CAROUSEL_TITLE_HEIGHT * factor).ceil() as i32;
                        let layer = self.carousel_title.get_or_insert_with(|| Layer::new((width, height), false));
                        match layer.upload(Revision::fixed(index as u64, page as u64), |cr| {
                            cr.scale(factor, factor);
                            visual::paint_carousel_title(cr, title, (0.0, 0.0), 1.0);
                            Ok(())
                        }) {
                            Ok(()) => output.add_element(
                                elements, renderer, layer, (x * factor, y * factor),
                                (f64::from(width), f64::from(height)), alpha * opacity, false, None,
                            ),
                            Err(error) => tracing::warn!(%error, "Could not paint carousel title"),
                        }
                    }
                }
            }
            // On rapid reversals several tiles can retain tiny amounts of
            // growth long after their focus stroke has become invisible.
            if ring_visible && grow > 0.01 {
                focus_tiles.push((index, rect, grow));
                if entry.is_none() {
                    continue;
                }
            }
            if let Err(error) = tile(home, &mut cache[index], index, false) {
                tracing::warn!(%error, "Could not paint carousel tile");
                continue;
            }
            let Some(layer) = cache[index].as_ref() else { continue };
            let (x, y, extent) = (x * factor, y * factor, size * factor);
            let (left, top) = (x.round(), y.round());
            // Match the physical destination produced by add_element. Adjust
            // both source edges so rounding the destination does not stretch
            // the artwork by a pixel on alternating frames.
            let logical_side = (extent / output.scale).round().max(1.0);
            let physical_side = (logical_side * output.scale).round();
            let texels_per_pixel = f64::from(side) / extent;
            let pad = f64::from(PAD);
            let sample_edge = |delta: f64| (delta * texels_per_pixel).clamp(0.5 - pad, pad - 0.5);
            let source_left = pad + sample_edge(left - x);
            let source_top = pad + sample_edge(top - y);
            let source_right = pad + f64::from(side) + sample_edge(left + physical_side - x - extent);
            let source_bottom = pad + f64::from(side) + sample_edge(top + physical_side - y - extent);
            let source = Rectangle::new(
                (source_left, source_top).into(),
                (source_right - source_left, source_bottom - source_top).into(),
            );
            output.add_element(
                elements,
                renderer,
                layer,
                (left, top),
                (extent, extent),
                opacity,
                false,
                Some(source),
            );
        }
        // Use the stagger between arrivals to import one ready cover ahead
        // of time. Leave the very first wallpaper frame free of tile work.
        if entrance.is_some() && !first_frame {
            for (index, slot) in cache.iter_mut().enumerate() {
                if slot.is_none() && matches!(tile(home, slot, index, true), Ok(true)) {
                    if let Some(layer) = slot { layer.prime(renderer); }
                    break;
                }
            }
        }
        let Some((_, Rect(x, y, size, _), _)) = focus_tiles.first().copied() else {
            return;
        };
        let (left, top, right, bottom) = focus_tiles.iter().skip(1).fold(
            (x, y, x + size, y + size),
            |(left, top, right, bottom), (_, Rect(x, y, size, _), _)| {
                (left.min(*x), top.min(*y), right.max(x + size), bottom.max(y + size))
            },
        );
        let mut region = output.region(left - 16., top - 16., right + 16., bottom + 16.);
        let aligned_width = ((region.width + 127) / 128 * 128).min(output.width);
        region.x = region.x.min(output.width - aligned_width);
        region.width = aligned_width;
        let aligned_height = ((region.height + 63) / 64 * 64).min(output.height);
        region.y = region.y.min(output.height - aligned_height);
        region.height = aligned_height;
        let focus_start = elements.len();
        output.add(
            elements,
            renderer,
            &mut self.carousel_focus,
            region,
            1,
            false,
            Revision {
                state: home.version,
                frame: moving.then_some(now),
                detail: home.art_revision.rotate_left(16) ^ phase.unwrap_or_default(),
            },
            1.0,
            0.0,
            |cr| {
                for (index, rect, ring) in focus_tiles {
                    if home.carousel_entry(index).is_none() {
                        home.paint_tile_body(cr, rect, None, ring)?;
                    }
                    home.paint_tile_focus(cr, rect, ring, phase)?;
                }
                Ok(())
            },
        );
        elements[layer_start..].rotate_left(focus_start - layer_start);
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use smithay::{backend::renderer::{element::Element, pixman::PixmanRenderer}, input::keyboard::Keysym};
    use std::time::Duration;

    // Rasterize the retained layers as well as checking the timing model. Set
    // PS5_WC_FRAME_DIR to keep an ordered sequence for side-by-side review.
    #[test]
    #[ignore = "requires surfaceless EGL and the local catalog"]
    fn greeter_entrance_frames_keep_a_complete_backdrop() {
        use smithay::backend::renderer::{
            utils::draw_render_elements, Bind, ExportMem, Frame, Offscreen,
        };
        use smithay::backend::{
            egl::{native::EGLSurfacelessDisplay, EGLContext, EGLDisplay},
            renderer::gles::{GlesRenderbuffer, GlesRenderer},
        };
        let display = unsafe { EGLDisplay::new(EGLSurfacelessDisplay) }.unwrap();
        let context = EGLContext::new(&display).unwrap();
        let mut renderer = unsafe { GlesRenderer::new(context) }.unwrap();
        let size = (960, 540);
        let format = Fourcc::Abgr8888;
        let mut buffer: GlesRenderbuffer = renderer.create_buffer(format, size.into()).unwrap();
        let mut target = renderer.bind(&mut buffer).unwrap();
        let mut home = Home::new();
        home.load_welcome_preview();
        home.intro.done = false;
        home.intro.greeter_entrance = true;
        home.reduced_motion = false;
        home.do_not_disturb = false;
        let start = Instant::now();
        home.begin_greeter_entrance(start);
        let mut scene = Scene::default();
        let dir = std::env::var_os("PS5_WC_FRAME_DIR").map(std::path::PathBuf::from);
        let last_frame = (home.intro.end() * 60.).ceil() as usize;
        for n in 0..=last_frame {
            let now = start + Duration::from_secs_f64(n as f64 / 60.);
            home.advance_intro(now);
            let layers = scene.render(&mut home, &mut renderer, size, 1., now, "10:24", 0);
            let damage = [Rectangle::from_size(size.into())];
            let mut frame = renderer.render(&mut target, size.into(), Transform::Normal).unwrap();
            frame.clear([0., 0., 0., 0.].into(), &damage).unwrap();
            draw_render_elements::<GlesRenderer, _, _>(&mut frame, 1., &layers, &damage).unwrap();
            let _ = frame.finish().unwrap();
            let map = renderer.copy_framebuffer(&target, Rectangle::from_size(size.into()), format).unwrap();
            let pixels = renderer.map_texture(&map).unwrap();
            assert!(pixels.chunks_exact(4).all(|p| p[3] == 255), "gap at frame {n}");
            assert!(pixels.chunks_exact(4).any(|p| p[0] > 32), "black frame {n}");
            if let Some(dir) = &dir {
                let mut bgra = pixels.to_vec();
                for pixel in bgra.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }
                let image = ImageSurface::create_for_data(
                    bgra, Format::ARgb32, size.0, size.1, size.0 * 4,
                ).unwrap();
                let mut file = std::fs::File::create(dir.join(format!("entry-{n:03}.png"))).unwrap();
                image.write_to_png(&mut file).unwrap();
            }
        }
    }

    #[test]
    #[ignore = "measure login texture preparation with surfaceless EGL and the local catalog"]
    fn login_frame_cost() {
        use smithay::backend::{egl::{native::EGLSurfacelessDisplay, EGLContext, EGLDisplay}, renderer::gles::GlesRenderer};
        let display = unsafe { EGLDisplay::new(EGLSurfacelessDisplay) }.unwrap();
        let context = EGLContext::new(&display).unwrap();
        let mut renderer = unsafe { GlesRenderer::new(context) }.unwrap();
        let mut home = Home::new();
        home.load_welcome_preview();
        if let Some(install) = home.preload_wallpaper() {
            install(&mut home);
        }
        // The runtime has a worker for file reads. Keep them out of the frame measurement.
        let mut paths: Vec<_> = home.games.iter().take(super::super::GAME_LIMIT)
            .flat_map(|game| [game.image.clone(), game.logo.clone()]).flatten().collect();
        paths.extend(home.last_capture.clone());
        paths.push(home.profile.clone());
        paths.extend(["icons/search.png", "icons/settings.png", "icons/game-library.png",
            "ui/status_notice_microphone_icon.png"].map(|path| home.asset(path)));
        for path in paths { let _ = home.art(&path); }
        home.intro.done = false;
        home.intro.greeter_entrance = true;
        home.reduced_motion = false;
        let mut scene = Scene::default();
        let start = Instant::now();
        home.begin_greeter_entrance(start);
        let mut costs = vec![];
        for frame in 0..=432 {
            let now = start + Duration::from_secs_f64(frame as f64 / 120.);
            let t = Instant::now();
            home.advance_intro(now);
            // A controller/Steam snapshot can arrive while the cards are fading in.
            if frame == 380 {
                home.status.controller = !home.status.controller;
                scene.invalidate_welcome_cards();
            }
            let layers = scene.render(&mut home, &mut renderer, (2880, 1800), 1.65, now, "12:30", 0);
            let cost = t.elapsed();
            if frame > 0 { costs.push((cost, frame)); }
            if frame == 6 {
                assert_eq!(layers.len(), 1, "preparing covers must not reveal them");
                assert!(scene.carousel_tiles[0][0].is_some());
            }
            if frame == 190 { assert!(scene.header.is_some()); }
            if frame == 357 { assert!(scene.welcome_cards.is_some()); }
            if frame == 380 {
                assert!(scene.welcome_cards.is_none(), "late refresh must stay off the render thread");
                assert!(scene.current_tile.as_ref().unwrap().details[2].is_some());
            }
            // Pace the worker against real elapsed time. Only the scene
            // preparation above is measured, never waiting or display scanout.
            let next = now + Duration::from_secs_f64(1. / 120.);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            if matches!(frame, 0 | 380) || cost > Duration::from_millis(3) {
                eprintln!("frame {frame} layers {} {cost:?}", layers.len());
            }
        }
        assert!(scene.login_preview.cards.is_none() && scene.welcome_cards.is_some());
        costs.sort_unstable();
        eprintln!("median {:?}, p99 {:?}, worst {:?}", costs[216], costs[427], costs[431]);
    }

    #[test]
    fn showcase_keeps_the_same_wallpaper_and_restores_widgets_after_wake() {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.intro.notices = false;
        home.reduced_motion = true;
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut scene = Scene::default();
        let mut frame = |home: &mut Home| {
            let layers = scene.render(home, &mut renderer, (1280, 800), 1., Instant::now(), "18:48", 0);
            let backdrop = layers.last().unwrap();
            (layers.len(), backdrop.id().clone(), backdrop.current_commit())
        };
        home.press(Keysym::Down);
        let entered = frame(&mut home);
        home.press(Keysym::F9);
        let clock = frame(&mut home);
        assert_eq!(clock.0, 2, "only the clock and wallpaper");
        assert!(entered.0 > clock.0);
        assert_eq!((&entered.1, entered.2), (&clock.1, clock.2));
        assert!(matches!(home.press(Keysym::Return), super::super::HomeAction::None));
        assert_eq!(entered, frame(&mut home));
    }

    #[test]
    fn welcome_focus_reuses_card_pixels_until_the_data_changes() {
        let mut home = Home::new();
        home.intro.done = true;
        home.intro.notices = false;
        let now = Instant::now();
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut cards = |home: &mut Home| {
            let mut scene = std::mem::take(&mut home.scene);
            let layers = scene.render(home, &mut renderer, (1280, 800), 1., now, "18:48", 0);
            let size = scene.welcome_cards.as_ref().unwrap().raster;
            home.scene = scene;
            let layer = layers.iter().find(|layer| layer.geometry(1.0.into()).size == size.into()).unwrap();
            (layer.id().clone(), layer.current_commit())
        };
        let first = cards(&mut home);
        home.press(Keysym::Down);
        assert_eq!(first, cards(&mut home));
        home.press(Keysym::Right);
        assert_eq!(first, cards(&mut home));
        home.update_controller(1, Some(73));
        let updated = cards(&mut home);
        assert_ne!(first, updated);
        home.update_controller(1, Some(73));
        assert_eq!(updated, cards(&mut home));
    }

    #[test]
    fn libraries_share_the_wave_backdrop_and_move_only_the_app_ring() {
        let mut home = Home::new_before_catalog();
        home.root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(home.library_background().is_some());
        home.intro.done = true;
        home.intro.notices = false;
        home.reduced_motion = true;
        home.install_catalog(vec![], (0..3).map(|i| super::super::Entry {
            id: i.to_string(), label: format!("App {i}"), image: None,
            hero: None, logo: None, description: None,
        }).collect());
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut scene = Scene::default();
        let mut frame = |home: &mut Home| {
            let elements = scene.render(home, &mut renderer, (1280, 720), 1., Instant::now(), "12:34", 0);
            elements.iter().map(|e| (e.id().clone(), e.current_commit(), e.geometry(1.0.into()))).collect::<Vec<_>>()
        };
        home.open_page(Page::Settings);
        let settings = frame(&mut home);
        home.open_page(Page::Games);
        home.set_selected(home.carousel_count());
        let game_tile = frame(&mut home);
        home.library.open = true;
        home.refresh_library_view();
        let games = frame(&mut home);
        assert_eq!(game_tile.last(), games.last());
        assert_ne!(settings.last(), games.last());
        home.open_page(Page::Apps);
        let ordinary_app = frame(&mut home);
        home.set_selected(home.carousel_count());
        let app_tile = frame(&mut home);
        assert_eq!(ordinary_app.last(), app_tile.last());
        // The cover stack has its own texture independent of the button highlights.
        let output = Output { width: 1280, height: 720, scale: 1., focus: None };
        let Rect(x, y, w, h) = Layout { height: 1620. }.preview_bounds();
        let bounds = output.region(x, y, x + w, y + h);
        let preview = app_tile.iter().find(|(_, _, rect)| {
            rect.size == (bounds.width, bounds.height).into() && rect.loc.x == bounds.x
        }).expect("app preview");
        for key in [Keysym::Down, Keysym::Right, Keysym::Escape] {
            home.press_inner(key);
            assert!(frame(&mut home).contains(preview));
        }
        home.open_library();
        let before = frame(&mut home);
        assert_eq!(app_tile.last(), before.last());
        assert_eq!(games.last(), before.last());
        assert_eq!(before.last().unwrap().2.size, (1280, 720).into());
        home.press_inner(Keysym::Right);
        let after = frame(&mut home);
        assert_eq!(before.last(), after.last());
        // At 1280 pixels wide the 456-unit tiles and their focus layer are 203 pixels.
        let tiles: Vec<_> = before.iter().filter(|(_, _, rect)| rect.size.w == 203).collect();
        assert_eq!(tiles.len(), 4);
        let mut moved = 0;
        for (id, commit, geometry) in tiles {
            let (_, updated, position) = after.iter().find(|(candidate, ..)| candidate == id).unwrap();
            if geometry == position {
                assert_eq!(commit, updated, "moving the border must not repaint app tiles");
            } else {
                moved += 1;
            }
        }
        assert_eq!(moved, 1);
        let wave = scene.library_background.as_ref().unwrap();
        assert_eq!(wave.raster, (1280, 720));
        assert!(wave.opaque);
    }

    #[test]
    fn activities_and_play_slide_as_one_cached_page() {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.intro.notices = false;
        home.reduced_motion = false;
        home.games = vec![super::super::Entry {
            id: "42".into(), label: "Game".into(), image: None,
            hero: None, logo: None, description: None,
        }];
        home.game = 1;
        home.press_inner(Keysym::Down);
        home.press_inner(Keysym::Down);
        let start = Instant::now();
        let mut scene = Scene::default();
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut frame = |home: &mut Home, ms| {
            let layers = scene.render(home, &mut renderer, (1280, 720), 1.,
                start + Duration::from_millis(ms), "12:34", 0);
            layers.iter().map(|e| (e.id().clone(), e.current_commit(), e.geometry(1.0.into())))
                .collect::<Vec<_>>()
        };
        let mid = frame(&mut home, 220);
        let end = frame(&mut home, 500);
        assert_eq!(mid.last(), end.last(), "keep the wallpaper fixed");
        let moved: Vec<_> = mid.iter().filter_map(|(id, commit, rect)| {
            let (_, later, pos) = end.iter().find(|(other, ..)| other == id)?;
            if rect.loc.y == pos.loc.y { return None; }
            assert_eq!(commit, later, "scroll cached content without painting");
            Some(rect.loc.y - pos.loc.y)
        }).collect();
        assert!(moved.len() >= 3, "Play, heading and cards must all move");
        assert!(moved.iter().all(|delta| (delta - moved[0]).abs() <= 1));
        home.press_inner(Keysym::Right);
        let next = frame(&mut home, 520);
        let cards = end.iter().find(|(_, _, r)| r.size.w > 1000 && (225..240).contains(&r.size.h)).unwrap();
        assert!(next.contains(cards), "changing focus must reuse card pixels");
    }

    #[test]
    fn create_layer_includes_both_end_tiles_and_their_focus_rings() {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.visible = false;
        home.toggle_control();
        home.open_create();
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut scene = Scene::default();
        for key in [Keysym::Left, Keysym::Right] {
            for _ in 0..5 { home.press_gamepad(key); }
            let now = Instant::now() + Duration::from_secs(1);
            scene.render(&mut home, &mut renderer, (1920, 1080), 1., now, "12:34", 0);
            let panel = scene.control_panel.as_ref().unwrap();
            // Test the actual cached outline rather than assuming a fixed
            // panel width. The Create strip now fits the Music frame.
            let Rect(x, y, w, h) = panel.focus.unwrap().border_bounds().unwrap();
            let (width, height) = (f64::from(panel.raster.0), f64::from(panel.raster.1));
            assert!(w > 100. && h > 100.);
            assert!(x >= 3. && y >= 3. && x + w <= width - 3. && y + h <= height - 3.);
            if key == Keysym::Left {
                assert!(x + w < width / 3.);
            } else {
                assert!(x > width * 2. / 3.);
            }
        }
    }

    #[test]
    fn music_repositions_cached_covers_when_navigating_with_the_gamepad() {
        let mut home = Home::new_before_catalog();
        home.root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        home.intro.done = true;
        home.intro.notices = false;
        home.visible = false;
        home.reduced_motion = false;
        home.toggle_control();
        home.preview_music(false);
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut scene = Scene::default();
        let mut frame = |home: &mut Home, now| {
            let layers = scene.render(home, &mut renderer, (1920, 1080), 1., now, "12:34", 0);
            layers.iter().map(|e| (e.id().clone(), e.current_commit(), e.geometry(1.0.into())))
                .collect::<Vec<_>>()
        };
        let initial = frame(&mut home, Instant::now() + Duration::from_secs(1));
        let selected_width = (318_f64 * 0.85).round() as i32;
        assert_eq!(initial.iter().filter(|(_, _, r)| r.size.w == selected_width).count(), 1);
        home.press_gamepad(Keysym::Right);
        let now = Instant::now();
        assert!(home.rail_moving(now));
        let moving = frame(&mut home, now + Duration::from_millis(50));
        let settled = frame(&mut home, now + Duration::from_millis(400));
        let focused = settled.iter().find(|(_, _, r)| r.size.w == selected_width).unwrap();
        let earlier = moving.iter().find(|e| e.0 == focused.0).unwrap();
        assert_eq!(earlier.1, focused.1);
        assert!(earlier.2.size.w < focused.2.size.w);
        assert_eq!(scene.rail_covers.len(), 6);
    }

    #[test]
    fn apps_reuse_one_wave_throughout_navigation_and_games_still_fade() {
        let mut home = Home::new_before_catalog();
        home.root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        home.intro.done = true;
        home.intro.notices = false;
        home.reduced_motion = false;
        let entry = super::super::Entry {
            id: "1".into(), label: "App".into(), image: None,
            hero: None, logo: None, description: None,
        };
        let mut second = entry.clone();
        second.id = "2".into();
        home.install_catalog(vec![entry.clone()], vec![entry, second]);
        home.open_page(Page::Apps);
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut scene = Scene::default();
        let start = Instant::now();
        let mut backgrounds = |home: &mut Home, ms| {
            let layers = scene.render(home, &mut renderer, (1280, 720), 1.,
                start + Duration::from_millis(ms), "12:34", 0);
            layers.iter().filter(|e| e.geometry(1.0.into()).size == (1280, 720).into())
                .map(|e| (e.id().clone(), e.current_commit())).collect::<Vec<_>>()
        };
        let apps = backgrounds(&mut home, 0);
        assert_eq!(apps.len(), 1);
        for (ms, index) in [(0, 1), (800, 2), (1600, 1), (2400, 0)] {
            home.select_tile(index, start + Duration::from_millis(ms));
            for dt in [0, 200, 475, 750] {
                assert_eq!(backgrounds(&mut home, ms + dt), apps);
            }
        }
        home.open_page(Page::Games);
        home.set_selected(1);
        let game = backgrounds(&mut home, 3200);
        assert_eq!(game.len(), 1);
        assert_ne!(game, apps);
        home.select_tile(home.carousel_count(), start + Duration::from_millis(3300));
        assert_eq!(backgrounds(&mut home, 3500), game);
        assert_eq!(backgrounds(&mut home, 3775), [game[0].clone(), apps[0].clone()]);
        assert_eq!(backgrounds(&mut home, 4050), apps);
    }

    #[test]
    fn search_keeps_unaffected_results_and_backdrop_when_moving_focus() {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.intro.notices = false;
        home.reduced_motion = true;
        home.games = (0..10).map(|i| super::super::Entry {
            id: i.to_string(), label: format!("Game {i}"), image: None,
            hero: None, logo: None, description: None,
        }).collect();
        home.open_search();
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut scene = Scene::default();
        let mut frame = |home: &mut Home| {
            let elements = scene.render(home, &mut renderer, (1280,720), 1., Instant::now(), "12:34", 0);
            elements.iter().map(|e| (e.id().clone(), e.current_commit())).collect::<Vec<_>>()
        };
        let before = frame(&mut home);
        assert_eq!(before.len(), 11); // header, border, eight results, background
        home.press_inner(Keysym::Right);
        let after = frame(&mut home);
        // The border is interleaved immediately ahead of its result.
        assert_eq!(before[1].0, after[2].0);
        assert_ne!(before[2], after[1]);
        assert_ne!(before[3], after[3]);
        assert_eq!(before[4..], after[4..]);
        home.press_inner(Keysym::Menu);
        let keys = frame(&mut home);
        home.press_inner(Keysym::Right);
        let moved = frame(&mut home);
        assert_ne!(keys[0], moved[0]);
        assert_ne!(keys[1], moved[1]); // The key fill moves with its border.
        assert_eq!(keys[2..], moved[2..]); // Grid, header, results and background are unchanged.
        home.press_inner(Keysym::Menu);
        home.press_inner(Keysym::Down);
        home.press_inner(Keysym::Down);
        assert_eq!(frame(&mut home).len(), 5); // header, border, two results, background
    }

    #[test]
    fn welcome_pan_moves_cached_layers_and_keeps_the_focus_in_view() {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.reduced_motion = false;
        home.intro.notices = false;
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut scene = Scene::default();
        let mut snapshot = |home: &mut Home, now| {
            let layers = scene.render(home, &mut renderer, (1920, 1080), 1., now, "18:48", 0);
            let find = |layer: &Layer| {
                let element = layers.iter().find(|item| {
                    item.geometry(1.0.into()).size == layer.raster.into()
                }).unwrap();
                (element.id().clone(), element.current_commit(), element.geometry(1.0.into()).loc.x)
            };
            (find(scene.welcome_cards.as_ref().unwrap()), find(scene.welcome_library.as_ref().unwrap()))
        };
        for key in [Keysym::Down, Keysym::Right, Keysym::Right] {
            home.press_welcome(key);
        }
        let (start, peek) = snapshot(&mut home, Instant::now());
        home.press_welcome(Keysym::Right);
        let now = Instant::now();
        let (_, midway) = snapshot(&mut home, now + Duration::from_millis(80));
        let (end, library) = snapshot(&mut home, now + Duration::from_millis(400));
        assert_eq!((start.0, start.1), (end.0, end.1));
        assert_eq!((peek.0, peek.1), (library.0, library.1));
        assert!(peek.2 > midway.2 && midway.2 > library.2);
        assert_eq!((start.2, peek.2, end.2, library.2), (180, 1782, -350, 1252));
    }

    #[test]
    fn greeter_entry_shows_the_welcome_wallpaper_before_the_controls() {
        use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};

        let first = Instant::now();
        let ready = first + Duration::from_secs(4);
        let mut home = Home::new_before_catalog();
        home.intro.done = false;
        home.intro.greeter_entrance = true;
        home.do_not_disturb = true;
        home.status.controller = true;
        let output = Output::new("test".into(), PhysicalProperties {
            size: (300, 190).into(), subpixel: Subpixel::Unknown, make: String::new(), model: String::new(),
        });
        output.change_current_state(Some(Mode { size: (1280, 800).into(), refresh: 120_000 }), None, None, None);
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut at = |home: &mut Home, time| home.render(&mut renderer, &output, true, time);
        let starting = at(&mut home, first);
        assert_eq!(starting.len(), 1);
        assert!(matches!(starting[0], CustomRenderElements::Home(_)));

        home.load_catalog();
        home.begin_greeter_entrance(ready);
        let late_vblank = at(&mut home, first + Duration::from_millis(8));
        assert_eq!(late_vblank.len(), 1);
        let wallpaper_only = at(&mut home, ready + Duration::from_millis(60));
        assert_eq!(wallpaper_only.len(), 1);
        assert_eq!(starting[0].id(), wallpaper_only[0].id());
        assert!(!home.intro.home_cue);

        let carousel = at(&mut home, ready + Duration::from_millis(700));
        assert!(carousel.len() > 1);
        assert_eq!(carousel.last().unwrap().id(), wallpaper_only[0].id());
        assert!(home.intro.home_cue);
        at(&mut home, ready + Duration::from_millis(1360));
        assert!(!home.intro.notices);
        at(&mut home, ready + Duration::from_millis(1380));
        assert!(home.intro.notices);
        assert!(home.status.login_visible(ready + Duration::from_millis(1500)));
        let notices = at(&mut home, ready + Duration::from_millis(2900));
        let with_cards = at(&mut home, ready + Duration::from_millis(3400));
        assert!(with_cards.len() > notices.len());
        assert_eq!(with_cards.last().unwrap().id(), wallpaper_only[0].id());
    }

    #[test]
    fn focus_wave_updates_only_the_outline_between_sheen_sweeps() {
        let mut home = Home::new_before_catalog();
        home.intro.done = true;
        home.reduced_motion = false;
        home.high_contrast = false;
        let start = Instant::now();
        home.orbit_started = start;
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut scene = Scene::default();
        let mut check = |home: &mut Home, moving: bool| {
            let mut frame = |ms| {
                let layers = scene.render(home, &mut renderer, (1280, 800), 1.,
                    start + Duration::from_millis(ms), "12:34", 0);
                assert_eq!(scene.border_animating, moving);
                layers.iter().map(|layer| (layer.id().clone(), layer.current_commit()))
                    .collect::<Vec<_>>()
            };
            let before = frame(1000);
            let after = frame(1016);
            assert_eq!(before.len(), after.len());
            let mut dirty = 0;
            for ((a, old), (b, new)) in before.iter().zip(&after) {
                assert_eq!(a, b);
                dirty += usize::from(old != new);
            }
            assert_eq!(dirty, usize::from(moving));
        };
        home.open_page(Page::Settings);
        check(&mut home, true);
        home.reduced_motion = true;
        check(&mut home, false);
        home.reduced_motion = false;
        home.high_contrast = true;
        check(&mut home, false);
        home.high_contrast = false;
        home.open_search();
        check(&mut home, true);
        home.open_search_keyboard();
        check(&mut home, true);
    }

    #[test]
    fn focus_sheen_repeats_only_over_the_active_layer() {
        let first = Instant::now();
        let mut home = Home::new();
        home.intro.done = true;
        home.orbit_started = first;
        home.reduced_motion = false;
        home.high_contrast = false;
        let mut scene = Scene::default();
        let mut renderer = PixmanRenderer::new().unwrap();
        let mut render = |home: &mut Home, millis| {
            scene.render(
                home, &mut renderer, (1280, 800), 1.0,
                first + Duration::from_millis(millis), "18:48", 0,
            )
        };

        // Check both the carousel (where the artwork and its focus ring are
        // layered separately) and a Settings row (where the focus is cached).
        for page in [Page::Games, Page::Apps, Page::Settings] {
            home.page = page;
            home.changed();
            let resting = render(&mut home, 2000);
            let sweep = render(&mut home, 5050);
            let repeat = render(&mut home, 11050);
            assert_eq!(sweep.len(), resting.len() + 1, "page {page:?}");
            assert_eq!(repeat.len(), sweep.len());
            let sheen = sweep.iter().find(|element| {
                !resting.iter().any(|base| base.id() == element.id())
            }).unwrap();
            assert!(repeat.iter().any(|element| element.id() == sheen.id()));
            assert!(sweep.iter().any(|element| element.id() == resting.last().unwrap().id()));
        }

        home.reduced_motion = true;
        let reduced = render(&mut home, 17050);
        assert_eq!(reduced.len(), render(&mut home, 18000).len());
    }

}
