//! Stands for a page as long as that has nothing to show, or when it never will.

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Role, SharedString, TestSupportExt as _, Window, div, px};

use super::button::{Button, Skin};
use super::icon::{self, Icon};
use super::page::{Page, column, sentences};
use super::theme::{self, Type, Typed as _};
use super::{Go, words};

/// A page that only says something. Its buttons come below as children.
pub fn message(
    id: &'static str,
    icon: Icon,
    title: impl Into<SharedString>,
    window: &Window,
) -> impl ParentElement + IntoElement + FluentBuilder {
    let title = title.into();
    column(40., 460., window)
        .id(id)
        .test_support()
        .items_center()
        .gap(px(15.))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(58.))
                .rounded_full()
                .bg(theme::SOFT)
                .child(icon.view(px(29.), theme::ACCENT)),
        )
        .child(
            div()
                .id("title")
                .role(Role::Heading)
                .aria_label(title.clone())
                .test_support()
                .mt(px(10.))
                .typed(Type::new(25., 700., 1.4))
                .text_center()
                .child(title),
        )
}

/// What there is to know. `role` is `Alert` for a failure, and `Status` for what may change.
pub fn text(id: &'static str, text: impl Into<SharedString>, role: Role) -> impl IntoElement {
    let text = text.into();
    div()
        .id(id)
        .role(role)
        .aria_label(text.clone())
        .test_support()
        .max_w_full()
        .typed(Type::new(14., 400., 1.85))
        .text_center()
        .text_color(theme::QUIET)
        .child(sentences(&text))
}

/// A button below the text.
pub fn act(id: &'static str, word: &'static str) -> Button {
    Button::new(id, word, Skin::NORMAL)
        .min_h(px(38.))
        .px(px(15.))
        .mt(px(12.))
        .child(word)
}

pub fn loading(window: &Window) -> impl IntoElement {
    message("page-loading", Icon::Clock, words::page::LOADING, window)
}

/// `why` is the text of the failure.
pub fn failed(
    why: impl Into<SharedString>,
    reload: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
) -> impl IntoElement {
    message("page-error", Icon::Info, words::page::FAILED, window)
        .child(text("page-text", why, Role::Alert))
        .child(act("reload", "再読み込み").on_click(move |_, window, cx| reload(window, cx)))
}

/// For what this account may not see. The bar needs no way back then.
pub fn forbidden(page: &Page, window: &Window) -> Div {
    let home = Button::new("home", words::GO_HOME, Skin::PRIMARY)
        .min_h(px(38.))
        .px(px(15.))
        .mt(px(12.))
        .icon(Icon::Left, icon::NORMAL)
        .child(words::GO_HOME);
    div().m_auto().child(
        message("page-forbidden", Icon::Info, words::page::FORBIDDEN, window)
            .child(text("page-text", words::page::FORBIDDEN_TEXT, Role::Status))
            .child(page.leads(home, Go::Home)),
    )
}
