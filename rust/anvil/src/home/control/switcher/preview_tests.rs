//! An isolated Wayland client submits frames through Control Center and Switcher.
use super::*;
use crate::{home::scene::Scene, render::CustomRenderElements};
use smithay::{
    backend::renderer::{damage::OutputDamageTracker, element::Element},
    utils::Rectangle,
};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            pixman::PixmanRenderer, utils::on_commit_buffer_handler, ExportMem, ImportAll, ImportMem,
            Offscreen,
        },
    },
    delegate_compositor, delegate_shm,
    reexports::{
        pixman,
        rustix::fs::{memfd_create, MemfdFlags},
        wayland_server::{protocol::wl_buffer::WlBuffer, Client, Display},
    },
    utils::Transform,
    wayland::{
        buffer::BufferHandler,
        compositor::{CompositorClientState, CompositorHandler, CompositorState},
        shm::{ShmHandler, ShmState},
    },
};
use std::{
    fs::File,
    io::Write,
    os::{fd::AsFd, unix::net::UnixStream},
    sync::Arc,
};
use wayland_client::{
    delegate_noop,
    protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface},
    Connection, Dispatch, QueueHandle,
};

struct Server {
    compositor: CompositorState,
    shm: ShmState,
    surface: Option<WlSurface>,
}
impl CompositorHandler for Server {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<crate::ClientState>().unwrap().compositor_state
    }
    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.surface = Some(surface.clone());
    }
}
impl ShmHandler for Server {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}
impl BufferHandler for Server {
    fn buffer_destroyed(&mut self, _: &WlBuffer) {}
}
delegate_compositor!(Server);
delegate_shm!(Server);

#[derive(Default)]
struct Game {
    surface: Option<wl_surface::WlSurface>,
    shm: Option<wl_shm::WlShm>,
}
impl Dispatch<wl_registry::WlRegistry, ()> for Game {
    fn event(
        game: &mut Self,
        r: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, .. } = event {
            match interface.as_str() {
                "wl_compositor" => {
                    game.surface = Some(
                        r.bind::<wl_compositor::WlCompositor, _, _>(name, 1, q, ())
                            .create_surface(q, ()),
                    )
                }
                "wl_shm" => game.shm = Some(r.bind(name, 1, q, ())),
                _ => {}
            }
        }
    }
}
delegate_noop!(Game: ignore wl_surface::WlSurface);
delegate_noop!(Game: ignore wl_buffer::WlBuffer);
delegate_noop!(Game: ignore wl_compositor::WlCompositor);
delegate_noop!(Game: ignore wl_shm::WlShm);
delegate_noop!(Game: ignore wl_shm_pool::WlShmPool);

#[test]
fn live_game_feed_updates_in_place_and_stops_when_unmapped() {
    check_feed::<_, pixman::Image<'static, 'static>>(PixmanRenderer::new().unwrap(), Fourcc::Argb8888);
}

#[test]
#[ignore = "requires surfaceless EGL"]
fn live_game_feed_gles() {
    use smithay::backend::{
        egl::{native::EGLSurfacelessDisplay, EGLContext, EGLDisplay},
        renderer::gles::{GlesRenderbuffer, GlesRenderer},
    };
    let display = unsafe { EGLDisplay::new(EGLSurfacelessDisplay) }.unwrap();
    let context = EGLContext::new(&display).unwrap();
    let renderer = unsafe { GlesRenderer::new(context) }.unwrap();
    check_feed::<_, GlesRenderbuffer>(renderer, Fourcc::Abgr8888);
}

