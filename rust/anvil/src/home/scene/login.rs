//! Prepaint expensive, initially invisible Home layers while the carousel travels.
//! The worker owns its Cairo images. Only the presentation thread imports textures.
use super::*;
use crate::home::native::load_art;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

// Keep the last successful textures on screen during a late Steam or
// peripheral refresh. Layer clones share their buffers, never copy pixels.
#[derive(Debug, Default)]
pub(super) struct Preview {
    pub(super) cards: Option<Layer>,
    pub(super) library: Option<Layer>,
}

pub(super) fn display_slot<'a>(
    live: &'a mut Option<Layer>,
    preview: &'a mut Option<Layer>,
) -> &'a mut Option<Layer> {
    if live.is_none() && preview.is_some() {
        preview
    } else {
        live
    }
}

#[derive(Debug)]
pub(super) struct Pending {
    layers: Receiver<Prepared>,
    pub(super) stale_cards: bool,
}

#[derive(Debug)]
enum Prepared {
    Header(Layer),
    Cards(Layer),
    Library(Layer),
}

impl Layer {
    pub(super) fn prime<R>(&self, renderer: &mut R)
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        // Smithay caches the import. Do not submit the element before its reveal.
        let _ = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            (0., 0.),
            &self.buffer,
            None,
            None,
            None,
            Kind::Unspecified,
        );
    }

    fn prepare(
        bounds: Region,
        factor: f64,
        revision: Revision,
        paint: impl FnOnce(&Context) -> Result<(), cairo::Error>,
    ) -> Result<Self, cairo::Error> {
        let mut layer = Self::new((bounds.width, bounds.height), false);
        layer.upload(revision, |cr| {
            cr.translate(-f64::from(bounds.x), -f64::from(bounds.y));
            cr.scale(factor, factor);
            paint(cr)
        })?;
        Ok(layer)
    }
}

impl Scene {
    pub(super) fn prepare_login<R>(
        &mut self,
        home: &Home,
        renderer: &mut R,
        output: Output<'_>,
        layout: Layout,
        time: &str,
        minute: u64,
        elapsed: f64,
    ) where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + Send + 'static,
    {
        // Import at most one texture per frame. Never wait for the worker.
        let revision = Revision::fixed(home.header_revision(), minute);
        if let Some(pending) = &self.login {
            let (slot, layer) = match pending.layers.try_recv() {
                Ok(Prepared::Header(layer)) if layer.revision == Some(revision) && self.header.is_none() => {
                    (&mut self.header, layer)
                }
                Ok(Prepared::Cards(layer)) if !pending.stale_cards && self.welcome_cards.is_none() => {
                    self.login_preview.cards = Some(layer.clone());
                    (&mut self.welcome_cards, layer)
                }
                Ok(Prepared::Library(layer)) if !pending.stale_cards && self.welcome_library.is_none() => {
                    self.login_preview.library = Some(layer.clone());
                    (&mut self.welcome_library, layer)
                }
                Err(TryRecvError::Disconnected) => {
                    // A failed paint uses the ordinary renderer. Do not try
                    // to restart a failing worker on every display refresh.
                    self.login_failed = !pending.stale_cards && self.welcome_cards.is_none();
                    if self.login_failed {
                        self.login_preview = Preview::default();
                    }
                    self.login = None;
                    return;
                }
                _ => return,
            };
            layer.prime(renderer);
            *slot = Some(layer);
            return;
        }

        // Allow initial controller, capture and Steam snapshots to arrive.
        if elapsed < 0.25 || self.welcome_cards.is_some() || self.login_failed {
            return;
        }
        let factor = f64::from(output.width) / DESIGN_WIDTH;
        let header = self.header.is_none().then(|| {
            (
                home.header_content(),
                time.to_owned(),
                output.band(0., layout.y(213.)),
            )
        });
        let content = home.welcome_content();
        let cards = output.strip(home.welcome_bounds(layout), 0);
        let library = home
            .welcome_library_rect(layout)
            .map(|rect| (rect, output.strip(rect, 0)));
        let (send, layers) = channel();
        let job = move || -> Result<(), cairo::Error> {
            if let Some((header, time, bounds)) = header {
                let layer = Layer::prepare(bounds, factor, revision, |cr| {
                    header.paint(cr, layout, &time, load_art)
                })?;
                if send.send(Prepared::Header(layer)).is_err() {
                    return Ok(());
                }
            }
            let layer = Layer::prepare(cards, factor, Revision::fixed(0, 0), |cr| {
                content.paint_cards(cr, layout, load_art)
            })?;
            if send.send(Prepared::Cards(layer)).is_ok() {
                if let Some((rect, bounds)) = library {
                    let layer = Layer::prepare(bounds, factor, Revision::fixed(0, 0), |cr| {
                        content.paint_library(cr, layout, rect, load_art)
                    })?;
                    let _ = send.send(Prepared::Library(layer));
                }
            }
            Ok(())
        };
        match std::thread::Builder::new()
            .name("home-entrance".into())
            .spawn(move || {
                if let Err(error) = job() {
                    tracing::warn!(%error, "Could not prepare Home entrance");
                }
            }) {
            Ok(_) => {
                self.login = Some(Pending {
                    layers,
                    stale_cards: false,
                })
            }
            Err(_) => self.login_failed = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::pixman::PixmanRenderer;

    #[test]
    fn stale_login_data_never_replaces_live_widgets() {
        let home = Home::new_before_catalog();
        let mut scene = Scene::default();
        let (send, layers) = channel();
        scene.login = Some(Pending {
            layers,
            stale_cards: false,
        });
        let mut renderer = PixmanRenderer::new().unwrap();
        let output = Output {
            width: 1280,
            height: 800,
            scale: 1.,
            focus: None,
        };
        let layout = Layout { height: 1800. };
        let mut poll = |scene: &mut Scene| {
            scene.prepare_login(&home, &mut renderer, output, layout, "12:30", 0, 0.5);
        };
        let layer = || Layer::new((16, 16), false);
        send.send(Prepared::Cards(layer())).unwrap();
        send.send(Prepared::Library(layer())).unwrap();
        poll(&mut scene);
        assert!(scene.welcome_cards.is_some());
        assert!(scene.welcome_library.is_none(), "only one import per frame");
        scene.invalidate_welcome_cards();
        assert!(display_slot(&mut scene.welcome_cards, &mut scene.login_preview.cards).is_some());
        assert!(
            scene.welcome_cards.is_none(),
            "preview must not suppress a fresh paint"
        );
        send.send(Prepared::Cards(layer())).unwrap();
        poll(&mut scene);
        poll(&mut scene);
        assert!(scene.welcome_library.is_none() && scene.welcome_cards.is_none());
        drop(send);
        poll(&mut scene);
        assert!(scene.login.is_none() && !scene.login_failed);
    }
}
