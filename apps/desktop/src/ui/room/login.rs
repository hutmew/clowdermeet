//! Logging in during the call. The call goes on meanwhile.

use clowdermeet_protocol::Role;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Role as Aria, Task, TestSupportExt as _, Window, div, px};

use super::{Over, RoomView};
use crate::api::Failure;
use crate::ui::account::view::waiting;
use crate::ui::account::{Attempt, LoginEvent};
use crate::ui::button::{Button, Skin};
use crate::ui::dialog::{Opened, Sheet, problem_in, said, wide};
use crate::ui::words::login as words;

pub(super) struct LoginDialog {
    opened: Opened,
    step: Step,
}

enum Step {
    /// How far that is, the login itself knows.
    LoggingIn,
    /// The server works out the role again.
    Identifying(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    /// The server has not answered to that.
    Failed(Failure),
    /// The account has no place in this meeting.
    Stranger,
}

impl RoomView {
    pub(super) fn open_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let step = match self.login.read(cx).is_logged_in() {
            true => Step::Stranger,
            false => {
                self.login.update(cx, |login, cx| login.start(cx));
                Step::LoggingIn
            }
        };
        self.open(
            |opened| Over::Login(LoginDialog { opened, step }),
            window,
            cx,
        );
    }

    pub(super) fn on_login(
        &mut self,
        event: &LoginEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            LoginEvent::LoggedIn => self.identify(window, cx),
            // The server knows it already, and with it our role.
            LoginEvent::LoggedOut { .. } => {}
        }
    }

    fn identify(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = self.backend.identify(self.access.clone());
        let step = Step::Identifying(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Role::Guest) => this.set_step(Step::Stranger, cx),
                // Our own line in the list changes in a moment, and with it the buttons.
                Ok(_) => {
                    if let Some(Over::Login(_)) = this.over {
                        this.close_dialog(window, cx);
                    }
                }
                Err(failure) => this.set_step(Step::Failed(failure), cx),
            });
        }));
        self.set_step(step, cx);
    }

    fn set_step(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(Over::Login(dialog)) = &mut self.over {
            dialog.step = step;
            cx.notify();
        }
    }
}

impl LoginDialog {
    pub(super) fn close(self, window: &mut Window, cx: &mut Context<RoomView>) {
        self.opened.close(window, cx);
    }

    pub(super) fn render(
        &self,
        room: &RoomView,
        window: &mut Window,
        cx: &mut Context<RoomView>,
    ) -> AnyElement {
        let login = &room.login;
        let close = RoomView::closing(cx);
        let start = |word: &'static str, cx: &mut Context<RoomView>| {
            wide(Button::new("login", word, Skin::PRIMARY))
                .child(word)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_step(Step::LoggingIn, cx);
                    this.login.update(cx, |login, cx| login.start(cx));
                }))
        };
        let on = || said().child(words::DURING_CALL);
        let attempt = login.read(cx).attempt().clone();
        let (content, foot) = match (&self.step, attempt) {
            (Step::LoggingIn | Step::Stranger, Attempt::Opening | Attempt::Waiting(_)) => {
                (on().child(waiting(login, cx)), None)
            }
            (Step::LoggingIn | Step::Stranger, Attempt::Failed(failure)) => (
                on().child(problem_in(failure.to_string().into())),
                Some(start(words::LOG_IN, cx)),
            ),
            (Step::LoggingIn, Attempt::None) => (on(), Some(start(words::LOG_IN, cx))),
            (Step::Identifying(_), _) => (on(), None),
            (Step::Failed(failure), _) => (
                on().child(problem_in(failure.to_string().into())),
                Some(
                    wide(Button::new("identify-again", "もう一度試す", Skin::PRIMARY))
                        .child("もう一度試す")
                        .on_click(cx.listener(|this, _, window, cx| this.identify(window, cx))),
                ),
            ),
            (Step::Stranger, Attempt::None) => {
                let name = login.read(cx).name().unwrap_or_default().to_owned();
                let text = words::not_invited(&name);
                let why = div()
                    .id("not-invited")
                    .role(Aria::Status)
                    .aria_label(text.clone())
                    .test_support()
                    .child(text);
                (said().child(why), Some(start(words::OTHER_ACCOUNT, cx)))
            }
        };
        let foot = foot.map(|first| {
            let closing = close.clone();
            let closed = wide(Button::new("login-close", "閉じる", Skin::NORMAL))
                .child("閉じる")
                .on_click(move |_, window, cx| closing(window, cx));
            div()
                .flex()
                .gap(px(10.))
                .child(first)
                .child(closed)
                .into_any_element()
        });
        let sheet = Sheet {
            id: "login-dialog",
            title: words::LOG_IN.into(),
            content: content.into_any_element(),
            foot,
        };
        sheet
            .render(&self.opened, close, window, cx)
            .into_any_element()
    }
}
