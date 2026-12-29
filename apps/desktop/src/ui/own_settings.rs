//! What somebody changes about their own account: the name, the address, the password, the services for the texts of their
//! meetings, and where they are logged in.

mod email;

use clowdermeet_protocol::{Account, ErrorCode, LoginEntry, LoginId, LoginKind, ServiceSettings};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, SharedString, Subscription,
    Task, Window, div, px,
};

use super::account::parts::{
    Enders, Send, TextField, card_heading, end_button, entry, list_card, top, with_account,
};
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::choice::helper;
use super::dates::date_and_time;
use super::dialog::{LEAVE, Opened, Question, asks};
use super::icon::{self, Icon};
use super::page::{Page, column, hint, problem};
use super::parts::tag;
use super::secret::{PasswordEvent, PasswordField, is_too_short};
use super::services::Services;
use super::shared::Shared;
use super::space::Space;
use super::theme::{self, Type};
use super::words::account::{NAME_IS_SEEN, SETTINGS, own as words};
use super::{Go, page_state};
use crate::api::Failure;
use crate::backend::ServicesOf;
use email::{OwnEmail, below, forgotten};

pub struct OwnSettings {
    shared: Shared,
    content: Content,
    asking: Task<()>,
    name: Entity<TextField>,
    renaming: bool,
    name_problem: Option<SharedString>,
    email: OwnEmail,
    /// None if passwords are not typed into the app.
    password: Option<NewPassword>,
    password_problem: Option<SharedString>,
    /// None until the page is here.
    services: Option<(Entity<Services>, Subscription)>,
    logins_problem: Option<SharedString>,
    /// The buttons that end the login in their line. The keyboard goes on from a line that has gone.
    enders: Enders<LoginId>,
    /// The one that ends all others.
    others: FocusHandle,
    /// The place for the keyboard when no such button is left.
    list: FocusHandle,
    question: Option<EndOthers>,
    page: Page,
    _subscriptions: [Subscription; 2],
}

enum Content {
    Loading,
    Failed(Failure),
    /// Where the account is logged in, here among them.
    Here(Vec<LoginEntry>),
}

struct NewPassword {
    current: Entity<PasswordField>,
    new: Entity<PasswordField>,
    changing: bool,
    /// It was changed on this page. That stays there, because it also says that the others are logged out.
    changed: bool,
    _subscriptions: [Subscription; 2],
}

/// Asks before all other logins end.
struct EndOthers {
    opened: Opened,
    busy: bool,
    problem: Option<SharedString>,
}

impl EventEmitter<Go> for OwnSettings {}

