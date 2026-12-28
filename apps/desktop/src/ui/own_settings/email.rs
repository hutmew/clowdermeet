//! The own address: whether it is proven, and how it becomes another one.

use std::rc::Rc;

use clowdermeet_protocol::{Account, ErrorCode, MailCode, ProofToken};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, AsyncApp, Context, Div, Entity, EventEmitter, FocusHandle, Role, SharedString,
    Subscription, Task, TestSupportExt as _, Window, div, px,
};
use tokio::sync::oneshot;

use super::{OwnSettings, fit};
use crate::api::Failure;
use crate::backend::Reply;
use crate::ui::Go;
use crate::ui::account::code::{Check, CodeEvent, CodeStep, Wording};
use crate::ui::account::parts::{MOST_EMAIL, Send, TextField};
use crate::ui::account::view::way;
use crate::ui::button::Button;
use crate::ui::choice::{helper, part};
use crate::ui::dialog::{Opened, Sheet, problem_in, said};
use crate::ui::icon::Icon;
use crate::ui::page::problem;
use crate::ui::parts::tag;
use crate::ui::register::proof::submit;
use crate::ui::secret::{PasswordEvent, PasswordField};
use crate::ui::shared::Shared;
use crate::ui::theme;
use crate::ui::words::account::{EMAIL, own as words};
use crate::ui::words::registering::{FORGOT, address_refused, code, start, wrong_address};

/// What the card with the name keeps about the address.
pub(super) struct OwnEmail {
    /// Whether this server sends mail. None until it has said so: then nothing is there yet that needs one.
    mail: Option<bool>,
    /// The server is asked for the mail that proves the address.
    proving: Option<Task<()>>,
    /// Why there was none, or why its code came to nothing.
    problem: Option<SharedString>,
    prove: FocusHandle,
    dialog: Option<Open>,
    _asking: Task<()>,
}

struct Open {
    dialog: Entity<EmailDialog>,
    _subscriptions: [Subscription; 2],
}

impl OwnEmail {
    pub fn new(shared: &Shared, cx: &mut Context<OwnSettings>) -> Self {
        let answer = shared.backend.login_options();
        let asking = cx.spawn(async move |this, cx| {
            let Ok(offered) = answer.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.email.mail = Some(offered.mail);
                if let Some(Open { dialog, .. }) = &this.email.dialog {
                    dialog.update(cx, |dialog, cx| dialog.hear_of_mail(offered.mail, cx));
                }
                cx.notify();
            });
        });
        Self {
            mail: None,
            proving: None,
            problem: None,
            prove: cx.focus_handle(),
            dialog: None,
            _asking: asking,
        }
    }

    /// To draw over the page.
    pub fn dialog(&self) -> Option<Entity<EmailDialog>> {
        self.dialog.as_ref().map(|open| open.dialog.clone())
    }
}

/// Below a field for the present password. Whoever has forgotten it gets a new one with a code, and is here again
/// afterwards.
pub(super) fn forgotten(id: &'static str) -> Button {
    way(id, FORGOT, None)
}

impl OwnSettings {
    /// The address and whether it is proven.
    fn own_email(&self, cx: &App) -> (String, bool) {
        let account = self.shared.login.read(cx).account();
        let own = account.map(|account| (account.email.clone(), account.email_proven));
        // The page does not stand before it is known.
        own.unwrap_or_default()
    }

    /// Whoever has forgotten the password comes back here with a new one.
    pub(super) fn forget_password(&self, cx: &mut Context<Self>) {
        let (email, _) = self.own_email(cx);
        cx.emit(Go::Forgot { email });
    }

