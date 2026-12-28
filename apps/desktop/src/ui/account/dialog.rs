//! Logging in over the page before joining, and over the call. The call goes on meanwhile.

use clowdermeet_protocol::{InviteToken, Role};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, Role as Aria, SharedString, Subscription, Task,
    TestSupportExt as _, Window, div, px,
};

use super::LoginEvent;
use super::form::{Leave, LoginForm, Stands};
use crate::api::Failure;
use crate::backend::{Reply, RoomAccess};
use crate::ui::Go;
use crate::ui::button::{Button, Skin};
use crate::ui::dialog::{Opened, Sheet, paragraph, problem_in, said, wide};
use crate::ui::shared::Shared;
use crate::ui::words::account as words;

/// It takes the keyboard when it is made. Whoever has made it draws it over everything else, and drops it after
/// `Closed`.
pub struct LoginDialog {
    shared: Shared,
    place: Place,
    opened: Option<Opened>,
    step: Step,
    _login: Subscription,
}

/// The meeting in which somebody wants to be more than a guest.
pub enum Place {
    BeforeJoining(InviteToken),
    InCall(RoomAccess),
}

/// The account has a place in the meeting now, or the person has closed the dialog.
pub struct Closed;

impl EventEmitter<Closed> for LoginDialog {}

/// From the form. The dialog stays open meanwhile, and closes by itself when somebody has got a login that way.
impl EventEmitter<Go> for LoginDialog {}

enum Step {
    Form(
        Entity<LoginForm>,
        #[expect(dead_code, reason = "dropping them ends it")] [Subscription; 2],
    ),
    /// The server works out the role again, and whose login it is.
    Identifying(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    /// The server has not answered to that.
    Failed(Failure),
    /// The account has no place in this meeting.
    Stranger,
}

impl LoginDialog {
    pub fn new(place: Place, shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let opened = Some(Opened::new(window, cx));
        let is_logged_in = shared.login.read(cx).is_logged_in();
        let login = cx.subscribe_in(&shared.login, window, |this, _, event, window, cx| {
            match event {
                LoginEvent::LoggedIn => this.identify(window, cx),
                // What somebody types there stays.
                LoginEvent::LoggedOut if matches!(this.step, Step::Form(..)) => {}
                // In another window, or on another device. Then nobody is a stranger here.
                LoginEvent::LoggedOut => this.show_form(window, cx),
            }
        });
        let mut dialog = Self {
            shared,
            place,
            opened,
            step: Step::Identifying(Task::ready(())),
            _login: login,
        };
        // During a call nothing else says why the login that is there does not help.
        match is_logged_in && dialog.is_during_call() {
            true => dialog.identify(window, cx),
            false => dialog.show_form(window, cx),
        }
        dialog
    }

    /// Gives the keyboard back.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opened) = self.opened.take() {
            opened.close(window, cx);
            cx.emit(Closed);
        }
    }

    /// What had the keyboard before goes away with its step.
    fn go_to(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.step = step;
        if let Some(opened) = &self.opened {
            opened.focus(window, cx);
        }
        cx.notify();
    }

    fn show_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stands = Stands::InDialog {
            during_call: self.is_during_call(),
        };
        let shared = self.shared.clone();
        let form = cx.new(|cx| LoginForm::new(stands, shared, window, cx));
        let subscriptions = [
            cx.subscribe_in(&form, window, |this, _, Leave, window, cx| {
                this.close(window, cx);
            }),
            cx.subscribe(&form, |_, _, go: &Go, cx| cx.emit(go.clone())),
        ];
        self.go_to(Step::Form(form, subscriptions), window, cx);
    }

    fn identify(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        let role: Reply<Role> = match &self.place {
            Place::InCall(access) => backend.identify(access.clone()),
            Place::BeforeJoining(invite) => {
                let info = backend.invite(invite.clone());
                Box::pin(async move { Ok(info.await?.role) })
            }
        };
        let asking = cx.spawn_in(window, async move |this, cx| {
            let stranger = match role.await {
                // Without a login everybody is a guest. It may have ended meanwhile, and the account can have a place here.
                Ok(Role::Guest) => backend.account().await.map(Some),
                Ok(_) => Ok(None),
                Err(failure) => Err(failure),
            };
            let _ = this.update_in(cx, |this, window, cx| match stranger {
                Ok(Some(account)) => {
                    let login = &this.shared.login;
                    login.update(cx, |login, cx| login.changed(account, cx));
                    this.go_to(Step::Stranger, window, cx);
                }
                // The screen below shows the new role by itself.
                Ok(None) => this.close(window, cx),
                Err(failure) => {
                    let login = &this.shared.login;
                    login.update(cx, |login, cx| login.heard(&failure, cx));
                    this.go_to(Step::Failed(failure), window, cx);
                }
            });
        });
        self.go_to(Step::Identifying(asking), window, cx);
    }

    fn is_during_call(&self) -> bool {
        matches!(self.place, Place::InCall(_))
    }

    /// The first button, and beside it the one that closes the dialog.
    fn foot(first: Button, cx: &Context<Self>) -> AnyElement {
        let closed = wide(Button::new("login-close", "閉じる", Skin::NORMAL))
            .child("閉じる")
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)));
        div()
            .flex()
            .gap(px(10.))
            .child(first)
            .child(closed)
            .into_any_element()
    }
}

impl Render for LoginDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(opened) = &self.opened else {
            return div().into_any_element();
        };
        let connected = self
            .is_during_call()
            .then(|| paragraph("during-call", words::DURING_CALL));
        let (content, foot) = match &self.step {
            Step::Form(form, _) => (form.clone().into_any_element(), None),
            Step::Identifying(_) => {
                let checking = status("identifying", words::CHECKING);
                (
                    said()
                        .child(checking)
                        .children(connected)
                        .into_any_element(),
                    None,
                )
            }
            Step::Failed(failure) => {
                let again = wide(Button::new("identify-again", "もう一度試す", Skin::PRIMARY))
                    .child("もう一度試す")
                    .on_click(cx.listener(|this, _, window, cx| this.identify(window, cx)));
                let failure = problem_in(failure.to_string().into());
                let content = said().child(failure).children(connected);
                (content.into_any_element(), Some(Self::foot(again, cx)))
            }
            Step::Stranger => {
                let login = self.shared.login.read(cx);
                let why = words::not_invited(login.name().unwrap_or_default());
                let other = wide(Button::new("login", words::OTHER_ACCOUNT, Skin::NORMAL))
                    .child(words::OTHER_ACCOUNT)
                    .on_click(cx.listener(|this, _, window, cx| this.show_form(window, cx)));
                let content = said().child(status("not-invited", why)).children(connected);
                (content.into_any_element(), Some(Self::foot(other, cx)))
            }
        };
        let sheet = Sheet {
            id: "login-dialog",
            title: words::LOG_IN.into(),
            content,
            foot,
            stays_open: false,
        };
        let dialog = cx.entity();
        let close = move |window: &mut Window, cx: &mut App| {
            dialog.update(cx, |dialog, cx| dialog.close(window, cx));
        };
        sheet.render(opened, close, window, cx).into_any_element()
    }
}

fn status(id: &'static str, text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    div()
        .id(id)
        .role(Aria::Status)
        .aria_label(text.clone())
        .test_support()
        .child(text)
}
