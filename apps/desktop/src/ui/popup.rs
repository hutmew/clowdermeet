//! The menu that opens from a button, and the longer list to pick somebody from.

use std::rc::Rc;

use gpui_kit::base::{FocusTrapElement as _, Popover};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, App, Bounds, ElementId, FocusHandle, Focusable as _, Pixels, Role, ScrollHandle,
    SharedString, TestSupportExt as _, Window, div, point, px, size,
};

use super::button::{Button, Skin};
use super::icon::Icon;
use super::space::Space;
use super::theme::{self, Typed as _};

/// One line of a menu.
pub struct Choice {
    pub id: SharedString,
    pub icon: Option<Icon>,
    pub name: SharedString,
    /// Given for a choice between several, true for the one in force. That one gets a check mark.
    pub chosen: Option<bool>,
    pub choose: Choose,
}

impl Choice {
    pub fn new(
        id: impl Into<SharedString>,
        icon: impl Into<Option<Icon>>,
        name: impl Into<SharedString>,
        choose: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            name: name.into(),
            chosen: None,
            choose: Rc::new(choose),
        }
    }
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
    lines(id, above, name, title, choices, None, space).trigger(button)
}

/// Below the button and as wide as `width`. However many choices there are, the list is only as high as a few of
/// them, and scrolls.
pub fn list(
    id: impl Into<ElementId>,
    button: Button,
    choices: Vec<Choice>,
    width: Pixels,
    space: Space,
) -> Popover {
    let name = button.name();
    let height = (LINE_HEIGHT * 7.5).min(px(space.height) - px(24.));
    lines(id, false, name, None, choices, Some((width, height)), space).trigger(button)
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
    lines(id, false, title.clone(), Some(title), choices, None, space)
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
    list: Option<(Pixels, Pixels)>,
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
            let lines = window.use_keyed_state("lines", cx, |_, _| Vec::<FocusHandle>::new());
            let lines = lines.update(cx, |lines, cx| {
                // There may be other choices than at the last time.
                let left = lines.split_off(choices.len().min(lines.len()));
                if left.iter().any(|line| line.is_focused(window))
                    && let Some(last) = lines.last()
                {
                    last.focus(window, cx);
                }
                lines.resize_with(choices.len(), || cx.focus_handle());
                lines.clone()
            });
            let focus = menu.focus_handle(cx);
            if focus.is_focused(window)
                && let Some(first) = lines.first().cloned()
            {
                window.defer(cx, move |window, cx| first.focus(window, cx));
            }
            let menu = cx.entity();
            let neighbours = lines.clone();
            let scroll = window
                .use_keyed_state("scroll", cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone();
            let scrolled = scroll.clone();
            let padding = px(8.);
            let words = div()
                .id("menu")
                .role(Role::Menu)
                .aria_label(name)
                .test_support()
                .focus_trap("menu", &focus)
                .rounded(theme::radius(window))
                .border_1()
                .border_color(theme::LINE)
                .bg(theme::PAPER)
                .shadow(theme::shadow())
                .text_color(theme::TEXT)
                .on_key_down(move |event, window, cx| {
                    let count = neighbours.len();
                    if let Some(at) = neighbours.iter().position(|line| line.is_focused(window)) {
                        let next = match event.keystroke.key.as_str() {
                            "down" => (at + 1) % count,
                            "up" => (at + count - 1) % count,
                            "home" => 0,
                            "end" => count - 1,
                            _ => return,
                        };
                        neighbours[next].focus(window, cx);
                        scrolled.scroll_to_item(next);
                        cx.stop_propagation();
                    }
                });
            let title = title.map(|title| {
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .typed(theme::SMALL)
                    .text_color(theme::QUIET)
                    .child(title)
            });
            let choices = choices.into_iter().zip(lines).map(|(choice, focus)| {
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
                .min_h(LINE_HEIGHT)
                .px(px(14.))
                .gap(px(11.))
                .justify_start()
                .children(icon.map(|icon| icon.view(px(17.), skin.ink)))
                .child(div().min_w_0().truncate().child(name))
                .when(is_chosen, |line| {
                    line.child(Icon::Check.view(px(17.), skin.ink).ml_auto())
                })
                .on_click(move |_, window, cx| {
                    menu.update(cx, |menu, cx| menu.dismiss(window, cx));
                    choose(window, cx);
                })
            });
            match list {
                None => words
                    .min_w(px(208.))
                    .p(padding)
                    .children(title)
                    .children(choices),
                Some((width, height)) => words.w(width).child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .max_h(height)
                        .child(
                            div()
                                .id("lines")
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&scroll)
                                .p(padding)
                                .children(choices),
                        )
                        .vertical_scrollbar(&scroll),
                ),
            }
        })
}

const LINE_HEIGHT: Pixels = px(42.);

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
