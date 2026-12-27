//! Where an administrator makes accounts, and helps those who cannot get in.

use std::collections::HashMap;

use clowdermeet_protocol::{
    Account, AccountId, CreateAccountRequest, ErrorCode, ManagedAccount, PasswordLink,
    UpdateAccountRequest,
};
use gpui_kit::component::input::InputState;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, SharedString, Subscription,
    Task, Window, canvas, div, px,
};

use super::account::parts::{
    BELOW, Send, TextField, card_heading, list_card, row, top, with_account,
};
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::choice::helper;
use super::dialog::{Opened, Question, Sheet, problem_in, wide};
use super::field::link_field;
use super::icon::{self, Icon};
use super::page::{Page, column, problem};
use super::parts::{avatar, tag};
use super::popup::{Choice, menu};
use super::shared::Shared;
use super::space::Space;
use super::theme::{self, Typed as _};
use super::words::LINK_COPIED;
use super::words::account::{ACCOUNTS, NAME_IS_SEEN, managed as words};
use super::{Go, page_state};
use crate::api::Failure;
use crate::backend::Reply;

pub struct Accounts {
    shared: Shared,
    content: Content,
    asking: Task<()>,
    /// The account that somebody makes.
    created: Form,
    /// The password link that was just made. Nobody can ask for it again.
    link: Option<NewLink>,
    /// A link for somebody without a password, which needs no question.
    linking: Task<()>,
    /// What was done in the list and did not work.
    problem: Option<SharedString>,
    /// The buttons that open the menus. They get the keyboard back.
    openers: HashMap<AccountId, FocusHandle>,
    list: FocusHandle,
    over: Option<Over>,
    page: Page,
    _login: Subscription,
}

enum Content {
    Loading,
    Failed(Failure),
    /// Not an administrator, or not any more.
    Forbidden,
    Here(Vec<ManagedAccount>),
}

/// Address and name of an account that is made or changed.
struct Form {
    email: Entity<TextField>,
    name: Entity<TextField>,
    /// On its way.
    busy: bool,
    problem: Option<SharedString>,
    _sent: [Subscription; 2],
}

struct NewLink {
    /// Whose it is.
    name: String,
    url: String,
    input: Entity<InputState>,
    /// It has just come, and may be far from what is in sight.
    is_sought: bool,
}

/// What lies over the page.
enum Over {
    Edit {
        account: ManagedAccount,
        form: Form,
        opened: Opened,
    },
    Question {
        about: Loss,
        account: ManagedAccount,
        busy: bool,
        problem: Option<SharedString>,
        opened: Opened,
    },
}

/// What takes the login away from somebody, and is only done after a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loss {
    Stop,
    Link,
}

impl EventEmitter<Go> for Accounts {}

impl Form {
    /// `send` runs after Return.
    fn new(
        [email_id, name_id]: [&'static str; 2],
        [email, name]: [&str; 2],
        send: fn(&mut Accounts, &mut Window, &mut Context<Accounts>),
        window: &mut Window,
        cx: &mut Context<Accounts>,
    ) -> Self {
        let email = TextField::email(email_id, email, window, cx);
        let name = TextField::name(name_id, name, window, cx);
        let sent = [&email, &name].map(|field| {
            cx.subscribe_in(field, window, move |this, _, Send, window, cx| {
                send(this, window, cx);
            })
        });
        Self {
            email,
            name,
            busy: false,
            problem: None,
            _sent: sent,
        }
    }

    /// What was typed, once it is ready to be sent. From then on it is on its way.
    fn send(&mut self, window: &mut Window, cx: &mut App) -> Option<(String, String)> {
        if self.busy {
            return None;
        }
        let [email, name] = [&self.email, &self.name];
        let email = email.update(cx, |email, cx| email.filled_in(window, cx))?;
        let name = name.update(cx, |name, cx| name.filled_in(window, cx))?;
        self.busy = true;
        self.problem = None;
        Some((email, name))
    }

    fn failed(&mut self, failure: &Failure) {
        self.busy = false;
        self.problem = Some(match failure {
            // Two accounts cannot have the same address or name.
            Failure::Refused(ErrorCode::Conflict) => words::TAKEN.into(),
            failure => failure.to_string().into(),
        });
    }

    fn render_name(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(self.name.clone())
            .child(helper(NAME_IS_SEEN))
    }
}

impl Loss {
    fn id(self) -> &'static str {
        match self {
            Self::Stop => "stop-question",
            Self::Link => "link-question",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Stop => words::STOP_ACCOUNT,
            Self::Link => words::NEW_LINK,
        }
    }

