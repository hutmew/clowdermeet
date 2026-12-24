//! The menu of the app.

use gpui_kit::{App, KeyBinding, Menu, MenuItem, actions};

actions!(clowdermeet, [ShowSource, Quit]);

pub fn set_up(cx: &mut App) {
    // The licence lets everybody who uses the app over a network have its source.
    cx.on_action(|_: &ShowSource, cx| cx.open_url(env!("CARGO_PKG_REPOSITORY")));
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    cx.set_menus([Menu::new("clowdermeet").items([
        MenuItem::action("ソースコード", ShowSource),
        MenuItem::separator(),
        MenuItem::action("clowdermeet を終了", Quit),
    ])]);
}
