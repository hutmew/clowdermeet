//! What an administrator does about the accounts of all: who may register, the links for it, and the list of those who
//! have.

pub mod links;
pub mod registering;

use std::collections::HashMap;

use clowdermeet_protocol::{
    Account, AccountId, ErrorCode, ManagedAccount, RegisteringSettings, RegistrationLinkEntry,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, EventEmitter, FocusHandle, Role, SharedString,
    Subscription, Task, TestSupportExt as _, Window, div, px,
};

use super::account::parts::{BELOW, list_card, row, top, with_account};
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::choice::helper;
use super::dialog::{LEAVE, Opened, Question, asks, present_password};
use super::icon::{self, Icon};
use super::page::{Page, column};
use super::parts::{avatar, tag};
use super::popup::{Choice, menu};
use super::secret::{PasswordEvent, PasswordField, Secrets};
use super::shared::Shared;
use super::space::Space;
use super::theme::{self, Typed as _};
use super::words::account::own::{CHANGE_IT, WRONG_CURRENT};
use super::words::account::{ACCOUNTS, managed as words};
use super::words::registering::who;
use super::{Go, page_state};
use crate::api::Failure;
use crate::backend::AccountChange;
use links::Links;
use registering::Registering;

pub struct Accounts {
    shared: Shared,
    content: Content,
    /// For all that stands here. Whatever changes something of it drops the answer, which would be from before.
    asking: Task<()>,
    registering: Registering,
    links: Links,
    /// What was done in the list and did not work.
    problem: Option<SharedString>,
    /// The buttons that open the menus. They get the keyboard back.
    openers: HashMap<AccountId, FocusHandle>,
    list: FocusHandle,
    asked: Option<Asked>,
    page: Page,
    _login: Subscription,
}

enum Content {
    Loading,
    Failed(Failure),
    /// Not an administrator, or not any more.
    Forbidden,
    Here(Everything),
}

/// As the server had it last.
struct Everything {
    registering: RegisteringSettings,
    /// The newest first.
    links: Vec<RegistrationLinkEntry>,
    accounts: Vec<ManagedAccount>,
}

/// Asks before somebody loses something by it, or can do much.
struct Asked {
    about: About,
    /// Of whoever is asked. Only making somebody an administrator needs it.
    password: Option<Entity<PasswordField>>,
    busy: bool,
    problem: Option<SharedString>,
    opened: Opened,
    _password: Option<Subscription>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum About {
    Account(ManagedAccount, AccountChange),
    /// That everybody may register.
    Anybody,
}

/// Something to know about what stands beside it.
pub(super) fn note(id: impl Into<ElementId>, text: impl Into<SharedString>) -> AnyElement {
    let text = text.into();
    helper(text.clone())
        .id(id)
        .role(Role::Label)
        .aria_label(text)
        .test_support()
        .into_any_element()
}

impl EventEmitter<Go> for Accounts {}

impl Accounts {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = Page::new(Behind::Glow, &shared, cx);
        page.focus.focus(window, cx);
        let login = cx.observe(&shared.login, |_, _, cx| cx.notify());
        let mut accounts = Self {
            shared,
            content: Content::Loading,
            asking: Task::ready(()),
            registering: Registering::new(window, cx),
            links: Links::new(cx),
            problem: None,
            openers: HashMap::new(),
            list: cx.focus_handle(),
            asked: None,
            page,
            _login: login,
        };
        accounts.refresh(window, cx);
        accounts
    }

