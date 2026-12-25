//! The menu that opens from a button.

use std::rc::Rc;

use gpui_kit::base::{FocusTrapElement as _, Popover};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, App, Bounds, ElementId, Focusable as _, Pixels, Role, SharedString, Window, div, point,
    px, size,
};

use super::button::{Button, Skin};
use super::icon::Icon;
use super::space::Space;
use super::theme::{self, Typed as _};

/// One line of a menu.
pub struct Choice {
    pub id: &'static str,
    pub icon: Icon,
    pub name: SharedString,
    /// Given for a choice between several, true for the one in force. That one gets a check mark.
    pub chosen: Option<bool>,
    pub choose: Choose,
}

pub type Choose = Rc<dyn Fn(&mut Window, &mut App)>;

/// Opens 8 above the button or below it, in its middle, and stays inside the window. Opening moves
/// the keyboard to the first line. It stays in the menu until Escape brings it back.
pub fn menu(
    id: impl Into<ElementId>,
    button: Button,
    above: bool,
    title: Option<SharedString>,
    choices: Vec<Choice>,
    space: Space,
) -> Popover {
    let name = title.clone().unwrap_or_else(|| button.name());
    lines(id, above, name, title, choices, space).trigger(button)
}

/// The same below something that does not open it. Whoever uses it says when it is open with
/// `Popover::open`, and hears from `Popover::on_open_change` when it wants to close. Lay it into the
/// thing below which it opens.
pub fn menu_below(
    id: impl Into<ElementId>,
    title: SharedString,
    choices: Vec<Choice>,
    space: Space,
) -> Popover {
    lines(id, false, title.clone(), Some(title), choices, space)
        .trigger_with(|_, _, _| div().into_any_element())
        // Without a height it takes no clicks.
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h_0()
}

fn lines(
    id: impl Into<ElementId>,
    above: bool,
    name: SharedString,
    title: Option<SharedString>,
    choices: Vec<Choice>,
    space: Space,
) -> Popover {
    // The bars of the room keep every menu away from the upper and the lower edge.
    let within = Bounds::new(
        point(BESIDE, px(0.)),
        size(px(space.width) - BESIDE * 2., px(space.height)),
    );
    Popover::new(id)
        .anchor(if above {
            Anchor::BottomCenter
        } else {
            Anchor::TopCenter
        })
        .offset(px(8.))
        .boundary(within)
        .content(move |menu, window, cx| {
            let lines = window.use_keyed_state("lines", cx, |_, cx| {
                choices
                    .iter()
                    .map(|_| cx.focus_handle())
                    .collect::<Vec<_>>()
            });
            let lines = lines.read(cx).clone();
            let focus = menu.focus_handle(cx);
            if focus.is_focused(window)
                && let Some(first) = lines.first().cloned()
            {
                window.defer(cx, move |window, cx| first.focus(window, cx));
            }
            let menu = cx.entity();
            let neighbours = lines.clone();
            div()
                .focus_trap("menu", &focus)
                .role(Role::Menu)
                .aria_label(name)
                .min_w(px(208.))
                .p(px(8.))
                .rounded(theme::radius(window))
                .border_1()
                .border_color(theme::LINE)
                .bg(theme::PAPER)
                .shadow(theme::shadow())
                .text_color(theme::TEXT)
                .on_key_down(move |event, window, cx| {
                    let step = match event.keystroke.key.as_str() {
                        "down" => 1,
                        "up" => neighbours.len() - 1,
                        _ => return,
                    };
                    if let Some(at) = neighbours.iter().position(|line| line.is_focused(window)) {
                        neighbours[(at + step) % neighbours.len()].focus(window, cx);
                        cx.stop_propagation();
                    }
                })
                .children(title.map(|title| {
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .typed(theme::SMALL)
                        .text_color(theme::QUIET)
                        .child(title)
                }))
                .children(choices.into_iter().zip(lines).map(|(choice, focus)| {
                    let menu = menu.clone();
                    let Choice {
                        id,
                        icon,
                        name,
                        chosen,
                        choose,
                    } = choice;
                    let is_chosen = chosen == Some(true);
                    let skin = if is_chosen { CHOSEN } else { LINE };
                    let line = Button::new(id, name.clone(), skin);
                    match chosen {
                        Some(chosen) => line.role(Role::MenuItemRadio).on(chosen),
                        None => line.role(Role::MenuItem),
                    }
                    .track_focus(&focus)
                    .w_full()
                    .min_h(px(42.))
                    .px(px(14.))
                    .gap(px(11.))
                    .justify_start()
                    .child(icon.view(px(17.), skin.ink))
                    .child(name)
                    .when(is_chosen, |line| {
                        line.child(Icon::Check.view(px(17.), skin.ink).ml_auto())
                    })
                    .on_click(move |_, window, cx| {
                        menu.update(cx, |menu, cx| menu.dismiss(window, cx));
                        choose(window, cx);
                    })
                }))
        })
}

/// Between a menu and the edge of the window.
const BESIDE: Pixels = px(12.);

const LINE: Skin = Skin {
    words: theme::MENU,
    ..Skin::BARE
};
const CHOSEN: Skin = Skin {
    face: theme::SOFT,
    face_hover: theme::SOFT,
    ink: theme::ACCENT,
    ink_hover: theme::ACCENT,
    ..LINE
};
