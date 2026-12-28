//! Where somebody makes an account: first the address, then the code from the mail, then the name and the password.

pub(super) mod proof;

use clowdermeet_protocol::{
    ErrorCode, LoginOptions, ProofStarted, ProofToken, RegisteringOffer, RegistrationLinkToken,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, SharedString, Subscription, Task, Window,
};

use super::Go;
use super::account::parts::{Send, TextField};
use super::icon::Icon;
use super::page::problem;
use super::secret::{PasswordEvent, PasswordField, is_too_short};
use super::shared::Shared;
use super::words::account::{CHECKING, NAME_IS_SEEN, own::PASSWORD_HINT};
use super::words::registering::{REGISTER, address_refused, code, finish, start, wrong_address};
use crate::api::Failure;
use proof::{Code, ProofPage, Steps, password_refused, submit};

pub struct Register {
    page: ProofPage,
    /// None until the server has said it.
    offered: Option<LoginOptions>,
    /// With which they register, if they have one.
    link: Option<RegistrationLinkToken>,
    link_field: LinkField,
    pasted: Entity<TextField>,
    email: Entity<TextField>,
    step: Step,
    /// The server has the first or the last step.
    sending: Option<Task<()>>,
    problem: Option<SharedString>,
    _send: [Subscription; 2],
}

/// The field for a link.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkField {
    /// None is needed, or it has come along.
    Hidden,
    Needed,
    /// It may stay empty: another address could do without a link.
    Optional,
}

enum Step {
    Address,
    Code(Code),
    Name(Last),
    /// Nobody registers here.
    Closed,
}

struct Last {
    proof: ProofToken,
    name: Entity<TextField>,
    password: Entity<PasswordField>,
    _send: [Subscription; 2],
}

/// Longer than any link of ours.
const LONGEST_LINK: usize = 500;

impl EventEmitter<Go> for Register {}

impl Register {
    /// `email` is what somebody has typed before they came here.
    pub fn new(
        link: Option<RegistrationLinkToken>,
        email: &str,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let pasted = TextField::new("register-link", start::LINK, LONGEST_LINK, "", window, cx);
        pasted.update(cx, |pasted, _| pasted.hint(start::LINK_HINT));
        let email = TextField::email("register-email", email, window, cx);
        let send = [&pasted, &email].map(|field| {
            cx.subscribe_in(field, window, |this, _, Send, window, cx| {
                this.send(window, cx);
            })
        });
        let mut register = Self {
            page: ProofPage::new("register-page", Icon::People, shared, cx),
            offered: None,
            link,
            link_field: LinkField::Hidden,
            pasted,
            email,
            step: Step::Address,
            sending: None,
            problem: None,
            _send: send,
        };
        ProofPage::ask(&mut register, window, cx);
        register
    }

    fn sends_mail(&self) -> bool {
        self.offered.as_ref().is_some_and(|offered| offered.mail)
    }

    fn first_field(&self) -> &Entity<TextField> {
        match self.link_field {
            LinkField::Hidden => &self.email,
            LinkField::Needed | LinkField::Optional => &self.pasted,
        }
    }

