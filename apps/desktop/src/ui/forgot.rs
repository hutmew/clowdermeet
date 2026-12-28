//! Where somebody gets a new password who has forgotten theirs: first the address, then the code from the mail, then the
//! password.

use clowdermeet_protocol::{ErrorCode, LoginOptions, ProofToken};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, SharedString, Subscription, Task, Window,
};

use super::Go;
use super::account::parts::{Send, TextField};
use super::icon::Icon;
use super::page::problem;
use super::register::proof::{Code, ProofPage, Steps, password_refused, submit};
use super::secret::{PasswordEvent, PasswordField, is_too_short};
use super::shared::Shared;
use super::words::account::own::{ENDS_OTHERS, NEW_PASSWORD, PASSWORD_HINT};
use super::words::registering::{address_refused, code, forgotten as words, start, wrong_address};
use crate::api::Failure;

pub struct Forgot {
    page: ProofPage,
    /// None until the server has said it.
    offered: Option<LoginOptions>,
    email: Entity<TextField>,
    step: Step,
    /// The server has the first or the last step.
    sending: Option<Task<()>>,
    problem: Option<SharedString>,
    _send: Subscription,
}

enum Step {
    Address,
    Code(Code),
    Password(Last),
}

struct Last {
    proof: ProofToken,
    password: Entity<PasswordField>,
    _send: Subscription,
}

impl EventEmitter<Go> for Forgot {}

impl Forgot {
    /// `email` is what somebody has typed before they came here, or the address of their account.
    pub fn new(email: &str, shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let email = TextField::email("forgot-email", email, window, cx);
        let send = cx.subscribe_in(&email, window, |this, _, Send, window, cx| {
            this.send(window, cx);
        });
        let mut forgot = Self {
            page: ProofPage::new("forgot-page", Icon::Settings, shared, cx),
            offered: None,
            email,
            step: Step::Address,
            sending: None,
            problem: None,
            _send: send,
        };
        ProofPage::ask(&mut forgot, window, cx);
        forgot
    }

    /// The keyboard goes back to the address.
    fn refuse(
        &mut self,
        why: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.problem = Some(why.into());
        self.email.update(cx, |email, cx| email.focus(window, cx));
        cx.notify();
    }

    /// The first step, by its button and by Return.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sending.is_some() {
            return;
        }
        let address = self
            .email
            .update(cx, |email, cx| email.filled_in(window, cx));
        let Some(address) = address else {
            return;
        };
        if let Some(why) = wrong_address(&address, true) {
            return self.refuse(why, window, cx);
        }
        let backend = &self.page.shared.backend;
        let answer = backend.start_password_reset(address.clone());
        self.problem = None;
        self.sending = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                match answer {
                    // It is the same whether somebody has this address or not, and so is the next step.
                    Ok(started) => {
                        // Whatever has been typed since is not what the server knows.
                        this.email
                            .update(cx, |email, cx| email.set(&address, window, cx));
                        let shared = this.page.shared.clone();
                        this.step = Step::Code(Code::new(started.proof, shared, window, cx));
                    }
                    Err(failure) => this.refuse(address_refused(&failure, true), window, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The last step, by its button and by Return.
    fn set(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Step::Password(last), None) = (&self.step, &self.sending) else {
            return;
        };
        let password = last.password.read(cx);
        if password.is_empty(cx) {
            return last
                .password
                .update(cx, |password, cx| password.refuse_empty(window, cx));
        }
        let password = password.read(cx);
        let was_short = is_too_short(&password);
        let backend = &self.page.shared.backend;
        let answer = backend.reset_password(last.proof.clone(), password);
        self.problem = None;
        self.sending = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                match answer {
                    Ok(_) => cx.emit(Go::LogIn),
                    // Somebody was faster in another window. The page says who is logged in now, and can still go on.
                    Err(Failure::OtherLogin) => {}
                    Err(Failure::Refused(ErrorCode::NotFound)) => {
                        this.go_back(Some(code::TOO_LATE), window, cx);
                    }
                    Err(failure) => {
                        let (why, _) = password_refused(&failure, was_short);
                        this.problem = Some(why);
                        if let Step::Password(last) = &this.step {
                            last.password
                                .update(cx, |password, cx| password.focus(window, cx));
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The form of the first or of the last step.
    fn render_form(&self, field: AnyElement, button: AnyElement) -> Vec<AnyElement> {
        let why = self.problem.clone();
        let why = why.map(|why| problem("forgot-problem", why).into_any_element());
        [field].into_iter().chain(why).chain([button]).collect()
    }
}

impl Steps for Forgot {
    fn page(&mut self) -> &mut ProofPage {
        &mut self.page
    }

    fn begin(&mut self, offered: LoginOptions, window: &mut Window, cx: &mut Context<Self>) {
        match offered.mail {
            true => self.email.update(cx, |email, cx| email.focus(window, cx)),
            false => self.page.focus_message(window, cx),
        }
        self.offered = Some(offered);
    }

    fn go_on(&mut self, proof: ProofToken, window: &mut Window, cx: &mut Context<Self>) {
        let password = self
            .page
            .password("forgot-password", NEW_PASSWORD, window, cx);
        let Some(password) = password else {
            // The form for logging in opens this page in the browser then.
            return cx.emit(Go::LogIn);
        };
        password.update(cx, |password, cx| {
            password.hint(PASSWORD_HINT);
            password.hint(ENDS_OTHERS);
            password.focus(window, cx);
        });
        let send = cx.subscribe_in(&password, window, |this, _, event, window, cx| {
            if let PasswordEvent::Send = event {
                this.set(window, cx);
            }
        });
        self.problem = None;
        self.step = Step::Password(Last {
            proof,
            password,
            _send: send,
        });
        cx.notify();
    }

    fn go_back(&mut self, why: Option<&'static str>, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Address;
        self.problem = why.map(Into::into);
        self.email.update(cx, |email, cx| email.focus(window, cx));
        cx.notify();
    }
}

impl Render for Forgot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(offered) = &self.offered else {
            return self.page.render_asking(window, cx);
        };
        // Nobody can prove an address without a mail.
        if !offered.mail {
            let contact = offered.contact.as_deref();
            return self.page.render_no_way(
                words::NOT_HERE,
                words::NOT_HERE_TEXT,
                contact,
                window,
                cx,
            );
        }
        let address = self.email.read(cx).text(cx);
        let is_busy = self.sending.is_some();
        match &self.step {
            Step::Address => {
                let button = submit("forgot-send", [start::SEND_CODE, start::SENDING], is_busy)
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)));
                let field = self.email.clone().into_any_element();
                let parts = self.render_form(field, button.into_any_element());
                self.page
                    .render_step(words::TITLE, words::ABOUT, parts, window, cx)
            }
            Step::Code(code) => {
                let parts = [code.step.clone().into_any_element()];
                let text = words::sent_to(&address);
                self.page.render_step(code::TITLE, &text, parts, window, cx)
            }
            Step::Password(last) => {
                let button = submit("forgot-set", [words::SET, words::SETTING], is_busy)
                    .on_click(cx.listener(|this, _, window, cx| this.set(window, cx)));
                let field = last.password.clone().into_any_element();
                let parts = self.render_form(field, button.into_any_element());
                self.page
                    .render_step(words::NEW_PASSWORD, &address, parts, window, cx)
            }
        }
    }
}
