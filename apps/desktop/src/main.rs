use std::rc::Rc;

use clowdermeet_desktop::api::Api;
use clowdermeet_desktop::backend::Online;
use clowdermeet_desktop::options::{Options, USAGE};
use clowdermeet_desktop::ui::Meeting;
use clowdermeet_desktop::ui::lobby::Prefill;
use gpui_kit::assets::Assets;
use gpui_kit::component::Theme;
use gpui_kit::prelude::*;
use gpui_kit::{
    Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions,
    WindowingRequest, actions, px, size,
};
use tracing_subscriber::EnvFilter;

actions!(clowdermeet, [Quit]);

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
    let backend = Rc::new(Online::new(
        runtime.handle().clone(),
        Api::new(options.server)?,
        options.audio,
    ));
    let prefill = Prefill {
        link: options.invite,
        name: options.name,
        join_when_ready: options.join,
        lost: None,
        notice: None,
    };

    let background = options.background;
    let mut application = gpui_kit::application().with_assets(Assets);
    if background {
        // Without an icon in the Dock, so that nobody can bring it to the front there either.
        application = application.with_windowing(WindowingRequest::Headless);
    }
    application.run(move |cx| {
        gpui_kit::init(cx);
        gpui_kit::component::set_locale("ja");
        Theme::sync_system_appearance(None, cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus([
            Menu::new("clowdermeet").items([MenuItem::action("clowdermeet を終了", Quit)])
        ]);
        let window = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1120.), px(720.)),
                cx,
            ))),
            window_min_size: Some(size(px(640.), px(480.))),
            show: !background,
            focus: !background,
            titlebar: Some(TitlebarOptions {
                title: Some("clowdermeet".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(window, cx, |window, cx| {
            cx.new(|cx| Meeting::new(backend, prefill, window, cx))
        })
        .detach_and_log_err(cx);
        if !background {
            // A window behind other windows gets no frames, so nothing would be drawn.
            cx.activate(true);
        }
    });
    Ok(())
}