    fn confirm(self) -> &'static str {
        match self {
            Self::Stop => words::STOP,
            Self::Link => "発行する",
        }
    }

    fn text(self, name: &str) -> String {
        match self {
            Self::Stop => words::stop_text(name),
            Self::Link => words::new_link_text(name),
        }
    }
}

impl Accounts {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = Page::new(Behind::Glow, &shared, cx);
        page.focus.focus(window, cx);
        let login = cx.observe(&shared.login, |_, _, cx| cx.notify());
        let ids = ["new-email", "new-name"];
        let mut accounts = Self {
            shared,
            content: Content::Loading,
            asking: Task::ready(()),
            created: Form::new(ids, ["", ""], Self::create, window, cx),
            link: None,
            linking: Task::ready(()),
            problem: None,
            openers: HashMap::new(),
            list: cx.focus_handle(),
            over: None,
            page,
            _login: login,
        };
        accounts.load(window, cx);
        accounts
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.content = Content::Loading;
        cx.notify();
        let backend = &self.shared.backend;
        let answer = with_account(&**backend, backend.accounts());
        self.asking = cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok((account, accounts)) => {
                        this.take_own(account, cx);
                        this.show(accounts, cx);
                    }
                    Err(failure) => {
                        if this.may_go_on(&failure, window, cx) {
                            this.content = Content::Failed(failure);
                        }
                    }
                }
                cx.notify();
            });
        });
    }

    fn is_forbidden(&self, cx: &App) -> bool {
        let account = self.shared.login.read(cx).account();
        account.is_some_and(|account| !account.is_admin)
    }

    fn show(&mut self, accounts: Vec<ManagedAccount>, cx: &mut Context<Self>) {
        for account in &accounts {
            let opener = self.openers.entry(account.id.clone());
            opener.or_insert_with(|| cx.focus_handle());
        }
        self.content = Content::Here(accounts);
    }

    fn take_own(&self, account: Account, cx: &mut Context<Self>) {
        self.shared
            .login
            .update(cx, |login, cx| login.changed(account, cx));
    }

    fn change_list(&mut self, change: impl FnOnce(&mut Vec<ManagedAccount>)) {
        if let Content::Here(accounts) = &mut self.content {
            change(accounts);
        }
    }

    fn show_changed(&mut self, changed: ManagedAccount) {
        self.change_list(|accounts| {
            if let Some(account) = accounts.iter_mut().find(|one| one.id == changed.id) {
                *account = changed;
            }
        });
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
            self.link = None;
            self.over = None;
            self.page.focus.focus(window, cx);
        }
        !is_over
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((email, display_name)) = self.created.send(window, cx) else {
            return cx.notify();
        };
        let request = CreateAccountRequest {
            email,
            display_name,
        };
        let answer = self.shared.backend.create_account(request);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(answer) => {
                        this.created.busy = false;
                        for field in [&this.created.email, &this.created.name] {
                            field.update(cx, |field, cx| field.set("", window, cx));
                        }
                        let account = answer.account;
                        this.show_link(&account.display_name, answer.password_link, window, cx);
                        let opener = this.openers.entry(account.id.clone());
                        opener.or_insert_with(|| cx.focus_handle());
                        this.change_list(|accounts| accounts.push(account));
                    }
                    Err(failure) => {
                        if this.may_go_on(&failure, window, cx) {
                            this.created.failed(&failure);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// It gets the keyboard and is selected.
    fn show_link(
        &mut self,
        name: &str,
        PasswordLink { url }: PasswordLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = url.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(shown));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.link = Some(NewLink {
            name: name.to_owned(),
            url,
            input,
            is_sought: true,
        });
    }

    fn copy_link(&self, cx: &mut Context<Self>) {
        if let Some(link) = &self.link {
            (self.shared.outside.copy)(link.url.clone(), cx);
            self.page.say(LINK_COPIED, cx);
        }
    }

    /// Asks first if there is a password to lose.
    fn ask_for_link(
        &mut self,
        account: ManagedAccount,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if account.has_password {
            return self.ask(Loss::Link, account, window, cx);
        }
        self.problem = None;
        // They may have used their first link since the list was loaded.
        let answer = self.shared.backend.accounts();
        self.linking = cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let making = this.update_in(cx, |this, window, cx| {
                let accounts = match answer {
                    Ok(accounts) => accounts,
                    Err(failure) => {
                        this.failed_in_list(&failure, window, cx);
                        return None;
                    }
                };
                let now = accounts.iter().find(|one| one.id == account.id);
                let now = now.cloned().unwrap_or(account);
                this.show(accounts, cx);
                cx.notify();
                if now.has_password {
                    this.ask(Loss::Link, now, window, cx);
                    return None;
                }
                let making = this.shared.backend.password_link(now.id.clone());
                Some((now, making))
            });
            let Ok(Some((account, making))) = making else {
                return;
            };
            let answer = making.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(link) => this.take_link(&account, link, window, cx),
                Err(failure) => this.failed_in_list(&failure, window, cx),
            });
        });
        cx.notify();
    }

    /// The password of the account and its logins have ended with it.
    fn take_link(
        &mut self,
        account: &ManagedAccount,
        link: PasswordLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_link(&account.display_name, link, window, cx);
        self.change_list(|accounts| {
            if let Some(one) = accounts.iter_mut().find(|one| one.id == account.id) {
                one.has_password = false;
            }
        });
        cx.notify();
    }

    fn failed_in_list(&mut self, failure: &Failure, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_go_on(failure, window, cx) {
            self.problem = Some(failure.to_string().into());
        }
        cx.notify();
    }

    /// The keyboard goes back to the button that has opened the menu of this account.
    fn open_over(&self, account: &AccountId, window: &mut Window, cx: &mut App) -> Opened {
        let opener = self.openers.get(account).unwrap_or(&self.list);
        Opened::new(window, cx).back_to(opener)
    }

    fn ask(
        &mut self,
        about: Loss,
        account: ManagedAccount,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.problem = None;
        self.over = Some(Over::Question {
            about,
            opened: self.open_over(&account.id, window, cx),
            account,
            busy: false,
            problem: None,
        });
        cx.notify();
    }

    fn edit(&mut self, account: ManagedAccount, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let ids = ["edit-email", "edit-name"];
        let now = [&*account.email, &*account.display_name];
        self.over = Some(Over::Edit {
            form: Form::new(ids, now, Self::change, window, cx),
            opened: self.open_over(&account.id, window, cx),
            account,
        });
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Over::Edit { opened, .. } | Over::Question { opened, .. }) = self.over.take() {
            opened.close(window, cx);
            cx.notify();
        }
    }

    /// Sends what was typed in `edit`.
    fn change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Over::Edit { account, form, .. }) = &mut self.over else {
            return;
        };
        let Some((email, display_name)) = form.send(window, cx) else {
            return cx.notify();
        };
        let id = account.id.clone();
        let request = UpdateAccountRequest {
            email,
            display_name,
            disabled: account.disabled,
        };
        let answer = self.shared.backend.change_account(id.clone(), request);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(changed) => {
                        this.take_changed(changed, cx);
                        if this.sent_form(&id).is_some() {
                            this.close(window, cx);
                        }
                    }
                    Err(failure) => {
                        if this.may_go_on(&failure, window, cx)
                            && let Some(form) = this.sent_form(&id)
                        {
                            form.failed(&failure);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The one in the dialog, if it still waits for the answer about this account.
    fn sent_form(&mut self, id: &AccountId) -> Option<&mut Form> {
        match &mut self.over {
            Some(Over::Edit { account, form, .. }) if account.id == *id && form.busy => Some(form),
            _ => None,
        }
    }

    /// The own one stands in the bar too.
    fn take_changed(&mut self, changed: ManagedAccount, cx: &mut Context<Self>) {
        if self.is_own(&changed.id, cx) {
            let own = Account {
                id: changed.id.clone(),
                email: changed.email.clone(),
                display_name: changed.display_name.clone(),
                is_admin: changed.is_admin,
            };
            self.take_own(own, cx);
        }
        self.show_changed(changed);
    }

    fn is_own(&self, id: &AccountId, cx: &App) -> bool {
        let own = self.shared.login.read(cx).account();
        own.is_some_and(|own| own.id == *id)
    }

    fn set_disabled(&self, account: &ManagedAccount, disabled: bool) -> Reply<ManagedAccount> {
        let request = UpdateAccountRequest {
            email: account.email.clone(),
            display_name: account.display_name.clone(),
            disabled,
        };
        self.shared
            .backend
            .change_account(account.id.clone(), request)
    }

    fn ask_to_stop(
        &mut self,
        account: ManagedAccount,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask(Loss::Stop, account, window, cx);
    }

    fn resume(&mut self, account: ManagedAccount, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let answer = self.set_disabled(&account, false);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(changed) => this.take_changed(changed, cx),
                    Err(failure) => this.failed_in_list(&failure, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Does what `ask` has asked about.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Over::Question {
            about,
            account,
            busy,
            problem,
            ..
        }) = &mut self.over
        else {
            return;
        };
        if std::mem::replace(busy, true) {
            return;
        }
        *problem = None;
        let (about, account) = (*about, account.clone());
        let answer: Reply<Lost> = match about {
            Loss::Stop => {
                let answer = self.set_disabled(&account, true);
                Box::pin(async move { Ok(Lost::Stopped(answer.await?)) })
            }
            Loss::Link => {
                let answer = self.shared.backend.password_link(account.id.clone());
                Box::pin(async move { Ok(Lost::Link(answer.await?)) })
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let still_waits = matches!(
                    &this.over,
                    Some(Over::Question { about: now, account: one, busy: true, .. })
                        if *now == about && one.id == account.id
                );
                match answer {
                    Ok(lost) => {
                        if still_waits {
                            this.close(window, cx);
                        }
                        match lost {
                            Lost::Stopped(changed) => this.take_changed(changed, cx),
                            Lost::Link(link) => this.take_link(&account, link, window, cx),
                        }
                    }
                    Err(failure) => {
                        if this.may_go_on(&failure, window, cx)
                            && still_waits
                            && let Some(Over::Question { busy, problem, .. }) = &mut this.over
                        {
                            *busy = false;
                            *problem = Some(failure.to_string().into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn render_create(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let form = &self.created;
        let word = match form.busy {
            true => "作成しています…",
            false => "作成してリンクを発行",
        };
        let button = Button::new("create-account", word, Skin::PRIMARY)
            .w_full()
            .h(px(46.))
            .busy(form.busy)
            .child(word)
            .when(!form.busy, |button| button.icon(Icon::Right, icon::SMALL))
            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx)));
        let failed = form.problem.clone();
        let failed = failed.map(|text| problem("create-problem", text).into_any_element());
        let fields = [
            card_heading("create-title", words::CREATE).into_any_element(),
            form.email.clone().into_any_element(),
            form.render_name().into_any_element(),
        ];
        let parts = fields.into_iter().chain(failed);
        parts.chain([button.into_any_element()]).collect()
    }

    fn render_link(&self, link: &NewLink, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let copying = cx.entity();
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(self.seek_link(cx))
            .child(link_field(
                "account-link",
                words::password_link_of(&link.name),
                &link.input,
                move |_, cx| copying.update(cx, |this, cx| this.copy_link(cx)),
                window,
                cx,
            ))
            .child(helper(words::PASSWORD_LINK_ONCE))
            .into_any_element()
    }

    /// Scrolls the page to a link that has just come. The button for it may be far below.
    fn seek_link(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let look = canvas(
            move |bounds, window, cx| {
                let is_sought = this.update(cx, |this, _| {
                    let link = this.link.as_mut();
                    let is_sought = link.is_some_and(|link| std::mem::take(&mut link.is_sought));
                    if is_sought {
                        this.page.bring_into_view(bounds);
                    }
                    is_sought
                });
                if is_sought {
                    // This picture is still the one before.
                    window.defer(cx, move |_, cx| this.update(cx, |_, cx| cx.notify()));
                }
            },
            |_, (), _, _| {},
        );
        look.absolute().size_full()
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
        let more = Button::new(id("more"), words::actions_for(&name), Skin::BARE)
            .tip()
            .size(px(if small { 38. } else { 31. }))
            .icon(Icon::More, icon::SMALL)
            .when_some(self.openers.get(&account.id), |button, opener| {
                button.track_focus(opener)
            });
        row(id("account"), is_first, space)
            .aria_label(said)
            .child(avatar(&name, px(32.)))
            .child(about)
            .child(menu(
                id("menu"),
                more,
                false,
                None,
                self.choices(account, cx),
                space,
            ))
    }

    /// What there is to do about an account.
    fn choices(&self, account: &ManagedAccount, cx: &mut Context<Self>) -> Vec<Choice> {
        type Act = fn(&mut Accounts, ManagedAccount, &mut Window, &mut Context<Accounts>);
        let this = cx.entity();
        let choice = |id: &'static str, icon, word: &'static str, act: Act| {
            let (this, account) = (this.clone(), account.clone());
            Choice::new(id, icon, word, move |window, cx| {
                this.update(cx, |this, cx| act(this, account.clone(), window, cx));
            })
        };
        let is_own = self.is_own(&account.id, cx);
        // Nobody could use a link to a stopped account, and one to the own account would end this login.
        let link = !account.disabled && !is_own;
        let link = link.then(|| {
            choice(
                "password-link",
                Icon::Link,
                words::NEW_LINK,
                Self::ask_for_link,
            )
        });
        let last = match account.disabled {
            true => Some(choice("resume", Icon::Check, words::RESUME, Self::resume)),
            false if is_own => None,
            false => Some(choice("stop", Icon::Close, words::STOP, Self::ask_to_stop)),
        };
        link.into_iter()
            .chain([choice("edit", Icon::Settings, words::CHANGE, Self::edit)])
            .chain(last)
            .collect()
    }

    fn render_over(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let closing = cx.entity();
        let close = move |window: &mut Window, cx: &mut App| {
            closing.update(cx, |this, cx| this.close(window, cx));
        };
        Some(match self.over.as_ref()? {
            Over::Edit { form, opened, .. } => {
                let content = div()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(form.email.clone())
                    .child(form.render_name())
                    .children(form.problem.clone().map(problem_in));
                let change = wide(Button::new("edit-save", words::CHANGE, Skin::PRIMARY))
                    .busy(form.busy)
                    .child(words::CHANGE)
                    .on_click(cx.listener(|this, _, window, cx| this.change(window, cx)));
                let cancel = close.clone();
                let cancel = wide(Button::new("edit-cancel", "やめる", Skin::NORMAL))
                    .child("やめる")
                    .on_click(move |_, window, cx| cancel(window, cx));
                let foot = div().flex().gap(px(10.)).child(change).child(cancel);
                let sheet = Sheet {
                    id: "edit-dialog",
                    title: words::CHANGE_ACCOUNT.into(),
                    content: content.into_any_element(),
                    foot: Some(foot.into_any_element()),
                };
                sheet.render(opened, close, window, cx).into_any_element()
            }
            Over::Question {
                about,
                account,
                busy,
                problem,
                opened,
            } => {
                let confirming = cx.entity();
                let question = Question {
                    id: about.id(),
                    title: about.title().into(),
                    confirm: (about.confirm(), "account-confirm"),
                    cancel: "account-cancel",
                    busy: *busy,
                    problem: problem.clone(),
                    opened,
                };
                let confirm = move |window: &mut Window, cx: &mut App| {
                    confirming.update(cx, |this, cx| this.confirm(window, cx));
                };
                let text = about.text(&account.display_name);
                question
                    .render(text, confirm, close, window, cx)
                    .into_any_element()
            }
        })
    }
}

/// What the server has answered to that.
enum Lost {
    Stopped(ManagedAccount),
    Link(PasswordLink),
}

impl Render for Accounts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let mut over = None;
        let content: AnyElement = match &self.content {
            _ if self.is_forbidden(cx) => {
                page_state::forbidden(&self.page, window).into_any_element()
            }
            Content::Forbidden => page_state::forbidden(&self.page, window).into_any_element(),
            Content::Loading => page_state::loading(window).into_any_element(),
            Content::Failed(failure) => {
                let this = cx.entity();
                let reload = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| {
                        this.page.focus.focus(window, cx);
                        this.load(window, cx);
                    });
                };
                page_state::failed(failure.to_string(), reload, window).into_any_element()
            }
            Content::Here(accounts) => {
                over = self.render_over(window, cx);
                let rows = accounts.iter().enumerate().map(|(at, account)| {
                    self.render_account(account, at == 0, space, cx)
                        .into_any_element()
                });
                let rows: Vec<_> = rows.collect();
                let list = list_card(
                    "account-list",
                    words::LIST,
                    &self.list,
                    self.problem.clone(),
                    rows,
                    space,
                    window,
                );
                let link = self.link.as_ref();
                let link = link.map(|link| {
                    let link = self.render_link(link, window, cx);
                    self.page.form(window, [link])
                });
                column(44., 620., window)
                    .gap(px(22.))
                    .child(top(ACCOUNTS, &self.page, space))
                    .child(self.page.form(window, self.render_create(cx)))
                    .children(link)
                    .child(list)
                    .into_any_element()
            }
        };
        let account = self.page.account(space, cx);
        self.page
            .render("accounts-page", account, content, window, cx)
            .track_focus(&self.page.focus)
            .children(over)
    }
}
