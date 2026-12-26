use std::rc::Rc;

use clowdermeet_desktop::api::Api;
use clowdermeet_desktop::backend::Online;
use clowdermeet_desktop::options::{Options, USAGE};
use clowdermeet_desktop::ui::lobby::Prefill;
use clowdermeet_desktop::ui::outside::Outside;
use clowdermeet_desktop::ui::{AppView, frame, menu, theme};
use gpui_kit::assets::Assets;
use gpui_kit::prelude::*;
use gpui_kit::{Bounds, WindowBounds, WindowOptions, WindowingRequest};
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
    let outside = match background {
        true => Outside::in_background(),
        false => Outside::of_this_mac(&options.server),
    };
    let backend = Rc::new(Online::new(
        runtime.handle().clone(),
        Api::new(options.server)?,
        options.audio,
    ));
    let prefill = Prefill {
        link: options.invite,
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
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        menu::set_up(cx);
        let window = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                frame::first_size(),
                cx,
            ))),
            window_min_size: Some(frame::least_size()),
            show: !background,
            focus: !background,
            titlebar: Some(frame::titlebar("clowdermeet")),
            ..Default::default()
        };
        gpui_kit::open_window(window, cx, |window, cx| {
            let view = cx.new(|cx| AppView::new(backend, outside, prefill, window, cx));
            cx.new(|_| frame::Frame::new(view))
        })
        .detach_and_log_err(cx);
        if !background {
            // A window behind other windows gets no frames, so nothing would be drawn.
            cx.activate(true);
        }
    });
    Ok(())
}