    /// The keyboard goes to the field that `why` is about, or to the first one.
    fn refuse(
        &mut self,
        why: impl Into<SharedString>,
        field: &Entity<TextField>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.problem = Some(why.into());
        field.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    /// The first step, by its button and by Return.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sending.is_some() {
            return;
        }
        let (pasted, email) = (self.pasted.clone(), self.email.clone());
        let is_needed = self.link_field == LinkField::Needed;
        if is_needed
            && pasted
                .update(cx, |field, cx| field.filled_in(window, cx))
                .is_none()
        {
            return;
        }
        let Some(address) = email.update(cx, |field, cx| field.filled_in(window, cx)) else {
            return;
        };
        let link = match self.link_field {
            LinkField::Hidden => self.link.clone(),
            LinkField::Needed | LinkField::Optional => {
                let typed = pasted.read(cx).text(cx);
                let link = RegistrationLinkToken::from_link(&typed);
                if link.is_none() && !typed.is_empty() {
                    return self.refuse(start::NO_LINK, &pasted, window, cx);
                }
                link
            }
        };
        if let Some(why) = wrong_address(&address, self.sends_mail()) {
            return self.refuse(why, &email, window, cx);
        }
        let backend = &self.page.shared.backend;
        let answer = backend.start_registering(address.clone(), link.clone());
        self.problem = None;
        self.sending = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                match answer {
                    Ok(started) => {
                        // Whatever has been typed since is not what the server knows.
                        this.email
                            .update(cx, |email, cx| email.set(&address, window, cx));
                        this.link = link;
                        this.started(started, window, cx);
                    }
                    Err(failure) => this.not_started(&failure, window, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn started(
        &mut self,
        ProofStarted { proof, needs_code }: ProofStarted,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match needs_code {
            true => {
                let shared = self.page.shared.clone();
                self.step = Step::Code(Code::new(proof, shared, window, cx));
            }
            false => self.go_on(proof, window, cx),
        }
    }

    fn not_started(&mut self, failure: &Failure, window: &mut Window, cx: &mut Context<Self>) {
        let mut why = address_refused(failure, self.sends_mail());
        let mut field = None;
        if let Failure::Refused(code) = failure {
            match code {
                ErrorCode::RegisteringClosed => return self.close(window, cx),
                ErrorCode::NotFound => {
                    if self.link_field == LinkField::Hidden {
                        self.link_field = LinkField::Needed;
                    }
                    why = start::LINK_USELESS.to_owned();
                    field = Some(&self.pasted);
                }
                // The setting is another one since this page was opened.
                ErrorCode::LinkNeeded => {
                    self.link_field = LinkField::Needed;
                    field = Some(&self.pasted);
                }
                ErrorCode::AddressNotAllowed => {
                    self.link_field = LinkField::Optional;
                    field = Some(&self.email);
                }
                ErrorCode::InvalidRequest => field = Some(&self.email),
                _ => {}
            }
        }
        let field = field.unwrap_or_else(|| self.first_field()).clone();
        self.refuse(why, &field, window, cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Closed;
        self.page.focus_message(window, cx);
        cx.notify();
    }

    /// The last step, by its button and by Return.
    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Step::Name(last), None) = (&self.step, &self.sending) else {
            return;
        };
        let name = last.name.update(cx, |name, cx| name.filled_in(window, cx));
        let Some(name) = name else {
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
        let answer = backend.register(last.proof.clone(), name, password);
        self.problem = None;
        self.sending = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                match answer {
                    Ok(_) => cx.emit(Go::LogIn),
                    // Somebody was faster in another window. The page says who is logged in now, and can still go on.
                    Err(Failure::OtherLogin) => {}
                    Err(failure) => this.not_finished(&failure, was_short, window, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn not_finished(
        &mut self,
        failure: &Failure,
        was_short: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mut why, mut is_password) = password_refused(failure, was_short);
        if let Failure::Refused(code) = failure {
            match code {
                ErrorCode::RegisteringClosed => return self.close(window, cx),
                ErrorCode::NotFound => return self.go_back(Some(code::TOO_LATE), window, cx),
                ErrorCode::LinkNeeded | ErrorCode::AddressNotAllowed => {
                    if self.link.is_none() {
                        // The setting is another one since the first step, which says now what it would have said.
                        self.go_back(None, window, cx);
                        return self.not_started(failure, window, cx);
                    }
                    (why, is_password) = (finish::LINK_OVER.into(), false);
                }
                // With mail it is their own, and they can log in. Without it somebody may only have mistyped theirs.
                ErrorCode::AddressTaken if !self.sends_mail() => {
                    self.go_back(None, window, cx);
                    let email = self.email.clone();
                    return self.refuse(failure.to_string(), &email, window, cx);
                }
                _ => {}
            }
        }
        let Step::Name(last) = &self.step else {
            return;
        };
        match is_password {
            true => last
                .password
                .update(cx, |password, cx| password.focus(window, cx)),
            false => last.name.update(cx, |name, cx| name.focus(window, cx)),
        }
        self.problem = Some(why);
    }

    fn render_address(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let words = match self.sends_mail() {
            true => [start::SEND_CODE, start::SENDING],
            false => [start::NEXT, CHECKING],
        };
        let button = submit("register-send", words, self.sending.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)));
        let link = (self.link_field != LinkField::Hidden).then(|| self.pasted.clone());
        link.into_iter()
            .chain([self.email.clone()])
            .map(IntoElement::into_any_element)
            .chain(self.render_problem())
            .chain([button.into_any_element()])
            .collect()
    }

    fn render_name(&self, last: &Last, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let words = [finish::REGISTER, finish::REGISTERING];
        let button = submit("register-finish", words, self.sending.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.finish(window, cx)));
        let fields = [
            last.name.clone().into_any_element(),
            last.password.clone().into_any_element(),
        ];
        fields
            .into_iter()
            .chain(self.render_problem())
            .chain([button.into_any_element()])
            .collect()
    }

    fn render_problem(&self) -> Option<AnyElement> {
        let why = self.problem.clone()?;
        Some(problem("register-problem", why).into_any_element())
    }
}

impl Steps for Register {
    fn page(&mut self) -> &mut ProofPage {
        &mut self.page
    }

