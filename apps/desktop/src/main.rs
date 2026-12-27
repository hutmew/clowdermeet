use std::rc::Rc;

use clowdermeet_desktop::api::Api;
use clowdermeet_desktop::backend::Online;
use clowdermeet_desktop::options::{Options, USAGE};
use clowdermeet_desktop::ui::outside::Outside;
use clowdermeet_desktop::ui::shared::Shared;
use clowdermeet_desktop::ui::{self, Prefill, menu, theme};
use gpui_kit::assets::Assets;
use gpui_kit::{TaskExt as _, WindowingRequest};
use tracing_subscriber::EnvFilter;

fn main() -> anyhow::Result<()> {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("warn,libwebrtc=off,clowdermeet_desktop=info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let background = options.background;
    let equipment = options.equipment;
    let outside = match background {
        true => Outside::in_background(equipment, options.save_to),
        false => Outside::of_this_mac(&options.server, equipment, options.save_to),
    };
    let backend = Rc::new(Online::new(
        runtime.handle().clone(),
        Api::new(options.server)?,
        equipment,
    ));
    let start = Prefill {
        link: options.invite.unwrap_or_default(),
        name: options.name,
        join_when_ready: options.join,
        ..Prefill::default()
    };

    let mut application = gpui_kit::application().with_assets(Assets);
    if background {
        // Without an icon in the Dock, so that nobody can bring it to the front there either.
        application = application.with_windowing(WindowingRequest::Headless);
    }
    application.run(move |cx| {
        gpui_kit::init(cx);
        gpui_kit::component::set_locale("ja");
        theme::apply(cx);
        cx.on_window_closed(|cx, _| {
            // The call may be in the other one.
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        menu::set_up(outside.clone(), cx);
        let shared = Shared::new(backend, outside, cx);
        ui::open(shared, start, cx).detach_and_log_err(cx);
    });
    Ok(())
}
