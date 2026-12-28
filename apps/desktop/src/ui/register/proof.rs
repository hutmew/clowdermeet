//! What the pages for a new account and for a forgotten password have in common: what stands around their steps, the step
//! with the code, and what they have to know of the server before the first one.

use std::rc::Rc;

use clowdermeet_protocol::{ErrorCode, LoginOptions, ProofToken};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, Role, SharedString, Subscription, Task,
    TestSupportExt as _, Window, div, px,
};

use crate::api::Failure;
use crate::ui::account::code::{Check, CodeEvent, CodeStep, Wording};
use crate::ui::account::parts::lead;
use crate::ui::backdrop::Behind;
use crate::ui::button::{Button, Skin};
use crate::ui::icon::{self, Icon};
use crate::ui::page::{Page, intro, landing, sentences};
use crate::ui::secret::PasswordField;
use crate::ui::shared::Shared;
use crate::ui::words::account::LOG_IN;
use crate::ui::words::account::own::TOO_SHORT;
use crate::ui::words::registering::{self, code, finish};
use crate::ui::{Go, page_state, theme, words};

/// One of the two pages. What it does not have in common with the other one is in its steps.
pub trait Steps: Render + EventEmitter<Go> + Sized {
    fn page(&mut self) -> &mut ProofPage;

    /// The server has said what it offers. Now there is a first step, or a page that says why not.
    fn begin(&mut self, offered: LoginOptions, window: &mut Window, cx: &mut Context<Self>);

    /// The address is theirs. What is left is the last step.
    fn go_on(&mut self, proof: ProofToken, window: &mut Window, cx: &mut Context<Self>);

    /// To the first step, with the address filled in. `why` is what stands there then.
    fn go_back(&mut self, why: Option<&'static str>, window: &mut Window, cx: &mut Context<Self>);
}

/// What stands around the steps, and in their place as long as there are none.
pub struct ProofPage {
    pub shared: Shared,
    id: &'static str,
    icon: Icon,
    around: Page,
    /// For whatever is only a message.
    message: Page,
    asking: Asking,
    _login: Subscription,
}

/// What does this server offer to people without a login?
enum Asking {
    Waits(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    Failed(Failure),
}

/// The second step, while it is there.
pub struct Code {
    pub step: Entity<CodeStep>,
    _events: Subscription,
}

impl ProofPage {
    pub fn new<Screen: Steps>(
        id: &'static str,
        icon: Icon,
        shared: Shared,
        cx: &mut Context<Screen>,
    ) -> Self {
        Self {
            id,
            icon,
            around: Page::new(Behind::Lines, &shared, cx),
            message: Page::new(Behind::Glow, &shared, cx),
            asking: Asking::Waits(Task::ready(())),
            _login: cx.observe(&shared.login, |_, _, cx| cx.notify()),
            shared,
        }
    }