    /// The dialog opens once the server has taken the mail.
    fn prove_email(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.email.proving.is_some() {
            return;
        }
        let (address, _) = self.own_email(cx);
        let answer = self.shared.backend.start_new_email(address.clone(), None);
        self.email.problem = None;
        self.email.proving = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.email.proving = None;
                match answer {
                    Ok(started) if this.email.dialog.is_none() => {
                        let (shared, opener) = (this.shared.clone(), this.email.prove.clone());
                        let dialog = cx.new(|cx| {
                            let opened = Opened::new(window, cx).back_to(&opener);
                            EmailDialog::for_own(started.proof, address, opened, shared, window, cx)
                        });
                        this.open(dialog, window, cx);
                    }
                    // They type another one by now.
                    Ok(_) => {}
                    Err(failure) => {
                        this.heard(&failure, cx);
                        this.email.problem = Some(address_refused(&failure, true).into());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Without a field for the password it goes on in the browser.
    fn change_email(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.email.problem = None;
        cx.notify();
        let secrets = self.shared.outside.secrets;
        let label = words::CURRENT_PASSWORD;
        let password =
            PasswordField::new("email-password", label, secrets, theme::PAPER, window, cx);
        let Some(password) = password else {
            return self.show_on_the_web(|this| &mut this.email.problem, cx);
        };
        let shared = self.shared.clone();
        let mail = self.email.mail.unwrap_or(true);
        let dialog = cx.new(|cx| EmailDialog::for_another(mail, password, shared, window, cx));
        self.open(dialog, window, cx);
    }

    fn open(&mut self, dialog: Entity<EmailDialog>, window: &Window, cx: &mut Context<Self>) {
        let subscriptions = [
            cx.subscribe_in(&dialog, window, |this, _, event, window, cx| {
                match event {
                    EmailEvent::Over(why) => this.email.problem = Some(why.clone()),
                    EmailEvent::Closed => {
                        this.email.dialog = None;
                        let (_, is_proven) = this.own_email(cx);
                        if is_proven && this.email.prove.is_focused(window) {
                            // The button that has opened it is gone.
                            this.page.focus.focus(window, cx);
                        }
                    }
                }
                cx.notify();
            }),
            cx.subscribe(&dialog, |this, _, Forgotten, cx| this.forget_password(cx)),
        ];
        self.email.dialog = Some(Open {
            dialog,
            _subscriptions: subscriptions,
        });
    }

    pub(super) fn render_email(&self, cx: &mut Context<Self>) -> Div {
        let (address, is_proven) = self.own_email(cx);
        let may_prove = self.email.mail == Some(true) && !is_proven;
        let mark = (!is_proven).then_some(words::UNPROVEN);
        let said = [address.as_str()].into_iter().chain(mark);
        let said = said.collect::<Vec<_>>().join(" ");
        let line = div()
            .id("own-email")
            .role(Role::Label)
            .aria_label(said)
            .test_support()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().min_w_0().child(address))
            .children(mark.map(tag));
        let is_proving = self.email.proving.is_some();
        let prove = may_prove.then(|| {
            let word = match is_proving {
                true => start::SENDING,
                false => words::PROVE,
            };
            fit("prove-email", word, None)
                .track_focus(&self.email.prove)
                .busy(is_proving)
                .on_click(cx.listener(|this, _, window, cx| this.prove_email(window, cx)))
        });
        // The sign for what opens in the browser.
        let icon = self.password.is_none().then_some(Icon::Link);
        let change = fit("change-email", words::CHANGE, icon)
            .on_click(cx.listener(|this, _, window, cx| this.change_email(window, cx)));
        let failed = self.email.problem.clone();
        part(EMAIL)
            .child(line)
            .children(may_prove.then(|| helper(words::UNPROVEN_TEXT)))
            .child(div().flex().gap(px(10.)).children(prove).child(change))
            .children(failed.map(|text| problem("email-problem", text)))
    }
}

/// Another address for the own account, or proving the one that it has. It takes the keyboard when it is made.
pub(super) struct EmailDialog {
    shared: Shared,
    /// None once it is closed.
    opened: Option<Opened>,
    /// The step with the new address. None for proving the one that is there: that mail has gone out before the dialog
    /// opens.
    first: Option<First>,
    /// The step with the code from the mail, while it is there.
    second: Option<Second>,
}

struct First {
    /// Whether this server sends mail. Without it the new address counts at once.
    mail: bool,
    email: Entity<TextField>,
    password: Entity<PasswordField>,
    /// The server has them.
    sending: Option<Task<()>>,
    problem: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

struct Second {
    /// Where the mail went.
    address: String,
    code: Entity<CodeStep>,
    _events: Subscription,
}

pub(super) enum EmailEvent {
    /// The own address could not be proven with this mail, and this is why. There is no first step to go back to, so
    /// `Closed` follows.
    Over(SharedString),
    Closed,
}

impl EventEmitter<EmailEvent> for EmailDialog {}

/// They do not know the present password.
pub(super) struct Forgotten;

impl EventEmitter<Forgotten> for EmailDialog {}

impl EmailDialog {
    fn for_another(
        mail: bool,
        password: Entity<PasswordField>,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let opened = Some(Opened::new(window, cx));
        let email = TextField::new("new-email", words::NEW_EMAIL, MOST_EMAIL, "", window, cx);
        email.update(cx, |email, cx| {
            if !mail {
                email.hint(words::EMAIL_WITHOUT_MAIL);
            }
            email.focus(window, cx);
        });
        let subscriptions = [
            cx.subscribe_in(&email, window, |this, _, Send, window, cx| {
                this.send(window, cx);
            }),
            cx.subscribe_in(
                &password,
                window,
                |this, _, event, window, cx| match event {
                    PasswordEvent::Send => this.send(window, cx),
                    PasswordEvent::Leave => this.close(window, cx),
                    PasswordEvent::Changed => {}
                },
            ),
        ];
        Self {
            shared,
            opened,
            first: Some(First {
                mail,
                email,
                password,
                sending: None,
                problem: None,
                _subscriptions: subscriptions,
            }),
            second: None,
        }
    }

    /// The mail with the code is on its way to `address`, which the account has already.
    fn for_own(
        proof: ProofToken,
        address: String,
        opened: Opened,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut dialog = Self {
            shared,
            opened: Some(opened),
            first: None,
            second: None,
        };
        dialog.ask_for_code(proof, address, window, cx);
        dialog
    }

    fn hear_of_mail(&mut self, mail: bool, cx: &mut Context<Self>) {
        if let Some(first) = self.first.as_mut().filter(|first| first.mail != mail) {
            first.mail = mail;
            if !mail {
                first
                    .email
                    .update(cx, |email, _| email.hint(words::EMAIL_WITHOUT_MAIL));
            }
            cx.notify();
        }
    }

    /// Gives the keyboard back.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opened) = self.opened.take() {
            opened.close(window, cx);
            cx.emit(EmailEvent::Closed);
        }
    }

    /// The first step, by its button and by Return.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first) = self.first.as_mut().filter(|first| first.sending.is_none()) else {
            return;
        };
        let address = first
            .email
            .update(cx, |email, cx| email.filled_in(window, cx));
        let Some(address) = address else {
            return;
        };
        if first.password.read(cx).is_empty(cx) {
            return first
                .password
                .update(cx, |password, cx| password.refuse_empty(window, cx));
        }
        if let Some(why) = wrong_address(&address, first.mail) {
            return self.refuse(why, window, cx);
        }
        let current = first.password.read(cx).read(cx);
        let backend = &self.shared.backend;
        let answer = backend.start_new_email(address.clone(), Some(current));
        first.problem = None;
        first.sending = Some(cx.spawn_in(window, async move |this, cx| {
            let waiting = match answer.await {
                Ok(started) if started.needs_code => Ok(Some(started.proof)),
                Ok(started) => {
                    let finishing = this.update(cx, |this, cx| {
                        let said = words::EMAIL_CHANGED;
                        finish(&this.shared, said, started.proof, None, &cx.to_async())
                    });
                    let Ok(finishing) = finishing else {
                        return;
                    };
                    finishing.await.map(|_| None)
                }
                Err(failure) => Err(failure),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.sent(waiting, address, window, cx);
            });
        }));
        cx.notify();
    }

    /// `waiting` is the proof that needs a code. Without one the address has become the new one.
    fn sent(
        &mut self,
        waiting: Result<Option<ProofToken>, Failure>,
        address: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = &mut self.first else {
            return;
        };
        first.sending = None;
        cx.notify();
        match waiting {
            Ok(None) => self.close(window, cx),
            Ok(Some(proof)) => {
                // Whatever has been typed since is not what the server knows.
                first
                    .email
                    .update(cx, |email, cx| email.set(&address, window, cx));
                first
                    .password
                    .update(cx, |password, cx| password.clear(window, cx));
                self.ask_for_code(proof, address, window, cx);
            }
            Err(failure) => {
                let login = &self.shared.login;
                login.update(cx, |login, cx| login.heard(&failure, cx));
                match failure {
                    Failure::Refused(ErrorCode::LoginFailed) => {
                        first.problem = Some(words::WRONG_CURRENT.into());
                        first
                            .password
                            .update(cx, |password, cx| password.focus(window, cx));
                    }
                    Failure::Refused(ErrorCode::AddressTaken) => {
                        self.refuse(words::EMAIL_REFUSED, window, cx);
                    }
                    failure => {
                        let why = address_refused(&failure, first.mail);
                        self.refuse(why, window, cx);
                    }
                }
            }
        }
    }

    /// The keyboard goes back to the address.
    fn refuse(
        &mut self,
        why: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(first) = &mut self.first {
            first.problem = Some(why.into());
            first.email.update(cx, |email, cx| email.focus(window, cx));
            cx.notify();
        }
    }

    fn ask_for_code(
        &mut self,
        proof: ProofToken,
        address: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (confirm, said) = match self.first {
            Some(_) => (words::CHANGE_IT, words::EMAIL_CHANGED),
            None => (words::PROVE, words::EMAIL_PROVEN),
        };
        let wording = Wording {
            confirm,
            back: "やめる",
            explain: |failure| failure.to_string(),
        };
        let check: Check = {
            let (shared, proof) = (self.shared.clone(), proof.clone());
            let (dialog, window) = (cx.weak_entity(), window.to_async(cx));
            Rc::new(move |code| {
                let finishing = finish(&shared, said, proof.clone(), Some(code), &window);
                let (dialog, mut window) = (dialog.clone(), window.clone());
                Box::pin(async move {
                    let answer = finishing.await;
                    if let Err(Failure::Refused(ErrorCode::AddressTaken)) = answer {
                        // Somebody was quicker. Only another address helps.
                        let _ = dialog.update_in(&mut window, |dialog, window, cx| {
                            dialog.go_back(words::EMAIL_REFUSED, window, cx);
                        });
                    }
                    answer.map(Some)
                })
            })
        };
        let shared = self.shared.clone();
        let code = cx.new(|cx| CodeStep::new(wording, proof, check, shared, window, cx));
        let events = cx.subscribe_in(&code, window, |this, _, event, window, cx| match event {
            CodeEvent::Right(account) => {
                if account.is_none() {
                    // The answer that had the account was lost.
                    let login = &this.shared.login;
                    login.update(cx, |login, cx| login.look_again(cx));
                }
                this.close(window, cx);
            }
            CodeEvent::TooLate => this.go_back(code::TOO_LATE, window, cx),
            CodeEvent::Back => this.close(window, cx),
        });
        self.second = Some(Second {
            address,
            code,
            _events: events,
        });
        cx.notify();
    }

    /// No code helps any more.
    fn go_back(&mut self, why: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.first.is_none() {
            cx.emit(EmailEvent::Over(why.into()));
            return self.close(window, cx);
        }
        self.second = None;
        self.refuse(why, window, cx);
    }

    fn render_first(&self, first: &First, cx: &mut Context<Self>) -> Div {
        let words = match first.mail {
            true => [start::SEND_CODE, start::SENDING],
            false => [words::CHANGE_IT; 2],
        };
        let forgotten =
            forgotten("email-forgot").on_click(cx.listener(|_, _, _, cx| cx.emit(Forgotten)));
        div()
            .flex()
            .flex_col()
            .gap(BETWEEN)
            .child(first.email.clone())
            .child(below(first.password.clone(), forgotten))
            .children(first.problem.clone().map(problem_in))
            .child(
                submit("email-send", words, first.sending.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
            )
    }

    fn render_second(&self, second: &Second) -> Div {
        let text = match self.first {
            Some(_) => words::sent_to_new_email(&second.address),
            None => code::sent_to(&second.address),
        };
        let text = SharedString::from(text);
        let text = div()
            .id("email-sent")
            .role(Role::Label)
            .aria_label(text.clone())
            .test_support()
            .child(text);
        div()
            .flex()
            .flex_col()
            .gap(BETWEEN)
            .child(said().child(text))
            .child(second.code.clone())
    }
}

