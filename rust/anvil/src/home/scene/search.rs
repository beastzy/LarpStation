//! Keep result art on the GPU across cursor and on-screen keyboard movements.
use super::{
    CustomRenderElements, Home, ImportAll, ImportMem, Layer, Layout, Output, Rect, Renderer, Revision,
};
use crate::home::{
    search_keyboard::{PANEL, RESULTS_SHIFT},
    GRID_CAPACITY, SEARCH_COLUMNS,
};
use std::path::PathBuf;

#[derive(Debug, Default)]
struct ResultTile {
    content: Option<(String, Option<PathBuf>)>,
    ready: bool,
    revision: u64,
    layer: Option<Layer>,
}

#[derive(Debug, PartialEq)]
struct KeyboardContent {
    layout: (usize, bool),
    suggestions: Vec<String>,
    query: String,
    tab: crate::home::SearchTab,
    selection: usize,
    count: usize,
    high_contrast: bool,
    art: u64,
}

#[derive(Debug, Default)]
pub(super) struct SearchLayers {
    focus: Option<Layer>,
    keyboard_content: Option<KeyboardContent>,
    content_version: u64,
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
            // Moving the D-pad across the keys only changes the small focus texture.
            let content = home.search_keyboard.map(|cursor| KeyboardContent {
                layout: cursor.layout(),
                suggestions: home.suggestions(),
                query: home.query_with_caret(),
                tab: home.search_page,
                selection: home.search_selection,
                count: self.count,
                high_contrast: home.high_contrast,
                art: home.header_art_revision,
            });
            if content.is_none() || content != self.keyboard_content {
                self.content_version = home.version;
                self.keyboard_content = content;
            }
            self.version = Some(home.version);
        }
        let (left, top, scale) = layout.content_fit();
        let x_pos = |x: f64| left + x * scale;
        let y_pos = |y: f64| top + y * scale;
        let keyboard = home.search_keyboard.is_some();
        if let (Some(cursor), Some(content)) = (home.search_keyboard, &self.keyboard_content) {
            let Rect(x, y, w, h) = cursor.focused_rect(PANEL);
            let focus = output.region(x_pos(x - 1.), y_pos(y - 1.), x_pos(x + w + 1.), y_pos(y + h + 1.));
            output.add(
                elements,
                renderer,
                &mut self.focus,
                focus,
                1,
                false,
                Revision::fixed(x.to_bits(), y.to_bits()),
                1.,
                0.,
                |cr| {
                    layout.content_transform(cr);
                    cursor.paint_focus(cr, PANEL)
                },
            );
            let Rect(x, y, w, h) = PANEL;
            let bounds = output.region(x_pos(x - 1.), y_pos(y - 1.), x_pos(x + w + 1.), y_pos(y + h + 1.));
            output.add(
                elements,
                renderer,
                &mut self.keys,
                bounds,
                1,
                false,
                Revision::fixed(self.content_version, 0),
                1.,
                0.,
                |cr| {
                    layout.content_transform(cr);
                    home.paint_key_grid(cr, &content.suggestions)
                },
            );
        }
        let bottom = if self.count == 0 { 275. } else { 172. } + if keyboard { RESULTS_SHIFT } else { 0. };
        output.add(
            elements,
            renderer,
            &mut self.header,
            output.band(y_pos(18.), y_pos(bottom)),
            1,
            false,
            Revision::fixed(self.content_version, 0),
            1.,
            0.,
            |cr| {
                layout.content_transform(cr);
                home.paint_search_header(cr, self.count)
            },
        );
        for (i, tile) in self.tiles.iter_mut().enumerate() {
            let Some((title, path)) = &tile.content else { break };
            if keyboard && i >= SEARCH_COLUMNS {
                break;
            }
            let focused = !home.search_field && !keyboard && home.search_selection == first + i;
            let rect @ Rect(x, y, w, h) = home.result_rect(i);
            let bounds = output.region(x_pos(x - 8.), y_pos(y - 8.), x_pos(x + w + 8.), y_pos(y + h + 8.));
            let flags =
                u64::from(focused) | ((home.search_page as u64) << 1) | (u64::from(home.high_contrast) << 3);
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
                    layout.content_transform(cr);
                    home.paint_search_tile(cr, rect, path.as_deref(), title, focused)
                },
            );
        }
    }
}