    /// Asks the server what it offers. `Steps::begin` comes with the answer.
    pub fn ask<Screen: Steps>(screen: &mut Screen, window: &mut Window, cx: &mut Context<Screen>) {
        let page = screen.page();
        page.focus_message(window, cx);
        let answer = page.shared.backend.login_options();
        page.asking = Asking::Waits(cx.spawn_in(window, async move |screen, cx| {
            let answer = answer.await;
            let _ = screen.update_in(cx, |screen, window, cx| {
                match answer {
                    Ok(offered) => screen.begin(offered, window, cx),
                    Err(failure) => screen.page().asking = Asking::Failed(failure),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// For whatever has nothing to fill in.
    pub fn focus_message(&self, window: &mut Window, cx: &mut App) {
        self.message.focus.focus(window, cx);
    }

    /// Before the server has answered, or when it has not.
    pub fn render_asking<Screen: Steps>(
        &self,
        window: &Window,
        cx: &mut Context<Screen>,
    ) -> AnyElement {
        let content = match &self.asking {
            Asking::Waits(_) => page_state::loading(window).into_any_element(),
            Asking::Failed(failure) => {
                let screen = cx.entity();
                let reload = move |window: &mut Window, cx: &mut App| {
                    screen.update(cx, |screen, cx| Self::ask(screen, window, cx));
                };
                page_state::failed(failure.to_string(), reload, window).into_any_element()
            }
        };
        let bar = self.message.way_to_login(cx);
        self.render_message(bar, content, window, cx)
    }

    /// In place of the first step, where that would lead nowhere. `contact` is what the server says about whom to ask.
    pub fn render_no_way(
        &self,
        title: &'static str,
        text: &'static str,
        contact: Option<&str>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let primary = |id, word: &'static str| {
            Button::new(id, word, Skin::PRIMARY)
                .min_h(px(38.))
                .px(px(15.))
                .mt(px(12.))
                .child(word)
        };
        let (button, go) = match self.shared.login.read(cx).is_logged_in() {
            true => {
                let home = primary("home", words::GO_HOME).icon(Icon::Left, icon::NORMAL);
                (home, Go::Home)
            }
            false => (primary("to-login", LOG_IN), Go::LogIn),
        };
        let contact = contact.map(registering::contact);
        let content = page_state::message("no-way", self.icon, title, window)
            .child(page_state::text("page-text", text, Role::Status))
            .children(contact.map(|line| page_state::text("contact", line, Role::Status)))
            .child(self.message.leads(button, go));
        // The button is the way back.
        self.render_message(div(), content, window, cx)
    }

    fn render_message(
        &self,
        bar: impl IntoElement,
        content: impl IntoElement,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        self.message
            .render(self.id, bar, content, window, cx)
            .track_focus(&self.message.focus)
            .into_any_element()
    }

    /// One step. `parts` are its form.
    pub fn render_step(
        &self,
        title: &'static str,
        text: &str,
        parts: impl IntoIterator<Item = AnyElement>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let login = self.shared.login.read(cx);
        let replaced = login.name().map(registering::logged_in);
        let text = SharedString::from(text.to_owned());
        let shown = div()
            .id("step-text")
            .role(Role::Label)
            .aria_label(text.clone())
            .test_support()
            .max_w_full()
            .child(sentences(&text));
        let about = lead(shown, replaced);
        let intro = intro(self.icon, "アカウント", title, Some(about), window);
        let content = landing(intro, self.around.form(window, parts), window);
        let bar = self.around.way_to_login(cx);
        self.around
            .render(self.id, bar, content, window, cx)
            .into_any_element()
    }

    /// For the last step. None if passwords are not typed into the app.
    pub fn password(
        &self,
        id: &'static str,
        label: &'static str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<PasswordField>> {
        let secrets = self.shared.outside.secrets;
        let card = theme::blend(theme::FORM, theme::BG, theme::FORM.a);
        PasswordField::new(id, label, secrets, card, window, cx)
    }
}

impl Code {
    /// For a proof that waits for the code from a mail.
    pub fn new<Screen: Steps>(
        proof: ProofToken,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Screen>,
    ) -> Self {
        let check: Check = {
            let (backend, proof) = (shared.backend.clone(), proof.clone());
            Rc::new(move |code| {
                let proving = backend.prove(proof.clone(), code);
                Box::pin(async move { proving.await.map(|()| None) })
            })
        };
        let waiting = proof.clone();
        let step = cx.new(|cx| {
            CodeStep::new(Wording::ON_PAGE, waiting, check, shared, window, cx).on_page()
        });
        let events = cx.subscribe_in(
            &step,
            window,
            move |screen, _, event, window, cx| match event {
                CodeEvent::Right(_) => screen.go_on(proof.clone(), window, cx),
                CodeEvent::TooLate => screen.go_back(Some(code::TOO_LATE), window, cx),
                CodeEvent::Back => screen.go_back(None, window, cx),
            },
        );
        Self {
            step,
            _events: events,
        }
    }
}

/// The button of the first and of the last step. The second word is for as long as the server has it.
pub fn submit(id: &'static str, words: [&'static str; 2], is_busy: bool) -> Button {
    let word = words[usize::from(is_busy)];
    Button::new(id, word, Skin::PRIMARY)
        .w_full()
        .h(px(46.))
        .busy(is_busy)
        .child(word)
        .when(!is_busy, |button| button.icon(Icon::Right, icon::SMALL))
}

/// Why the server has not taken a password, and whether another one helps.
pub fn password_refused(failure: &Failure, was_short: bool) -> (SharedString, bool) {
    match failure {
        Failure::Refused(ErrorCode::InvalidRequest) if was_short => (TOO_SHORT.into(), true),
        Failure::Refused(ErrorCode::WeakPassword) => (failure.to_string().into(), true),
        Failure::Refused(ErrorCode::TooManyAttempts) => (finish::BUSY.into(), false),
        failure => (failure.to_string().into(), false),
    }
}