    /// What is there stays there until the answer comes, and also if none comes.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = &self.shared.backend;
        let (registering, links, accounts) = (
            backend.registering(),
            backend.registration_links(),
            backend.accounts(),
        );
        let everything = Box::pin(async move {
            Ok(Everything {
                registering: registering.await?,
                links: links.await?,
                accounts: accounts.await?,
            })
        });
        let answer = with_account(&**backend, everything);
        self.asking = cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok((account, everything)) => {
                        this.take_own(account, cx);
                        this.show(everything, window, cx);
                    }
                    Err(failure) => {
                        if this.may_go_on(&failure, window, cx) && this.everything().is_none() {
                            this.content = Content::Failed(failure);
                        }
                    }
                }
                cx.notify();
            });
        });
    }

    fn load_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.content = Content::Loading;
        self.page.focus.focus(window, cx);
        self.refresh(window, cx);
        cx.notify();
    }

    fn is_forbidden(&self, cx: &App) -> bool {
        let account = self.shared.login.read(cx).account();
        account.is_some_and(|account| !account.is_admin)
    }

    fn show(&mut self, everything: Everything, window: &mut Window, cx: &mut Context<Self>) {
        for account in &everything.accounts {
            let opener = self.openers.entry(account.id.clone());
            opener.or_insert_with(|| cx.focus_handle());
        }
        if self.everything().is_none() {
            self.registering.begin(&everything.registering, window, cx);
        }
        self.content = Content::Here(everything);
        self.show_links(window, cx);
    }

    fn show_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Content::Here(everything) = &self.content {
            self.links.show(&everything.links, window, cx);
        }
    }

    fn everything(&self) -> Option<&Everything> {
        match &self.content {
            Content::Here(everything) => Some(everything),
            _ => None,
        }
    }

    /// The server has said what has become of a part of it.
    fn change(&mut self, change: impl FnOnce(&mut Everything)) {
        if let Content::Here(everything) = &mut self.content {
            change(everything);
            self.asking = Task::ready(());
        }
    }

    fn take_own(&self, account: Account, cx: &mut Context<Self>) {
        self.shared
            .login
            .update(cx, |login, cx| login.changed(account, cx));
    }

    /// Whether the page still stands after this failure. Whoever is no administrator any more sees nothing of it.
    fn may_go_on(
        &mut self,
        failure: &Failure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_over = *failure == Failure::Refused(ErrorCode::Forbidden);
        self.shared.login.update(cx, |login, cx| {
            login.heard(failure, cx);
            if is_over {
                login.look_again(cx);
            }
        });
        if is_over {
            self.content = Content::Forbidden;
            self.asked = None;
            self.page.focus.focus(window, cx);
        }
        !is_over
    }

    fn ask_about(
        &mut self,
        account: ManagedAccount,
        change: AccountChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.problem = None;
        cx.notify();
        let password = match change {
            AccountChange::MakeAdministrator => {
                let password = present_password(self.shared.outside.secrets, window, cx);
                if password.is_none() {
                    return self.show_on_the_web(cx);
                }
                password
            }
            _ => None,
        };
        // The keyboard goes back to the button that has opened the menu of this account.
        let opener = self.openers.get(&account.id).unwrap_or(&self.list).clone();
        let about = About::Account(account, change);
        self.ask_first(about, password, Some(&opener), window, cx);
    }

    /// Without `back_to` the keyboard goes back to where it is now.
    fn ask_first(
        &mut self,
        about: About,
        password: Option<Entity<PasswordField>>,
        back_to: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = Opened::new(window, cx);
        let opened = match back_to {
            Some(back_to) => opened.back_to(back_to),
            None => opened,
        };
        let heard = password.as_ref().map(|password| {
            password.update(cx, |password, cx| password.focus(window, cx));
            cx.subscribe_in(password, window, |this, _, event, window, cx| match event {
                PasswordEvent::Send => this.confirm(window, cx),
                PasswordEvent::Leave => this.give_up(window, cx),
                PasswordEvent::Changed => {}
            })
        });
        self.asked = Some(Asked {
            about,
            password,
            busy: false,
            problem: None,
            opened,
            _password: heard,
        });
        cx.notify();
    }

    fn give_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Asked { about, opened, .. }) = self.asked.take() {
            opened.close(window, cx);
            if about == About::Anybody {
                self.show_what_counts(window, cx);
            }
            cx.notify();
        }
    }

    /// The same page on the web, where the password is typed if it is not typed here.
    fn show_on_the_web(&mut self, cx: &mut Context<Self>) {
        let opening = self.shared.open_on_the_web("accounts", cx);
        cx.spawn(async move |this, cx| {
            let Err(failure) = opening.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.problem = Some(failure.to_string().into());
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.asked.as_mut().filter(|one| !one.busy) else {
            return;
        };
        let by = match &asked.password {
            Some(password) if password.read(cx).is_empty(cx) => {
                return password.update(cx, |password, cx| password.refuse_empty(window, cx));
            }
            Some(password) => Some(password.read(cx).read(cx)),
            None => None,
        };
        asked.busy = true;
        asked.problem = None;
        cx.notify();
        let about = asked.about.clone();
        let About::Account(account, change) = &about else {
            return self.let_anybody(window, cx);
        };
        let was_administrator = account.is_admin;
        let backend = &self.shared.backend;
        let answer = backend.change_account(account.id.clone(), *change, by);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(changed) => {
                        this.close_question(&about, window, cx);
                        this.show_changed(changed, was_administrator, window, cx);
                    }
                    Err(failure) => {
                        if this.may_go_on(&failure, window, cx) {
                            this.fail_question(&about, &failure, window, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The question whose answer is on its way, if it is still this one.
    fn waiting(&mut self, about: &About) -> Option<&mut Asked> {
        let asked = self.asked.as_mut();
        asked.filter(|asked| asked.busy && asked.about == *about)
    }

    /// It is done. Another question that is there by now stays.
    fn close_question(&mut self, about: &About, window: &mut Window, cx: &mut Context<Self>) {
        if self.waiting(about).is_some() {
            self.give_up(window, cx);
        }
    }

    fn fail_question(
        &mut self,
        about: &About,
        failure: &Failure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(asked) = self.waiting(about) else {
            return;
        };
        asked.busy = false;
        asked.problem = Some(match failure {
            Failure::Refused(ErrorCode::LoginFailed) => WRONG_CURRENT.into(),
            failure => failure.to_string().into(),
        });
        if let Some(password) = asked.password.clone() {
            password.update(cx, |password, cx| password.focus(window, cx));
        }
        cx.notify();
    }

    fn show_changed(
        &mut self,
        changed: ManagedAccount,
        was_administrator: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_administrator = changed.is_admin && !changed.disabled;
        self.change(|all| {
            if let Some(account) = all.accounts.iter_mut().find(|one| one.id == changed.id) {
                *account = changed;
            }
        });
        if was_administrator && !is_administrator {
            // The links that they have made for others to register have ended too.
            self.refresh(window, cx);
        }
    }

    fn is_own(&self, id: &AccountId, cx: &App) -> bool {
        let own = self.shared.login.read(cx).account();
        own.is_some_and(|own| own.id == *id)
    }

    fn resume(&mut self, account: ManagedAccount, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let backend = &self.shared.backend;
        let answer = backend.change_account(account.id, AccountChange::Resume, None);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(changed) => {
                        let sends_mail = this.everything().is_some_and(|all| all.registering.mail);
                        // Their old password does not work any more, so this says how they get a new one.
                        let said = match sends_mail && changed.email_proven {
                            true => words::RESUMED,
                            false => words::RESUMED_WITHOUT_MAIL,
                        };
                        this.page.say(said, cx);
                        this.show_changed(changed, false, window, cx);
                    }
                    Err(failure) => {
                        if this.may_go_on(&failure, window, cx) {
                            this.problem = Some(failure.to_string().into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn render_account(
        &self,
        account: &ManagedAccount,
        is_first: bool,
        space: Space,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let small = space.is_small();
        let id = |part: &str| SharedString::from(format!("{part}-{}", account.id));
        let name = SharedString::from(account.display_name.clone());
        let email = SharedString::from(account.email.clone());
        let tags = [
            (account.is_admin, "管理者"),
            (!account.has_password, "パスワード未設定"),
            (!account.email_proven, words::UNPROVEN),
            (account.disabled, "停止中"),
        ];
        let tags: Vec<_> = tags
            .into_iter()
            .filter_map(|(is_so, word)| is_so.then_some(word))
            .collect();
        let whole_name = name.clone();
        let title = div()
            .id(id("name"))
            .min_w_0()
            .truncate()
            .typed(theme::PART)
            .tooltip(move |window, cx| Tooltip::new(whole_name.clone()).build(window, cx))
            .child(name.clone());
        let is_two_lines = small && !tags.is_empty();
        let said = [&[name.as_ref()], &*tags, &[email.as_ref()]]
            .concat()
            .join(" ");
        let first_line = div()
            .flex()
            .items_center()
            .map(|line| match is_two_lines {
                true => line
                    .flex_wrap()
                    .gap_x(px(6.))
                    .gap_y(px(4.))
                    .child(title.w_full()),
                false => line.gap(px(8.)).child(title),
            })
            .children(tags.into_iter().map(tag));
        let about = div()
            .flex_1()
            .min_w_0()
            .child(first_line)
            .child(div().typed(BELOW).text_color(theme::QUIET).child(email));
        let more = Button::new(
            id("more"),
            words::actions_for(&name, &account.email),
            Skin::BARE,
        )
        .tip()
        .size(px(if small { 38. } else { 31. }))
        .icon(Icon::More, icon::SMALL)
        .when_some(self.openers.get(&account.id), |button, opener| {
            button.track_focus(opener)
        });
        // Nobody stops themselves, or takes the role from themselves.
        let menu = (!self.is_own(&account.id, cx)).then(|| {
            let choices = self.choices(account, cx);
            menu(id("menu"), more, false, None, choices, space)
        });
        row(id("account"), is_first, space)
            .aria_label(said)
            .child(avatar(&name, px(32.)))
            .child(about)
            .children(menu)
    }

    /// What there is to do about an account.
    fn choices(&self, account: &ManagedAccount, cx: &mut Context<Self>) -> Vec<Choice> {
        let this = cx.entity();
        let act = |id: &'static str, icon, word: &'static str, change| {
            let (this, account) = (this.clone(), account.clone());
            Choice::new(id, icon, word, move |window, cx| {
                this.update(cx, |this, cx| match change {
                    AccountChange::Resume => this.resume(account.clone(), window, cx),
                    change => this.ask_about(account.clone(), change, window, cx),
                });
            })
        };
        let role = match account.is_admin {
            true => act(
                "take-role-away",
                Icon::People,
                words::TAKE_ROLE_AWAY,
                AccountChange::TakeRoleAway,
            ),
            false => {
                // The sign for what opens in the browser.
                let icon = match self.shared.outside.secrets {
                    Secrets::InTheBrowser => Icon::Link,
                    Secrets::System | Secrets::Drawn => Icon::People,
                };
                act(
                    "make-administrator",
                    icon,
                    words::MAKE_ADMINISTRATOR,
                    AccountChange::MakeAdministrator,
                )
            }
        };
        let login = match account.disabled {
            true => act("resume", Icon::Check, words::RESUME, AccountChange::Resume),
            false => act("stop", Icon::Close, words::STOP, AccountChange::Stop),
        };
        vec![role, login]
    }

    /// The list of all, and below it what there is to know about them.
    fn render_accounts(
        &self,
        everything: &Everything,
        space: Space,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let accounts = &everything.accounts;
        let rows = accounts.iter().enumerate().map(|(at, account)| {
            // The heading has a line below it, and what went wrong has none.
            self.render_account(account, at == 0 && self.problem.is_none(), space, cx)
                .into_any_element()
        });
        let rows: Vec<_> = rows.collect();
        let sends_mail = everything.registering.mail;
        let somebody_is_unproven = accounts.iter().any(|account| !account.email_proven);
        let about_passwords = match sends_mail {
            true => somebody_is_unproven.then_some(words::ABOUT_UNPROVEN),
            false => Some(words::ABOUT_NO_MAIL),
        };
        let about = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .mt(px(10.))
            .child(note("own-elsewhere", words::OWN_ELSEWHERE))
            .children(about_passwords.map(|text| note("about-passwords", text)));
        list_card(
            "account-list",
            words::LIST,
            &self.list,
            self.problem.clone(),
            rows,
            space,
            window,
        )
        .child(about)
    }

    fn render_question(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let asked = self.asked.as_ref()?;
        let (id, title, word, text) = match &asked.about {
            About::Anybody => (
                "anybody-question",
                who::TITLE,
                CHANGE_IT,
                who::ANYBODY_TEXT.to_owned(),
            ),
            About::Account(account, change) => {
                let (name, email) = (&account.display_name, &account.email);
                match change {
                    AccountChange::MakeAdministrator => (
                        "make-administrator-question",
                        words::MAKE_ADMINISTRATOR,
                        words::MAKE_ADMINISTRATOR,
                        words::make_administrator_text(name, email),
                    ),
                    AccountChange::TakeRoleAway => (
                        "take-role-away-question",
                        words::TAKE_ROLE_AWAY,
                        words::TAKE_AWAY,
                        words::take_role_away_text(name, email),
                    ),
                    AccountChange::Stop | AccountChange::Resume => (
                        "stop-question",
                        words::STOP_ACCOUNT,
                        words::STOP,
                        words::stop_text(name, email, account.is_admin),
                    ),
                }
            }
        };
        let question = Question {
            id,
            title: title.into(),
            confirm: (word, "account-confirm"),
            cancel: (LEAVE, "account-cancel"),
            busy: asked.busy,
            problem: asked.problem.clone(),
            password: asked.password.clone(),
            opened: &asked.opened,
        };
        let (confirming, closing) = (cx.entity(), cx.entity());
        let shown = question.render(
            asks(text),
            move |window, cx| confirming.update(cx, |this, cx| this.confirm(window, cx)),
            move |window, cx| closing.update(cx, |this, cx| this.give_up(window, cx)),
            window,
            cx,
        );
        Some(shown.into_any_element())
    }
}

impl Render for Accounts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let mut question = None;
        let content: AnyElement = match &self.content {
            _ if self.is_forbidden(cx) => {
                page_state::forbidden(&self.page, window).into_any_element()
            }
            Content::Forbidden => page_state::forbidden(&self.page, window).into_any_element(),
            Content::Loading => page_state::loading(window).into_any_element(),
            Content::Failed(failure) => {
                let this = cx.entity();
                let reload = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.load_again(window, cx));
                };
                page_state::failed(failure.to_string(), reload, window).into_any_element()
            }
            Content::Here(everything) => {
                question = self.render_question(window, cx);
                let registering = self.render_registering(&everything.registering, window, cx);
                let links = self.render_links(everything, space, window, cx);
                column(44., 620., window)
                    .gap(px(22.))
                    .child(top(ACCOUNTS, &self.page, space))
                    .child(registering)
                    .child(links)
                    .child(self.render_accounts(everything, space, window, cx))
                    .into_any_element()
            }
        };
        let account = self.page.account(space, cx);
        self.page
            .render("accounts-page", account, content, window, cx)
            .track_focus(&self.page.focus)
            .children(question)
    }
}
