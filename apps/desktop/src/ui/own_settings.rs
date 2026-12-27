//! What somebody changes about their own account: the name, the password, and where they are logged in.

use std::collections::HashMap;

use clowdermeet_protocol::{Account, ErrorCode, LoginEntry, LoginId, LoginKind};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Role, SharedString,
    Subscription, Task, TestSupportExt as _, Window, div, px,
};
use objc2_foundation::NSString;

use super::account::parts::{
    BELOW, Send, TextField, card_heading, list_card, row, top, with_account,
};
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::choice::{helper, part};
use super::dates::date_and_time;
use super::dialog::{Opened, Question};
use super::icon::{self, Icon};
use super::page::{Page, column, hint, problem};
use super::parts::tag;
use super::secret::{PasswordEvent, PasswordField};
use super::shared::Shared;
use super::space::Space;
use super::theme::{self, Type, Typed as _};
use super::words::account::{EMAIL, NAME_IS_SEEN, SETTINGS, own as words};
use super::{Go, page_state};
use crate::api::Failure;

pub struct OwnSettings {
    shared: Shared,
    content: Content,
    asking: Task<()>,
    name: Entity<TextField>,
    renaming: bool,
    name_problem: Option<SharedString>,
    /// None if passwords are not typed into the app.
    password: Option<NewPassword>,
    password_problem: Option<SharedString>,
    logins_problem: Option<SharedString>,
    /// The buttons that end the login in their line. The keyboard goes on from a line that has gone.
    enders: HashMap<LoginId, FocusHandle>,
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
            password: NewPassword::new(&shared, window, cx),
            shared,
            content: Content::Loading,
            asking: Task::ready(()),
            name,
            renaming: false,
            name_problem: None,
            password_problem: None,
            logins_problem: None,
            enders: HashMap::new(),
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
        let answer = with_account(&**backend, backend.logins());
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
        answer: Result<(Account, Vec<LoginEntry>), Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok((account, logins)) => {
                if !matches!(self.content, Content::Here(_)) {
                    // Nobody has seen the field yet.
                    self.name.update(cx, |field, cx| {
                        field.set(&account.display_name, window, cx);
                    });
                }
                self.take_account(account, cx);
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

    fn show(&mut self, logins: Vec<LoginEntry>, window: &mut Window, cx: &mut Context<Self>) {
        let mut known = std::mem::take(&mut self.enders);
        let before = match &self.content {
            Content::Here(before) => before.as_slice(),
            _ => &[],
        };
        // The line in which somebody has just pressed the button.
        let place = before.iter().position(|login| {
            let ender = known.get(&login.id);
            ender.is_some_and(|ender| ender.is_focused(window))
        });
        let had_keyboard = place.map(|place| before[place].id.clone());
        for login in logins.iter().filter(|login| !login.current) {
            let ender = known.remove(&login.id);
            let ender = ender.unwrap_or_else(|| cx.focus_handle());
            self.enders.insert(login.id.clone(), ender);
        }
        let is_gone = had_keyboard.is_some_and(|id| !self.enders.contains_key(&id));
        if let (Some(place), true) = (place, is_gone) {
            // To the one that has come into its place, or else to the one before.
            let place = place.min(logins.len());
            let mut near = logins[place..].iter().chain(logins[..place].iter().rev());
            let next = near.find_map(|login| self.enders.get(&login.id));
            next.unwrap_or(&self.list).focus(window, cx);
        }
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
                        this.name_problem = Some(match failure {
                            Failure::Refused(ErrorCode::Conflict) => words::NAME_TAKEN.into(),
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

    fn change_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(password) = self.password.as_mut().filter(|one| !one.changing) else {
            return;
        };
        let fields = [&password.current, &password.new];
        if let Some(empty) = fields.into_iter().find(|field| field.read(cx).is_empty(cx)) {
            return empty.update(cx, |field, cx| field.refuse_empty(window, cx));
        }
        let [current, new] = fields.map(|field| field.read(cx).read(cx));
        let is_too_short = is_too_short(&new.0);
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

    /// The same page on the web, where passwords are typed if they are not typed here.
    fn show_on_the_web(&mut self, cx: &mut Context<Self>) {
        self.password_problem = None;
        let answer = self.shared.backend.web_address();
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(mut address) => {
                        address.set_path("settings");
                        (this.shared.outside.browse)("page", &address, cx);
                    }
                    Err(failure) => this.password_problem = Some(failure.to_string().into()),
                }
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
        let login = self.shared.login.read(cx);
        let email = login.account().map(|account| account.email.clone());
        let email = SharedString::from(email.unwrap_or_default());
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
        let email = part(EMAIL)
            .child(
                div()
                    .id("own-email")
                    .role(Role::Label)
                    .aria_label(email.clone())
                    .test_support()
                    .child(email),
            )
            .child(helper(words::CHANGING_EMAIL));
        [name.into_any_element(), email.into_any_element()]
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
            .on_click(cx.listener(|this, _, _, cx| this.show_on_the_web(cx)));
            let button = button.into_any_element();
            return failed.into_iter().chain([button]).collect();
        };
        let heading = card_heading("password-title", words::CHANGE_PASSWORD);
        let changed = password
            .changed
            .then(|| hint("password-changed", words::PASSWORD_CHANGED).into_any_element());
        let fields = [&password.current, &password.new];
        let button = fit("change-password", "パスワードを変更する", None)
            .busy(password.changing)
            .on_click(cx.listener(|this, _, window, cx| this.change_password(window, cx)));
        [heading.into_any_element()]
            .into_iter()
            .chain(changed)
            .chain(fields.map(|field| field.clone().into_any_element()))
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
            self.render_login(login, at == 0, space, cx)
                .into_any_element()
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
    ) -> impl IntoElement + use<> {
        let small = space.is_small();
        let icon = match login.kind {
            LoginKind::App => Icon::Stage,
            LoginKind::Browser => Icon::Grid,
        };
        let size = px(if small { 30. } else { 36. });
        let symbol = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(size)
            .rounded(px(10.))
            .bg(theme::SOFT)
            .child(icon.view(px(18.), theme::ACCENT));
        let label = SharedString::from(login.label.clone());
        let dates = words::login_dates(
            &date_and_time(login.last_used_at),
            &date_and_time(login.created_at),
        );
        let about = div()
            .flex_1()
            .min_w_0()
            .child(div().truncate().typed(theme::PART).child(label.clone()))
            .child(
                div()
                    .typed(BELOW)
                    .text_color(theme::QUIET)
                    .child(dates.clone()),
            );
        let line = row(format!("entry-{}", login.id).into(), is_first, space)
            .aria_label(format!("{label} {dates}"))
            .child(symbol)
            .child(about);
        let Some(ender) = self.enders.get(&login.id) else {
            return line.child(tag("この端末"));
        };
        let id = login.id.clone();
        let button = Button::new(
            SharedString::from(format!("end-{id}")),
            words::end_login(&label),
            Skin::NORMAL,
        )
        .track_focus(ender)
        .min_h(px(38.))
        .px(px(15.))
        .child(words::END)
        .on_click(cx.listener(move |this, _, window, cx| this.end(id.clone(), window, cx)));
        match small {
            // Below the words, and as far from the left as they are.
            true => line
                .flex_wrap()
                .child(div().flex().w_full().pl(size + px(6.)).child(button)),
            false => line.child(button),
        }
    }

    fn render_question(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let question = self.question.as_ref()?;
        let (confirming, closing) = (cx.entity(), cx.entity());
        let shown = Question {
            id: "end-others-question",
            title: words::END_OTHERS.into(),
            confirm: (words::END, "end-others-confirm"),
            cancel: "end-others-cancel",
            busy: question.busy,
            problem: question.problem.clone(),
            opened: &question.opened,
        };
        let shown = shown.render(
            words::END_OTHERS_TEXT,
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
        let current = field("current-password", "現在のパスワード")?;
        let new = field("new-password", "新しいパスワード")?;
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
                .child(self.render_logins(logins, space, window, cx))
                .into_any_element(),
        };
        let account = self.page.account(space, cx);
        self.page
            .render("settings-page", account, content, window, cx)
            .track_focus(&self.page.focus)
            .children(self.render_question(window, cx))
    }
}

/// The server counts what was typed, and also what is left when different spellings of a character are made one.
fn is_too_short(password: &str) -> bool {
    const SHORTEST: usize = 15;
    // In one step macOS leaves the marks of narrow kana beside their letters.
    let in_one_spelling = NSString::from_str(password)
        .decomposedStringWithCompatibilityMapping()
        .precomposedStringWithCanonicalMapping();
    let count = |text: &str| text.chars().count();
    count(password).min(count(&in_one_spelling.to_string())) < SHORTEST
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_as_long_as_its_shortest_spelling() {
        assert!(is_too_short("fourteen chars"));
        assert!(!is_too_short("fifteen letters"));
        // Letters of double width are one each, and so is a mark that belongs to the letter before it.
        assert!(!is_too_short(&"ａ".repeat(15)));
        assert!(is_too_short(&"ｶﾞ".repeat(14)));
        assert!(!is_too_short(&"ｶﾞ".repeat(15)));
        // This one is four letters afterwards, but what was typed counts too.
        assert!(is_too_short(&"㍿".repeat(14)) && !is_too_short(&"㍿".repeat(15)));
    }
}