fn check_feed<R, T>(mut renderer: R, format: Fourcc)
where
    R: ImportAll + ImportMem + Offscreen<T> + ExportMem,
    R::TextureId: Clone + Send + 'static,
{
    let mut display = Display::<Server>::new().unwrap();
    let mut dh = display.handle();
    let mut server = Server {
        compositor: CompositorState::new::<Server>(&dh),
        shm: ShmState::new::<Server>(&dh, []),
        surface: None,
    };
    let (a, b) = UnixStream::pair().unwrap();
    let _client = dh
        .insert_client(a, Arc::new(crate::ClientState::default()))
        .unwrap();
    let conn = Connection::from_socket(b).unwrap();
    let mut queue = conn.new_event_queue::<Game>();
    let q = queue.handle();
    let _registry = conn.display().get_registry(&q, ());
    conn.flush().unwrap();
    display.dispatch_clients(&mut server).unwrap();
    display.flush_clients().unwrap();
    let mut game = Game::default();
    queue.blocking_dispatch(&mut game).unwrap();
    let surface = game.surface.unwrap();
    let shm = game.shm.unwrap();
    let mut canvas = renderer.create_buffer(format, (960, 540).into()).unwrap();
    let mut target = renderer.bind(&mut canvas).unwrap();
    let mut tracker = OutputDamageTracker::new((960, 540), 1.5, Transform::Normal);
    let mut home = Home::new_before_catalog();
    home.visible = false;
    home.intro.done = true;
    home.reduced_motion = true;
    home.toggle_control();
    let mut scene = Scene::default();
    // Start on the game card, open Switcher, then verify a second commit
    // without rebuilding the window list or changing selection.
    for (step, color) in [0xff0000ffu32, 0xffff0000, 0xff00ff00].into_iter().enumerate() {
        let mut file = File::from(memfd_create("switcher-test", MemfdFlags::CLOEXEC).unwrap());
        file.write_all(&color.to_ne_bytes().repeat(640 * 360)).unwrap();
        let pool = shm.create_pool(file.as_fd(), 640 * 360 * 4, &q, ());
        let frame = pool.create_buffer(0, 640, 360, 640 * 4, wl_shm::Format::Argb8888, &q, ());
        surface.attach(Some(&frame), 0, 0);
        surface.damage(0, 0, 640, 360);
        surface.commit();
        conn.flush().unwrap();
        display.dispatch_clients(&mut server).unwrap();
        if step == 0 {
            home.control_game = Some("123".into());
            home.control_game_surface = server.surface.clone();
        } else if step == 1 {
            home.open_panel(Panel::Switcher);
            let identity = Identity::default();
            let root = server.surface.as_ref().unwrap();
            let entry = |mode| home.switcher_entry(&identity, Some(("123", mode)), root, "Current");
            assert!(entry(Mode::Muted).surface.is_some());
            assert!(entry(Mode::Closing).surface.is_none());
            assert!(home
                .switcher_entry(&identity, None, root, "Running")
                .surface
                .is_none());
            home.set_switcher(vec![entry(Mode::Playing)]);
        }
        let mut elements = scene.render(
            &mut home,
            &mut renderer,
            (960, 540),
            1.5,
            Instant::now(),
            "00:00",
            0,
        );
        let preview = elements
            .iter()
            .find(|e| matches!(e, CustomRenderElements::GamePreview(_)))
            .unwrap();
        let rect = preview.geometry(1.5.into());
        let center = rect.loc.x + rect.size.w / 2;
        if step == 0 {
            assert!((center - 133).abs() <= 1);
        } else {
            assert_eq!(rect.size, (125, 70).into());
            assert!((center - 480).abs() <= 1);
        }
        // In a running game the exact same surface also fills the output.
        use smithay::backend::renderer::element::{surface::render_elements_from_surface_tree, Kind};
        let background: Vec<CustomRenderElements<R>> = render_elements_from_surface_tree(
            &mut renderer,
            server.surface.as_ref().unwrap(),
            (0, 0),
            1.5,
            1.,
            Kind::Unspecified,
        );
        elements.extend(background);
        let age = usize::from(step > 0);
        let result = tracker
            .render_output(&mut renderer, &mut target, age, &elements, [0., 0., 0., 1.])
            .unwrap();
        assert!(result.damage.is_some());
        result.sync.wait().unwrap();
        let map = renderer
            .copy_framebuffer(&target, Rectangle::from_size((960, 540).into()), format)
            .unwrap();
        let bytes = renderer.map_texture(&map).unwrap();
        let at = ((rect.loc.y + rect.size.h / 2) * 960 + center) as usize * 4;
        let mut expected = color.to_ne_bytes();
        if format == Fourcc::Abgr8888 {
            expected.swap(0, 2);
        }
        assert_eq!(&bytes[at..at + 4], &expected, "preview frame {step}");
        if step > 0 {
            // A missing preview would leave the opaque tile covering these pixels.
            assert_ne!(&bytes[at + 100 * 960 * 4..at + 100 * 960 * 4 + 4], &expected);
        }
    }
    surface.attach(None, 0, 0);
    surface.commit();
    conn.flush().unwrap();
    display.dispatch_clients(&mut server).unwrap();
    let elements = scene.render(
        &mut home,
        &mut renderer,
        (960, 540),
        1.5,
        Instant::now(),
        "00:00",
        0,
    );
    assert!(!elements
        .iter()
        .any(|e| matches!(e, CustomRenderElements::GamePreview(_))));
    assert!(home.switcher_focused(0));
}
