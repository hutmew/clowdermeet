//! The menu of the app.

use gpui_kit::{App, KeyBinding, Menu, MenuItem, actions};

use super::outside::Outside;
use super::words::SOURCE;

actions!(clowdermeet, [ShowSource, Quit]);

pub fn set_up(outside: Outside, cx: &mut App) {
    cx.on_action(move |_: &ShowSource, cx| outside.show_source(cx));
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    cx.set_menus([Menu::new("clowdermeet").items([
        MenuItem::action(SOURCE, ShowSource),
        MenuItem::separator(),
        MenuItem::action("clowdermeet を終了", Quit),
    ])]);
}
