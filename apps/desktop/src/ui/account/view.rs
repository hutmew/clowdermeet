//! What the screens show of the login: who it is, the way to it, and the account menu.

use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, AnyElement, App, Div, Entity, Role, SharedString, TestSupportExt as _, div, px,
};

use super::{Attempt, Login, Page};
use crate::api::Failure;
use crate::ui::button::{Button, Skin};
use crate::ui::icon::Icon;
use crate::ui::page::problem;
use crate::ui::parts::avatar;
use crate::ui::popup::{Choice, menu};
use crate::ui::space::Space;
use crate::ui::theme::{self, Typed as _};
use crate::ui::toast::Toast;
use crate::ui::words::login::{GO_ON, LOG_IN, LOG_OUT, OTHER_ACCOUNT, logged_in_as};

/// What somebody can do about the login where they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Nobody is logged in. The text says what a login is good for.
    LoggedOut(&'static str),
    /// Somebody is, with a place in the meeting.
    LoggedIn(SharedString),
    /// Somebody is who is only a guest there. Another account may have a place.
    Stranger(SharedString),
}

/// One line in a form. While somebody logs in, it says how far that is.
pub fn login_line(login: &Entity<Login>, line: Line, cx: &App) -> Div {
    let attempt = login.read(cx).attempt();
    if let Attempt::Opening | Attempt::Waiting(_) = attempt {
        return waiting(login, cx);
    }
    let too_late = match attempt {
        Attempt::Failed(failure) => Some(problem("login-problem", failure.to_string())),
        _ => None,
    };
    let is_offered = login.read(cx).is_offered();
    let start = |name| {
        let login = login.clone();
        small("login", name).on_click(move |_, _, cx| {
            login.update(cx, |login, cx| login.start(cx));
        })
    };
    let line = match line {
        Line::LoggedOut(_) if !is_offered => spread(
            div()
                .id("login-state")
                .role(Role::Status)
                .aria_label(Failure::NotEncrypted.to_string())
                .test_support()
                .child(Failure::NotEncrypted.to_string()),
            None,
        ),
        Line::LoggedOut(what_for) => spread(what_for, Some(start(LOG_IN))),
        Line::LoggedIn(name) => {
            let login = login.clone();
            let log_out = small("logout", LOG_OUT).on_click(move |_, _, cx| {
                login.update(cx, |login, cx| login.log_out(cx));
            });
            spread(who(&name), Some(log_out))
        }
        Line::Stranger(name) => spread(who(&name), is_offered.then(|| start(OTHER_ACCOUNT))),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .children(too_late)
        .child(line)
}

/// The browser is open, and the app waits for it.
pub fn waiting(login: &Entity<Login>, cx: &App) -> Div {
    let is_open = matches!(login.read(cx).attempt(), Attempt::Waiting(_));
    let (copying, cancelling) = (login.clone(), login.clone());
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x(px(12.))
        .gap_y(px(8.))
        .child(
            div()
                .id("login-state")
                .role(Role::Status)
                .aria_label(GO_ON)
                .test_support()
                .typed(theme::NOTICE)
                .text_color(theme::ACCENT)
                .child(GO_ON),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .gap(px(8.))
                .child(
                    small("login-address", "アドレスをコピー")
                        .enabled(is_open)
                        .on_click(move |_, _, cx| {
                            copying.update(cx, |login, cx| login.copy_address(cx));
                        }),
                )
                .child(small("login-cancel", "やめる").on_click(move |_, _, cx| {
                    cancelling.update(cx, |login, cx| login.cancel(cx));
                })),
        )
}

fn small(id: &'static str, name: &'static str) -> Button {
    Button::new(id, name, Skin::NORMAL)
        .min_h(px(38.))
        .px(px(15.))
        .child(name)
}

fn who(name: &str) -> impl IntoElement {
    let text = logged_in_as(name);
    div()
        .id("logged-in-as")
        .role(Role::Status)
        .aria_label(text.clone())
        .test_support()
        .child(text)
}

fn spread(text: impl IntoElement, button: Option<Button>) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .typed(theme::SMALL)
                .text_color(theme::QUIET)
                .child(text),
        )
        .children(button)
}

/// At the right end of the bar on every page that needs a login.
pub fn account_menu(
    login: &Entity<Login>,
    toast: &Entity<Toast>,
    space: Space,
    cx: &App,
) -> AnyElement {
    let now = login.read(cx);
    let Some(name) = now.name() else {
        return div().into_any_element();
    };
    let name = SharedString::from(name.to_owned());
    let small = space.is_small();
    let page = |id, icon, words: &'static str, page: Page| {
        let (login, toast) = (login.clone(), toast.clone());
        Choice {
            leaves: true,
            ..Choice::new(id, icon, words, move |_, cx| {
                login.update(cx, |login, cx| login.open(page.clone(), &toast, cx));
            })
        }
    };
    let mut choices = Vec::new();
    // Without the account the browser could not say whether it has the same one.
    if let Some(account) = now.account() {
        choices.push(page("settings", Icon::Settings, "設定", Page::Settings));
        if account.is_admin {
            choices.push(page(
                "accounts",
                Icon::People,
                "アカウント管理",
                Page::Accounts,
            ));
        }
    }
    let login = login.clone();
    choices.push(Choice::new("logout", Icon::Leave, LOG_OUT, move |_, cx| {
        login.update(cx, |login, cx| login.log_out(cx));
    }));
    let skin = Skin {
        radius: px(28.),
        ..Skin::BARE
    };
    let button = Button::new("account", format!("アカウント：{name}"), skin)
        .min_h(px(40.))
        .gap(px(9.))
        .map(|button| match small {
            true => button.p(px(4.)).mr(px(-4.)),
            // Its words end where the page does. Only the surface under the pointer goes beyond.
            false => button.pl(px(4.)).pr(px(13.)).mr(px(-13.)),
        })
        .child(avatar(&name, px(32.)))
        .when(!small, |button| {
            button.child(div().min_w_0().max_w(px(200.)).truncate().child(name))
        });
    menu("account-menu", button, false, None, choices, space)
        .anchor(Anchor::TopRight)
        .into_any_element()
}