impl OwnSettings {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = Page::new(Behind::Glow, &shared, cx);
        page.focus.focus(window, cx);
        let name = TextField::name("own-name", "", window, cx);
        let subscriptions = [
            cx.subscribe_in(&name, window, |this, _, Send, window, cx| {
                this.rename(window, cx);
            }),
            cx.observe(&shared.login, |_, _, cx| cx.notify()),
        ];
        let mut settings = Self {
            email: OwnEmail::new(&shared, cx),
            password: NewPassword::new(&shared, window, cx),
            shared,
            content: Content::Loading,
            asking: Task::ready(()),
            name,
            renaming: false,
            name_problem: None,
            password_problem: None,
            services: None,
            logins_problem: None,
            enders: Enders::default(),
            others: cx.focus_handle(),
            list: cx.focus_handle(),
            question: None,
            page,
            _subscriptions: subscriptions,
        };
        settings.ask(window, cx);
        settings
    }

    /// What is there stays there until the answer comes, and also if none comes.
    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = &self.shared.backend;
        let (logins, services) = (backend.logins(), backend.services(ServicesOf::Own));
        let both = Box::pin(async move { Ok((logins.await?, services.await?)) });
        let answer = with_account(&**backend, both);
        self.asking = cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| this.answered(answer, window, cx));
        });
    }

    fn load_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.content = Content::Loading;
        self.page.focus.focus(window, cx);
        self.ask(window, cx);
        cx.notify();
    }

    fn answered(
        &mut self,
        answer: Result<(Account, (Vec<LoginEntry>, ServiceSettings)), Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok((account, (logins, services))) => {
                if !matches!(self.content, Content::Here(_)) {
                    // Nobody has seen the field yet.
                    self.name.update(cx, |field, cx| {
                        field.set(&account.display_name, window, cx);
                    });
                }
                self.take_account(account, cx);
                self.show_services(services, window, cx);
                self.show(logins, window, cx);
            }
            Err(failure) => {
                self.heard(&failure, cx);
                if !matches!(self.content, Content::Here(_)) {
                    self.content = Content::Failed(failure);
                }
            }
        }
        cx.notify();
    }

    fn show_services(
        &mut self,
        settings: ServiceSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((services, _)) = &self.services {
            return services.update(cx, |services, cx| services.show(settings, window, cx));
        }
        let shared = self.shared.clone();
        let services = cx.new(|cx| Services::new(ServicesOf::Own, settings, shared, cx));
        // Its dialog is drawn by the page.
        let changes = cx.observe(&services, |_, _, cx| cx.notify());
        self.services = Some((services, changes));
    }

    fn show(&mut self, logins: Vec<LoginEntry>, window: &mut Window, cx: &mut Context<Self>) {
        let lines = logins
            .iter()
            .map(|login| (login.id.clone(), !login.current));
        self.enders.show(lines, &self.list, window, cx);
        if self.enders.is_empty() && self.others.is_focused(window) {
            self.list.focus(window, cx);
        }
        self.content = Content::Here(logins);
    }

    fn take_account(&self, account: Account, cx: &mut Context<Self>) {
        self.shared
            .login
            .update(cx, |login, cx| login.changed(account, cx));
    }

    fn heard(&self, failure: &Failure, cx: &mut Context<Self>) {
        self.shared
            .login
            .update(cx, |login, cx| login.heard(failure, cx));
    }

    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming {
            return;
        }
        let name = self.name.update(cx, |name, cx| name.filled_in(window, cx));
        let Some(name) = name else {
            return;
        };
        let answer = self.shared.backend.rename(name);
        self.renaming = true;
        self.name_problem = None;
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.renaming = false;
                match answer {
                    Ok(account) => {
                        this.name.update(cx, |name, cx| {
                            name.set(&account.display_name, window, cx);
                        });
                        this.take_account(account, cx);
                        this.page.say(words::NAME_SAVED, cx);
                    }
                    Err(failure) => {
                        this.heard(&failure, cx);
                        this.name_problem = Some(failure.to_string().into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn change_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(password) = self.password.as_mut().filter(|one| !one.changing) else {
            return;
        };
        let fields = [&password.current, &password.new];
        if let Some(empty) = fields.into_iter().find(|field| field.read(cx).is_empty(cx)) {
            return empty.update(cx, |field, cx| field.refuse_empty(window, cx));
        }
        let [current, new] = fields.map(|field| field.read(cx).read(cx));
        let is_too_short = is_too_short(&new);
        let answer = self.shared.backend.change_password(current, new);
        password.changing = true;
        password.changed = false;
        self.password_problem = None;
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let done = answer.is_ok();
                if let Some(password) = &mut this.password {
                    password.changing = false;
                    password.changed = done;
                    if done {
                        for field in [&password.current, &password.new] {
                            field.update(cx, |field, cx| field.clear(window, cx));
                        }
                    }
                }
                match answer {
                    // The others have ended with it.
                    Ok(_) => this.ask(window, cx),
                    Err(failure) => {
                        this.heard(&failure, cx);
                        this.password_problem = Some(match failure {
                            Failure::Refused(ErrorCode::LoginFailed) => words::WRONG_CURRENT.into(),
                            Failure::Refused(ErrorCode::InvalidRequest) if is_too_short => {
                                words::TOO_SHORT.into()
                            }
                            failure => failure.to_string().into(),
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The same page on the web, where passwords are typed if they are not typed here. `problem` is the place that says
    /// why it did not open.
    fn show_on_the_web(
        &mut self,
        problem: fn(&mut Self) -> &mut Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        *problem(self) = None;
        let opening = self.shared.open_on_the_web("settings", cx);
        cx.spawn(async move |this, cx| {
            let Err(failure) = opening.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                *problem(this) = Some(failure.to_string().into());
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn end(&mut self, login: LoginId, window: &mut Window, cx: &mut Context<Self>) {
        self.logins_problem = None;
        let answer = self.shared.backend.end_login(login);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                // In the second case it has ended by itself meanwhile.
                Ok(()) | Err(Failure::Refused(ErrorCode::NotFound)) => this.ended(window, cx),
                Err(failure) => {
                    this.heard(&failure, cx);
                    this.logins_problem = Some(failure.to_string().into());
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page.say(words::LOGIN_ENDED, cx);
        self.ask(window, cx);
    }

    fn ask_about_others(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.question = Some(EndOthers {
            opened: Opened::new(window, cx).back_to(&self.others),
            busy: false,
            problem: None,
        });
        cx.notify();
    }

    fn end_others(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(question) = self.question.as_mut().filter(|question| !question.busy) else {
            return;
        };
        question.busy = true;
        question.problem = None;
        let answer = self.shared.backend.end_other_logins();
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(()) => {
                        this.close_question(window, cx);
                        this.ended(window, cx);
                    }
                    Err(failure) => {
                        this.heard(&failure, cx);
                        if let Some(question) = &mut this.question {
                            question.busy = false;
                            question.problem = Some(failure.to_string().into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(question) = self.question.take() {
            question.opened.close(window, cx);
            cx.notify();
        }
    }

    fn render_profile(&self, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let name = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(self.name.clone())
            .child(helper(NAME_IS_SEEN))
            .children(
                self.name_problem
                    .clone()
                    .map(|text| problem("name-problem", text)),
            )
            .child(
                fit("save-name", "保存する", None)
                    .busy(self.renaming)
                    .on_click(cx.listener(|this, _, window, cx| this.rename(window, cx))),
            );
        [
            name.into_any_element(),
            self.render_email(cx).into_any_element(),
        ]
    }

    fn render_password(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let failed = self.password_problem.clone();
        let failed = failed.map(|text| problem("password-problem", text).into_any_element());
        let Some(password) = &self.password else {
            let button = fit(
                "password-on-the-web",
                words::CHANGE_PASSWORD,
                Some(Icon::Link),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_on_the_web(|this| &mut this.password_problem, cx);
            }));
            let button = button.into_any_element();
            return failed.into_iter().chain([button]).collect();
        };
        let heading = card_heading("password-title", words::CHANGE_PASSWORD);
        let changed = password
            .changed
            .then(|| hint("password-changed", words::PASSWORD_CHANGED).into_any_element());
        let forgotten =
            forgotten("forgot").on_click(cx.listener(|this, _, _, cx| this.forget_password(cx)));
        let fields = [
            below(password.current.clone(), forgotten).into_any_element(),
            password.new.clone().into_any_element(),
        ];
        let button = fit("change-password", "パスワードを変更する", None)
            .busy(password.changing)
            .on_click(cx.listener(|this, _, window, cx| this.change_password(window, cx)));
        [heading.into_any_element()]
            .into_iter()
            .chain(changed)
            .chain(fields)
            .chain(failed)
            .chain([button.into_any_element()])
            .collect()
    }

    fn render_logins(
        &self,
        logins: &[LoginEntry],
        space: Space,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = logins.iter().enumerate().map(|(at, login)| {
            // The heading has a line below it, and what went wrong has none.
            let is_first = at == 0 && self.logins_problem.is_none();
            self.render_login(login, is_first, space, cx)
        });
        let rows: Vec<_> = rows.collect();
        let card = list_card(
            "login-list",
            words::LOGINS,
            &self.list,
            self.logins_problem.clone(),
            rows,
            space,
            window,
        );
        let others = (!self.enders.is_empty()).then(|| {
            Button::new("end-others", words::END_OTHERS, WIDE)
                .track_focus(&self.others)
                .w_full()
                .h(px(46.))
                .mt(px(14.))
                .child(words::END_OTHERS)
                .on_click(cx.listener(|this, _, window, cx| this.ask_about_others(window, cx)))
        });
        div().child(card.children(others))
    }

    fn render_login(
        &self,
        login: &LoginEntry,
        is_first: bool,
        space: Space,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon = match login.kind {
            LoginKind::App => Icon::Stage,
            LoginKind::Browser => Icon::Grid,
        };
        let dates = words::login_dates(
            &date_and_time(login.last_used_at),
            &date_and_time(login.created_at),
        );
        let id = SharedString::from(format!("entry-{}", login.id));
        let label = SharedString::from(login.label.clone());
        let line = entry(id, is_first, icon, label, vec![dates], space);
        let Some(ender) = self.enders.get(&login.id) else {
            return line.child(tag("この端末")).into_any_element();
        };
        let id = login.id.clone();
        let button = Button::new(
            SharedString::from(format!("end-{id}")),
            words::end_login(&login.label),
            Skin::NORMAL,
        )
        .track_focus(ender)
        .child(words::END)
        .on_click(cx.listener(move |this, _, window, cx| this.end(id.clone(), window, cx)));
        end_button(line, button, space)
    }

    fn render_question(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let question = self.question.as_ref()?;
        let (confirming, closing) = (cx.entity(), cx.entity());
        let shown = Question {
            id: "end-others-question",
            title: words::END_OTHERS.into(),
            confirm: (words::END, "end-others-confirm"),
            cancel: (LEAVE, "end-others-cancel"),
            busy: question.busy,
            problem: question.problem.clone(),
            password: None,
            opened: &question.opened,
        };
        let shown = shown.render(
            asks(words::END_OTHERS_TEXT),
            move |window, cx| confirming.update(cx, |this, cx| this.end_others(window, cx)),
            move |window, cx| closing.update(cx, |this, cx| this.close_question(window, cx)),
            window,
            cx,
        );
        Some(shown.into_any_element())
    }
}

impl NewPassword {
    fn new(shared: &Shared, window: &mut Window, cx: &mut Context<OwnSettings>) -> Option<Self> {
        let secrets = shared.outside.secrets;
        let card = theme::blend(theme::FORM, theme::BG, theme::FORM.a);
        let mut field = |id, label| PasswordField::new(id, label, secrets, card, window, cx);
        let current = field("current-password", words::CURRENT_PASSWORD)?;
        let new = field("new-password", words::NEW_PASSWORD)?;
        new.update(cx, |new, _| {
            new.hint(words::PASSWORD_HINT);
            new.hint(words::ENDS_OTHERS);
        });
        let subscriptions = [&current, &new].map(|field| {
            cx.subscribe_in(field, window, |this, _, event, window, cx| {
                if let PasswordEvent::Send = event {
                    this.change_password(window, cx);
                }
            })
        });
        Some(Self {
            current,
            new,
            changing: false,
            changed: false,
            _subscriptions: subscriptions,
        })
    }
}

impl Render for OwnSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let content: AnyElement = match &self.content {
            Content::Loading => page_state::loading(window).into_any_element(),
            Content::Failed(failure) => {
                let this = cx.entity();
                let reload = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.load_again(window, cx));
                };
                page_state::failed(failure.to_string(), reload, window).into_any_element()
            }
            Content::Here(logins) => column(44., 620., window)
                .gap(px(22.))
                .child(top(SETTINGS, &self.page, space))
                .child(self.page.form(window, self.render_profile(cx)))
                .child(self.page.form(window, self.render_password(cx)))
                .children(self.services.as_ref().map(|(services, _)| {
                    self.page
                        .form(window, [services.clone().into_any_element()])
                }))
                .child(self.render_logins(logins, space, window, cx))
                .into_any_element(),
        };
        let services = self.services.as_ref();
        let services_dialog = services.and_then(|(services, _)| services.read(cx).dialog());
        let account = self.page.account(space, cx);
        self.page
            .render("settings-page", account, content, window, cx)
            .track_focus(&self.page.focus)
            .children(self.render_question(window, cx))
            .children(self.email.dialog())
            .children(services_dialog)
    }
}

/// Only as wide as its words.
fn fit(id: &'static str, word: &'static str, icon: Option<Icon>) -> Button {
    Button::new(id, word, Skin::NORMAL)
        .when_some(icon, |button, icon| button.icon(icon, icon::SMALL))
        .self_start()
        .min_h(px(38.))
        .px(px(15.))
        .child(word)
}

/// As wide as the card, with larger words.
const WIDE: Skin = Skin {
    words: Type::new(14., 550., 1.4),
    ..Skin::NORMAL
};
