//! Logging in, on a page of its own and in a dialog: with address and password, or through the browser. Both are open at
//! the same time, and whichever is done first counts.

use clowdermeet_protocol::Account;
use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Div, Entity, EventEmitter, FocusHandle, Role, SharedString, Subscription, Task,
    TestSupportExt as _, Window, div, px,
};
use reqwest::Url;

use super::parts::{Send, TextField};
use super::view::small;
use crate::api::Failure;
use crate::backend::{LoginAttempt, Reply};
use crate::ui::button::{Button, Skin};
use crate::ui::choice::helper;
use crate::ui::icon::{self, Icon};
use crate::ui::outside::LOGIN_PAGE;
use crate::ui::page::problem;
use crate::ui::secret::{PasswordEvent, PasswordField};
use crate::ui::shared::Shared;
use crate::ui::theme::{self, Typed as _};
use crate::ui::words::account as words;

/// `Login` hears of the new login by itself. Dropping the form gives the browser up, but not a password that is on its
/// way to the server.
pub struct LoginForm {
    shared: Shared,
    stands: Stands,
    /// None if passwords are not typed into the app. Then there is only the browser.
    typed: Option<Typed>,
    /// The server looks at the password.
    checking: Option<Task<()>>,
    /// Why that did not work.
    problem: Option<SharedString>,
    browser: Browser,
    /// Gets the keyboard when the button that had it goes away.
    beside_browser: FocusHandle,
}

/// Where the form is, which decides about its sizes and what it says below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// On the pane that `Page::form` draws.
    OnPage,
    InDialog {
        during_call: bool,
    },
}

/// Somebody has pressed Escape in the password, which may not come through to the dialog around the form.
pub struct Leave;

impl EventEmitter<Leave> for LoginForm {}

struct Typed {
    email: Entity<TextField>,
    password: Entity<PasswordField>,
    _subscriptions: [Subscription; 2],
}

/// How far logging in through the browser is.
enum Browser {
    No,
    /// It opens in a moment.
    Opening(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    /// This page is open in it.
    Waiting {
        page: Url,
        _login: Task<()>,
    },
    Failed(Failure),
}

impl LoginForm {
    pub fn new(
        stands: Stands,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let behind = match stands {
            Stands::OnPage => theme::blend(theme::FORM, theme::BG, theme::FORM.a),
            Stands::InDialog { .. } => theme::PAPER,
        };
        let secrets = shared.outside.secrets;
        let password = PasswordField::new("password", "パスワード", secrets, behind, window, cx);
        let typed = password.map(|password| {
            let email = TextField::email("email", "", window, cx);
            let subscriptions = [
                cx.subscribe_in(&email, window, |this, _, Send, window, cx| {
                    this.go_on_from_email(window, cx);
                }),
                cx.subscribe_in(
                    &password,
                    window,
                    |this, _, event, window, cx| match event {
                        PasswordEvent::Send => this.log_in(window, cx),
                        PasswordEvent::Leave => cx.emit(Leave),
                        PasswordEvent::Changed => {}
                    },
                ),
            ];
            Typed {
                email,
                password,
                _subscriptions: subscriptions,
            }
        });
        Self {
            shared,
            stands,
            typed,
            checking: None,
            problem: None,
            browser: Browser::No,
            beside_browser: cx.focus_handle(),
        }
    }

    fn go_on_from_email(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Typed {
            email, password, ..
        }) = &self.typed
        else {
            return;
        };
        match password.read(cx).is_empty(cx) && !email.read(cx).is_blank(cx) {
            true => password.update(cx, |password, cx| password.focus(window, cx)),
            false => self.log_in(window, cx),
        }
    }