    fn begin(&mut self, offered: LoginOptions, window: &mut Window, cx: &mut Context<Self>) {
        let hint = match offered.mail {
            true => start::EMAIL_HINT,
            false => start::EMAIL_HINT_WITHOUT_MAIL,
        };
        self.email.update(cx, |email, _| email.hint(hint));
        let registering = offered.registering;
        self.offered = Some(offered);
        match registering {
            RegisteringOffer::Closed => return self.close(window, cx),
            RegisteringOffer::Link if self.link.is_none() => self.link_field = LinkField::Needed,
            RegisteringOffer::Link | RegisteringOffer::Free => {}
        }
        self.first_field()
            .update(cx, |field, cx| field.focus(window, cx));
    }

    fn go_on(&mut self, proof: ProofToken, window: &mut Window, cx: &mut Context<Self>) {
        let password = self
            .page
            .password("register-password", "パスワード", window, cx);
        let Some(password) = password else {
            // The form for logging in opens this page in the browser then.
            return cx.emit(Go::LogIn);
        };
        password.update(cx, |password, _| password.hint(PASSWORD_HINT));
        let name = TextField::name("register-name", "", window, cx);
        name.update(cx, |name, cx| {
            name.hint(NAME_IS_SEEN);
            name.focus(window, cx);
        });
        let send = [
            cx.subscribe_in(&name, window, |this, _, Send, window, cx| {
                this.finish(window, cx);
            }),
            cx.subscribe_in(&password, window, |this, _, event, window, cx| {
                if let PasswordEvent::Send = event {
                    this.finish(window, cx);
                }
            }),
        ];
        self.problem = None;
        self.step = Step::Name(Last {
            proof,
            name,
            password,
            _send: send,
        });
        cx.notify();
    }

    fn go_back(&mut self, why: Option<&'static str>, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Address;
        self.problem = why.map(Into::into);
        self.first_field()
            .update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }
}

impl Render for Register {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(offered) = &self.offered else {
            return self.page.render_asking(window, cx);
        };
        let address = self.email.read(cx).text(cx);
        match &self.step {
            Step::Address => {
                let parts = self.render_address(cx);
                self.page
                    .render_step(REGISTER, start::ABOUT, parts, window, cx)
            }
            Step::Code(code) => {
                let parts = [code.step.clone().into_any_element()];
                self.page
                    .render_step(code::TITLE, &code::sent_to(&address), parts, window, cx)
            }
            Step::Name(last) => {
                let parts = self.render_name(last, cx);
                self.page
                    .render_step(finish::TITLE, &address, parts, window, cx)
            }
            Step::Closed => self.page.render_no_way(
                start::CLOSED,
                start::CLOSED_TEXT,
                offered.contact.as_deref(),
                window,
                cx,
            ),
        }
    }
}