/// A field for the present password, and the way for whoever has forgotten it.
pub(super) fn below(password: Entity<PasswordField>, forgotten: Button) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(password)
        .child(forgotten)
}

/// Between the parts of a form in a dialog.
const BETWEEN: gpui_kit::Pixels = px(20.);

/// Takes the proof to the server, with the code from the mail if there was one. The new state of the account counts also
/// if somebody has closed the dialog before the answer comes.
fn finish(
    shared: &Shared,
    said: &'static str,
    proof: ProofToken,
    code: Option<MailCode>,
    app: &AsyncApp,
) -> Reply<Account> {
    let answer = shared.backend.finish_new_email(proof, code);
    let (login, toast) = (shared.login.clone(), shared.toast.clone());
    let (sender, receiver) = oneshot::channel();
    app.spawn(async move |cx| {
        let answer = answer.await;
        if let Ok(account) = &answer {
            cx.update(|cx| {
                // Somebody else may have logged in here meanwhile, or nobody is any more.
                let own = login.read(cx).account();
                if own.is_some_and(|own| own.id == account.id) {
                    login.update(cx, |login, cx| login.changed(account.clone(), cx));
                    toast.update(cx, |toast, cx| toast.say(said, cx));
                }
            });
        }
        let _ = sender.send(answer);
    })
    .detach();
    // It is only dropped with the app.
    Box::pin(async move { receiver.await.unwrap_or(Err(Failure::Unreachable)) })
}

impl Render for EmailDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(opened) = &self.opened else {
            return div().into_any_element();
        };
        let title = match self.first {
            Some(_) => words::CHANGE_EMAIL,
            None => words::PROVE_EMAIL,
        };
        let content = match (&self.second, &self.first) {
            (Some(second), _) => self.render_second(second),
            (None, Some(first)) => self.render_first(first, cx),
            (None, None) => div(),
        };
        let sheet = Sheet {
            id: "email-dialog",
            title: title.into(),
            content: content.into_any_element(),
            foot: None,
            // The next mail could only be asked for a minute later, and the code of this one would be worth nothing.
            stays_open: self.second.is_some(),
        };
        let dialog = cx.entity();
        let close = move |window: &mut Window, cx: &mut App| {
            dialog.update(cx, |dialog, cx| dialog.close(window, cx));
        };
        sheet.render(opened, close, window, cx).into_any_element()
    }
}
