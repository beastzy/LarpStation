static POSSIBLE_BACKENDS: &[&str] = &[
    #[cfg(feature = "winit")]
    "--winit : Run LarpStation as a X11 or Wayland client using winit.",
    #[cfg(feature = "udev")]
    "--tty-udev : Run LarpStation as a tty udev client (requires root if without logind).",
    #[cfg(feature = "x11")]
    "--x11 : Run LarpStation as an X11 client.",
];

#[cfg(feature = "profile-with-tracy-mem")]
#[global_allocator]
static GLOBAL: profiling::tracy_client::ProfiledAllocator<std::alloc::System> =
    profiling::tracy_client::ProfiledAllocator::new(std::alloc::System, 10);

fn main() {
    if let Ok(env_filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
        tracing_subscriber::fmt()
            .compact()
            .with_env_filter(env_filter)
            .init();
    } else {
        tracing_subscriber::fmt().compact().init();
    }

    #[cfg(feature = "profile-with-tracy")]
    profiling::tracy_client::Client::start();

    profiling::register_thread!("Main Thread");

    #[cfg(feature = "profile-with-puffin")]
    let _server = puffin_http::Server::new(&format!("0.0.0.0:{}", puffin_http::DEFAULT_PORT)).unwrap();
    #[cfg(feature = "profile-with-puffin")]
    profiling::puffin::set_scopes_on(true);

    let mut args = std::env::args_os().skip(1);
    let arg = args.next().and_then(|arg| arg.into_string().ok());
    if arg.as_deref() == Some("--render-home") {
        let Some(file) = args.next() else {
            eprintln!("Usage: larpstation --render-home PATH [welcome|games|launch|apps|header|library|app-library|library-tile|app-library-tile|search|keyboard|settings|updates|larp-in|sound|control|music|music-app|music-stream|music-idle|music-library|music-tracks|music-setup|music-connect|control-controller|control-live|control-goal|create|play|activities|hub|achievements|collections|gallery|welcome-hub|welcome-open|welcome-edit|showcase|displays]");
            std::process::exit(2);
        };
        let view = args.next();
        let view = view.as_deref().and_then(|name| name.to_str()).unwrap_or("games");
        if let Err(error) = anvil::home::Home::new().save_preview(std::path::Path::new(&file), view) {
            eprintln!("Failed to render Home: {error}");
            std::process::exit(1);
        }
        return;
    }
    let revision = option_env!("PS5_WC_BUILD_REVISION").unwrap_or("unknown");
    if arg.as_deref() == Some("--build-revision") {
        println!("{revision}");
        return;
    }
    if arg.as_deref() == Some("--version") {
        println!("LarpStation (Smithay 0.7.0, build {revision})");
        return;
    }
    match arg.as_ref().map(|s| &s[..]) {
        #[cfg(feature = "winit")]
        Some("--winit") => {
            tracing::info!("Starting LarpStation with winit backend");
            anvil::winit::run_winit();
        }
        #[cfg(feature = "udev")]
        Some("--tty-udev") => {
            tracing::info!("Starting LarpStation on a tty using udev");
            if let Err(error) = anvil::udev::run_udev() {
                tracing::error!("{error}");
                std::process::exit(1);
            }
        }
        #[cfg(feature = "x11")]
        Some("--x11") => {
            tracing::info!("Starting LarpStation with x11 backend");
            anvil::x11::run_x11();
        }
        Some(other) => {
            tracing::error!("Unknown backend: {}", other);
            std::process::exit(2);
        }
        None => {
            #[allow(clippy::disallowed_macros)]
            {
                println!("USAGE: larpstation --backend");
                println!();
                println!("Possible backends are:");
                for b in POSSIBLE_BACKENDS {
                    println!("\t{}", b);
                }
            }
        }
    }
}