    fn log_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(typed), None) = (&self.typed, &self.checking) else {
            return;
        };
        let email = typed
            .email
            .update(cx, |email, cx| email.filled_in(window, cx));
        let Some(email) = email else {
            return;
        };
        let password = typed.password.read(cx);
        if password.is_empty(cx) {
            return typed
                .password
                .update(cx, |password, cx| password.refuse_empty(window, cx));
        }
        let answer = self.shared.backend.log_in(email, password.read(cx));
        self.problem = None;
        self.checking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.checking = None;
                match answer {
                    // Where the form can come back it does not keep it.
                    Ok(_) => this.forget_password(window, cx),
                    // The browser was faster.
                    Err(Failure::OtherLogin) => {}
                    Err(failure) => this.problem = Some(failure.to_string().into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn forget_password(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Typed { password, .. }) = &self.typed {
            password.update(cx, |password, cx| password.clear(window, cx));
        }
    }

    fn start_in_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.beside_browser.focus(window, cx);
        let starting = self.shared.backend.start_login();
        self.browser = Browser::Opening(cx.spawn(async move |this, cx| {
            let attempt = starting.await;
            let _ = this.update(cx, |this, cx| {
                match attempt {
                    Ok(LoginAttempt { page, login }) => this.wait(page, login, cx),
                    Err(failure) => this.browser = Browser::Failed(failure),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn wait(&mut self, page: Url, login: Reply<Account>, cx: &mut Context<Self>) {
        (self.shared.outside.browse)(LOGIN_PAGE, &page, cx);
        let login = cx.spawn(async move |this, cx| {
            let login = login.await;
            let _ = this.update(cx, |this, cx| {
                this.browser = match login {
                    // Or somebody was faster with a password.
                    Ok(_) | Err(Failure::OtherLogin) => Browser::No,
                    Err(failure) => Browser::Failed(failure),
                };
                cx.notify();
            });
        });
        self.browser = Browser::Waiting {
            page,
            _login: login,
        };
    }

    /// For somebody whose browser did not open, or who wants to use another one.
    fn copy_address(&self, cx: &mut Context<Self>) {
        if let Browser::Waiting { page, .. } = &self.browser {
            (self.shared.outside.copy)(page.to_string(), cx);
        }
    }

    fn give_browser_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.beside_browser.focus(window, cx);
        self.browser = Browser::No;
        cx.notify();
    }

    fn render_button(&self, cx: &mut Context<Self>) -> Button {
        let checking = self.checking.is_some();
        let word = match checking {
            true => words::CHECKING,
            false => words::LOG_IN,
        };
        Button::new("log-in", word, Skin::PRIMARY)
            .w_full()
            .h(px(46.))
            .busy(checking)
            .child(word)
            .when(!checking, |button| button.icon(Icon::Right, icon::SMALL))
            .on_click(cx.listener(|this, _, window, cx| this.log_in(window, cx)))
    }

    fn render_browser(&self, cx: &mut Context<Self>) -> Div {
        let part = div()
            .track_focus(&self.beside_browser)
            .flex()
            .flex_col()
            .gap(px(12.));
        let failed = match &self.browser {
            Browser::Opening(_) => return part.child(waiting(false, cx)),
            Browser::Waiting { .. } => return part.child(waiting(true, cx)),
            Browser::Failed(failure) => Some(problem("browser-problem", failure.to_string())),
            Browser::No => None,
        };
        // Without a password it is what the form is for.
        let skin = match self.typed {
            Some(_) => Skin::QUIET,
            None => Skin::PRIMARY,
        };
        part.children(failed).child(
            Button::new("login-browser", words::IN_THE_BROWSER, skin)
                .w_full()
                .h(px(46.))
                .icon(Icon::Link, icon::SMALL)
                .child(words::IN_THE_BROWSER)
                .on_click(cx.listener(|this, _, window, cx| this.start_in_browser(window, cx))),
        )
    }
}

impl Render for LoginForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // As far apart as the parts of every other form there.
        let gap = match self.stands {
            Stands::OnPage if window.viewport_size().width <= px(1100.) => 18.,
            Stands::OnPage => 22.,
            Stands::InDialog { .. } => 20.,
        };
        let below = match self.stands {
            Stands::OnPage => Some(words::NOT_NEEDED),
            Stands::InDialog { during_call } => during_call.then_some(words::DURING_CALL),
        };
        let mut form = div().flex().flex_col().gap(px(gap));
        if let Some(typed) = &self.typed {
            let failed = self.problem.clone();
            form = form
                .child(typed.email.clone())
                .child(typed.password.clone())
                .children(failed.map(|text| problem("login-problem", text)))
                .child(self.render_button(cx))
                .child(div().h(px(1.)).bg(theme::LINE));
        }
        form.child(self.render_browser(cx)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .children(below.into_iter().chain([words::HELP]).map(helper)),
        )
    }
}

/// The browser is open, and the app waits for it.
fn waiting(is_open: bool, cx: &Context<LoginForm>) -> impl IntoElement {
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
                .aria_label(words::GO_ON)
                .test_support()
                .typed(theme::NOTICE)
                .text_color(theme::ACCENT)
                .child(words::GO_ON),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .gap(px(8.))
                .child(
                    small("login-address", "アドレスをコピー")
                        .enabled(is_open)
                        .on_click(cx.listener(|this, _, _, cx| this.copy_address(cx))),
                )
                .child(
                    small("login-cancel", "やめる").on_click(
                        cx.listener(|this, _, window, cx| this.give_browser_up(window, cx)),
                    ),
                ),
        )
}
