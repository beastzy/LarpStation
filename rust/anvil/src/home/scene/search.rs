//! Keep result art on the GPU across cursor and on-screen keyboard movements.
use super::{
    CustomRenderElements, Home, ImportAll, ImportMem, Layer, Layout, Output, Rect, Renderer, Revision,
};
use crate::home::{search_cell, SearchTab, DESIGN_WIDTH, GRID_CAPACITY, HEIGHT, WIDTH};
use std::path::PathBuf;

#[derive(Debug, Default)]
struct ResultTile {
    content: Option<(String, Option<PathBuf>)>,
    ready: bool,
    revision: u64,
    layer: Option<Layer>,
}

#[derive(Debug, Default)]
pub(super) struct SearchLayers {
    header: Option<Layer>,
    keys: Option<Layer>,
    tiles: [ResultTile; GRID_CAPACITY],
    version: Option<u64>,
    count: usize,
}

impl SearchLayers {
    pub(super) fn render<R>(
        &mut self,
        home: &mut Home,
        renderer: &mut R,
        elements: &mut Vec<CustomRenderElements<R>>,
        output: Output<'_>,
        layout: Layout,
    ) where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        let first = home.search_selection / GRID_CAPACITY * GRID_CAPACITY;
        if self.version != Some(home.version) {
            let results = home.search_indices();
            self.count = results.len();
            for (i, tile) in self.tiles.iter_mut().enumerate() {
                let Some(&index) = results.get(first + i) else {
                    *tile = ResultTile::default();
                    continue;
                };
                let content = home.search_result(index);
                let ready = content
                    .1
                    .as_ref()
                    .is_some_and(|p| matches!(home.art.get(p), Some(Some(_))));
                if tile.content.as_ref() != Some(&content) || ready != tile.ready {
                    tile.content = Some(content);
                    tile.ready = ready;
                    tile.revision = tile.revision.wrapping_add(1);
                }
            }
            self.version = Some(home.version);
        }
        let sx = DESIGN_WIDTH / WIDTH;
        let sy = layout.height / HEIGHT;
        let keyboard = home.search_keyboard.is_some();
        let bounds = if keyboard {
            output.region(697. * sx, 143. * sy, 1215. * sx, 479. * sy)
        } else {
            output.region(1084. * sx, 92. * sy, 1170. * sx, 132. * sy)
        };
        output.add(
            elements,
            renderer,
            &mut self.keys,
            bounds,
            1,
            false,
            Revision::fixed(if keyboard { home.version } else { 0 }, u64::from(keyboard)),
            1.,
            0.,
            |cr| {
                cr.scale(sx, sy);
                home.paint_search_keys(cr)
            },
        );
        let bottom = if self.count == 0 { 275. } else { 145. };
        output.add(
            elements,
            renderer,
            &mut self.header,
            output.band(25. * sy, bottom * sy),
            1,
            false,
            Revision::fixed(home.version, 0),
            1.,
            0.,
            |cr| {
                cr.scale(sx, sy);
                home.paint_search_header(cr, self.count)
            },
        );
        let apps = home.search_page == SearchTab::Apps;
        for (i, tile) in self.tiles.iter_mut().enumerate() {
            let Some((title, path)) = &tile.content else { break };
            let focused = !keyboard && home.search_selection == first + i;
            let rect @ Rect(x, y, w, h) = search_cell(i);
            let bounds = output.region(
                (x - 8.) * sx,
                (y - 8.) * sy,
                (x + w + 8.) * sx,
                (y + h + 40.) * sy,
            );
            let flags = u64::from(focused) | (u64::from(apps) << 1) | (u64::from(home.high_contrast) << 2);
            output.add(
                elements,
                renderer,
                &mut tile.layer,
                bounds,
                1,
                false,
                Revision::fixed(tile.revision, flags),
                1.,
                0.,
                |cr| {
                    cr.scale(sx, sy);
                    home.paint_thumbnail(cr, rect, path.as_deref(), title, apps, focused)
                },
            );
        }
    }
}
