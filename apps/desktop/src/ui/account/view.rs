//! What the screens show of the login: who it is, the way to it, and the account menu.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Role, SharedString, TestSupportExt as _, Window, div, px};

use crate::api::Failure;
use crate::ui::Go;
use crate::ui::button::{Button, Skin};
use crate::ui::icon::{self, Icon};
use crate::ui::page::OnGo;
use crate::ui::parts::avatar;
use crate::ui::popup::{Choice, menu};
use crate::ui::shared::Shared;
use crate::ui::space::Space;
use crate::ui::theme::{self, Typed as _};
use crate::ui::words::account::{
    self as words, ACCOUNTS, LOG_IN, LOG_OUT, OTHER_ACCOUNT, SERVER, SETTINGS, logged_in_as,
};

/// What somebody can do about the login where they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Nobody is logged in. The text says what a login is good for.
    LoggedOut(&'static str),
    /// Somebody is, and yet only a guest there. Another account may have a place.
    Stranger(SharedString),
}

/// Opens the dialog in which somebody logs in.
pub type OnLogIn = Rc<dyn Fn(&mut Window, &mut App)>;

/// One line in a form.
pub fn login_line(shared: &Shared, line: Line, log_in: &OnLogIn, cx: &App) -> Div {
    let is_offered = shared.login.read(cx).is_offered();
    let start = |name| {
        let log_in = log_in.clone();
        small("login", name).on_click(move |_, window, cx| log_in(window, cx))
    };
    match line {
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
        Line::Stranger(name) => spread(who(&name), is_offered.then(|| start(OTHER_ACCOUNT))),
    }
}

/// Beside a line of text.
pub fn small(id: &'static str, name: &'static str) -> Button {
    Button::new(id, name, Skin::NORMAL)
        .min_h(px(38.))
        .px(px(15.))
        .child(name)
}

/// Below a form, for whoever does not get on with it. `icon` stands there if it leads out of the app.
pub fn way(id: &'static str, name: &'static str, icon: Option<Icon>) -> Button {
    Button::new(id, name, Skin::PLAIN)
        .self_start()
        .min_h(px(32.))
        .py(px(8.))
        .when_some(icon, |button, icon| button.icon(icon, icon::SMALL))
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

/// At the right end of the bar on every page that needs a login. Nothing if nobody is logged in.
pub fn account_menu(shared: &Shared, go: &OnGo, space: Space, cx: &App) -> AnyElement {
    let login = shared.login.read(cx);
    let Some(name) = login.name() else {
        return div().into_any_element();
    };
    let name = SharedString::from(name.to_owned());
    let small = space.is_small();
    let choice = |id, icon, words: &'static str, to: Go| {
        let go = go.clone();
        Choice::new(id, icon, words, move |_, cx| go(to.clone(), cx))
    };
    let is_admin = login.account().is_some_and(|account| account.is_admin);
    let for_admin = is_admin.then(|| {
        [
            choice("accounts", Icon::People, ACCOUNTS, Go::Accounts),
            choice("server", Icon::Stage, SERVER, Go::Server),
        ]
    });
    let choices = [choice("settings", Icon::Settings, SETTINGS, Go::Settings)]
        .into_iter()
        .chain(for_admin.into_iter().flatten())
        .chain([choice("logout", Icon::Right, LOG_OUT, Go::LogOut)])
        .collect();
    let skin = Skin {
        radius: px(28.),
        ..Skin::BARE
    };
    let button = Button::new("account", words::button(&name), skin)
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
    menu("account-menu", button, false, None, choices, space).into_any_element()
}
