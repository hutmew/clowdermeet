//! Paste a link, see what it leads to, enter a name, join. Whoever needs a permission for that asks for it here and
//! waits.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{
    EntryAnswer, ErrorCode, GuestEntry, InviteInfo, InviteToken, RequestToken, Role,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Role as Aria, SharedString,
    Subscription, Task, TestSupportExt as _, Window, div, px,
};

use super::account::view::{Line, login_line, waiting};
use super::account::{Attempt, Login, LoginEvent, Who};
use super::assistant::{Assistant, joining_card};
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::field::{State, field, first_chars, keep_within};
use super::icon::{self, Icon};
use super::page::{Page, hint, home_button, intro, landing, problem, sentences};
use super::parts::{Tone, notice, tag};
use super::theme::{self, Type, Typed as _};
use super::words::{entry as words, login as login_words};
use super::{role_name, room};
use crate::api::Failure;
use crate::backend::{Backend, Joined, LostCall, NotJoined};
use crate::call::EndReason;

/// The server takes no longer name.
const LONGEST_NAME: usize = 64;
/// Waits until typing pauses before asking the server about a link.
const TYPING_PAUSE: Duration = Duration::from_millis(300);
/// A recording may start while somebody is still typing their name.
const ASK_AGAIN: Duration = Duration::from_secs(5);

const TITLE: &str = "ミーティングに参加";
const DESKTOP: &str = "デスクトップ版";

pub struct Lobby {
    backend: Rc<dyn Backend>,
    login: Entity<Login>,
    link: Entity<InputState>,
    name: Entity<InputState>,
    /// The name of an account, which was put there by itself.
    filled_in: Option<String>,
    invite: Invite,
    asking: Task<()>,
    /// The question waits until the login of the last time has been read, so that the answer is about its account.
    unasked: bool,
    request: Request,
    joining: Joining,
    join_when_ready: bool,
    /// Whoever wanted that does not press anything any more, also if there is a recording.
    joins_by_itself: bool,
    lost: Option<LostCall>,
    /// `lost` is a call that they were in. Otherwise the server has let them in and there was no call yet.
    was_inside: bool,
    ended: Option<EndReason>,
    /// Somebody wanted to join without having filled it in.
    missing: Option<Missing>,
    assistant: Option<Assistant>,
    pace: Pace,
    page: Page,
    /// Of the button that joins or asks. It changes what it is while the keyboard is on it.
    main: FocusHandle,
    _subscriptions: [Subscription; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Missing {
    Link,
    Name,
}

/// What the lobby starts with.
#[derive(Default)]
pub struct Prefill {
    pub link: Option<String>,
    pub name: Option<String>,
    pub join_when_ready: bool,
    /// Joining goes on with this call, unless the person changes the link or the name first.
    pub lost: Option<LostCall>,
    /// Why the last call ended.
    pub ended: Option<EndReason>,
    /// There is none in the product yet.
    pub assistant: Option<Assistant>,
    pub pace: Pace,
}

/// How long things take while somebody waits to be let in. Only pictures have other times than the default.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// Between two questions whether somebody has answered.
    pub check: Duration,
    /// After this the page says whom to contact.
    pub late: Duration,
    /// After being refused.
    pub ask_again: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            check: Duration::from_secs(3),
            late: Duration::from_secs(3 * 60),
            ask_again: Duration::from_secs(60),
        }
    }
}

enum Invite {
    Missing,
    Asking,
    Known {
        token: InviteToken,
        info: InviteInfo,
    },
    Unusable(Failure),
}

/// What has become of asking to come in.
enum Request {
    None,
    Sending(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    Waiting {
        token: RequestToken,
        late: bool,
        /// The server has not answered last time.
        offline: bool,
        _checking: Task<()>,
        _patience: Task<()>,
    },
    /// Not used yet, because of the recording or because the call could not be reached.
    LetIn {
        token: RequestToken,
        recording: bool,
    },
    Refused {
        may_ask_again: bool,
        _pause: Task<()>,
    },
    Ended,
    /// Too many others wait.
    Full,
}

enum Joining {
    No,
    Yes(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    Failed(Failure),
}

pub enum LobbyEvent {
    /// Whoever handles it takes the call out.
    Joined(Cell<Option<Joined>>),
    /// To the dashboard.
    Home,
}

impl EventEmitter<LobbyEvent> for Lobby {}

impl Lobby {
    pub fn new(
        backend: Rc<dyn Backend>,
        prefill: Prefill,
        login: Entity<Login>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let first_input_is_done = prefill.link.is_some();
        // Whoever comes back finds the name that they had.
        let own_name = login.read(cx).name().map(str::to_owned);
        let filled_in = own_name.filter(|_| prefill.name.is_none());
        let first_name = prefill.name.map(|name| first_chars(&name, LONGEST_NAME));
        let link = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://meet.example/join/…")
                .default_value(prefill.link.unwrap_or_default())
        });
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("表示名を入力")
                .default_value(first_name.or(filled_in.clone()).unwrap_or_default())
        });
        let focused = if first_input_is_done { &name } else { &link };
        focused.update(cx, |input, cx| input.focus(window, cx));
        let subscriptions = [
            cx.subscribe_in(&link, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.lost = None;
                    this.missing = None;
                    this.request = Request::None;
                    this.ask_about_link(TYPING_PAUSE, cx);
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&name, window, |this, name, event, window, cx| match event {
                InputEvent::Change => {
                    name.update(cx, |name, cx| keep_within(name, LONGEST_NAME, window, cx));
                    this.lost = None;
                    this.missing = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
            cx.observe_in(&login, window, |this, _, window, cx| {
                this.fill_in_name(window, cx);
                if std::mem::take(&mut this.unasked) {
                    this.ask_about_link(Duration::ZERO, cx);
                }
                cx.notify();
            }),
            cx.subscribe(&login, |this, _, event, cx| match event {
                LoginEvent::LoggedIn if this.link.read(cx).value().trim().is_empty() => {
                    cx.emit(LobbyEvent::Home);
                }
                // Another role, and perhaps another way in.
                LoginEvent::LoggedIn | LoginEvent::LoggedOut { .. } => {
                    this.ask_about_link(Duration::ZERO, cx);
                }
            }),
        ];
        let mut lobby = Self {
            backend,
            login,
            link,
            name,
            filled_in,
            invite: Invite::Missing,
            asking: Task::ready(()),
            unasked: false,
            request: Request::None,
            joining: Joining::No,
            join_when_ready: prefill.join_when_ready,
            joins_by_itself: prefill.join_when_ready,
            was_inside: prefill.lost.is_some(),
            lost: prefill.lost,
            ended: prefill.ended,
            missing: None,
            assistant: prefill.assistant,
            pace: prefill.pace,
            page: Page::new(Behind::Lines, cx),
            main: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        lobby.ask_about_link(TYPING_PAUSE, cx);
        lobby
    }

    pub fn link_input(&self) -> &Entity<InputState> {
        &self.link
    }

    pub fn name_input(&self) -> &Entity<InputState> {
        &self.name
    }

    pub fn assistant(&self) -> Option<&Assistant> {
        self.assistant.as_ref()
    }

    /// For what happened before somebody came here.
    pub fn say(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.page.say(text, cx);
    }

    /// With the name of the account, once for each account, unless somebody has typed another one.
    fn fill_in_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(own) = self.login.read(cx).name().map(str::to_owned) else {
            return;
        };
        let name = self.name.read(cx);
        let is_free =
            name.value().is_empty() || self.filled_in.as_deref() == Some(name.value().as_ref());
        let is_new = self.filled_in.as_ref() != Some(&own);
        if is_new && is_free && !name.is_composing() && !self.is_waiting() {
            self.filled_in = Some(own.clone());
            self.name
                .update(cx, |name, cx| name.set_value(own, window, cx));
        }
    }

    /// Asks after the pause, and from then on again and again. Whoever waits to be let in has other questions.
    fn ask_about_link(&mut self, pause: Duration, cx: &mut Context<Self>) {
        cx.notify();
        if self.is_waiting() {
            return;
        }
        self.asking = Task::ready(());
        let link = self.link.read(cx).value();
        let Some(token) = InviteToken::from_link(&link) else {
            self.invite = if link.trim().is_empty() {
                Invite::Missing
            } else {
                // What the server would say.
                self.join_when_ready = false;
                Invite::Unusable(Failure::Refused(ErrorCode::NotFound))
            };
            return;
        };
        let is_known =
            matches!(&self.invite, Invite::Known { token: known, .. } if *known == token);
        if !is_known {
            self.invite = Invite::Asking;
        }
        self.unasked = *self.login.read(cx).who() == Who::Unread;
        if self.unasked {
            return;
        }
        let backend = self.backend.clone();
        // Replacing the task drops the question about the previous text.
        self.asking = cx.spawn(async move |this, cx| {
            let mut pause = pause;
            loop {
                cx.background_executor().timer(pause).await;
                pause = ASK_AGAIN;
                let answer = backend.invite(token.clone()).await;
                let token = token.clone();
                let Ok(()) = this.update(cx, |this, cx| {
                    // Somebody has pressed the button while the answer was on its way.
                    if this.is_waiting() {
                        return;
                    }
                    this.invite = match answer {
                        Ok(mut info) => {
                            this.check_login(&info, cx);
                            if info.entry != GuestEntry::Ask {
                                this.request = Request::None;
                            }
                            // The server does not say it to somebody who would have to ask. Whoever was let in has
                            // heard it at that moment.
                            if this.lost.is_some() && info.recording_active.is_none() {
                                let told = this.info().and_then(|info| info.recording_active);
                                info.recording_active = told;
                            }
                            Invite::Known { token, info }
                        }
                        Err(failure) => Invite::Unusable(failure),
                    };
                    if std::mem::take(&mut this.join_when_ready) {
                        this.go_on(cx);
                    }
                    cx.notify();
                }) else {
                    return;
                };
            }
        });
    }

    /// The login goes along with the question. If the server does not know it, it has ended somewhere else.
    fn check_login(&self, info: &InviteInfo, cx: &mut Context<Self>) {
        if info.logged_in_as.is_none() && self.login.read(cx).is_logged_in() {
            self.login.update(cx, |login, cx| login.look_again(cx));
        }
    }

    /// Enter was pressed in one of the inputs, or the button.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // gpui offers Enter to the input method first, which normally keeps it. Some hand it back
        // with the text still unfinished, and that Enter must not send half a name.
        if self.link.read(cx).is_composing() || self.name.read(cx).is_composing() {
            return;
        }
        if self.is_closed() {
            return;
        }
        let empty = |input: &Entity<InputState>, cx: &App| input.read(cx).value().trim().is_empty();
        let missing = if empty(&self.link, cx) {
            Some((Missing::Link, &self.link))
        } else if empty(&self.name, cx) {
            Some((Missing::Name, &self.name))
        } else {
            None
        };
        if let Some((missing, input)) = missing {
            self.missing = Some(missing);
            input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return;
        }
        if let Invite::Missing | Invite::Unusable(_) = self.invite {
            self.page.say("招待リンクを確認してください", cx);
            return;
        }
        self.go_on(cx);
    }

    /// Joins, or asks whether that is allowed.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        let Invite::Known { info, .. } = &self.invite else {
            return;
        };
        let was_let_in = self.lost.is_some() || matches!(self.request, Request::LetIn { .. });
        match (info.entry, &self.request) {
            _ if was_let_in => self.join(cx),
            (GuestEntry::Open, _) => self.join(cx),
            (
                GuestEntry::Ask,
                Request::Sending(_)
                | Request::Waiting { .. }
                | Request::Refused {
                    may_ask_again: false,
                    ..
                },
            ) => {}
            (GuestEntry::Ask, _) => self.ask(cx),
            (GuestEntry::Closed, _) => {}
        }
    }

    fn join(&mut self, cx: &mut Context<Self>) {
        let (Invite::Known { token, .. }, false) = (&self.invite, self.is_joining()) else {
            return;
        };
        let request = match &self.request {
            Request::LetIn { token, .. } => Some(token.clone()),
            _ => None,
        };
        // Whoever comes back to a call finds in it whether it is recorded, as before.
        let comes_back = self.lost.is_some() && self.was_inside;
        let knows_of_recording = self.is_recorded() || self.joins_by_itself || comes_back;
        let answer = match self.lost.clone() {
            Some(lost) => self.backend.rejoin(lost, knows_of_recording),
            None => self.backend.join(
                token.clone(),
                self.display_name(cx),
                request,
                knows_of_recording,
            ),
        };
        self.joining = Joining::Yes(cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(joined) => cx.emit(LobbyEvent::Joined(Cell::new(Some(joined)))),
                    Err(NotJoined { failure, lost }) => this.not_joined(failure, lost, cx),
                }
                cx.notify();
            });
        }));
        self.ended = None;
        cx.notify();
    }

    fn not_joined(&mut self, failure: Failure, lost: Option<LostCall>, cx: &mut Context<Self>) {
        let entry_has_changed = matches!(
            failure,
            Failure::Refused(ErrorCode::MustAsk | ErrorCode::EntryClosed | ErrorCode::NotFound)
        );
        // With a session to come back to, the request has been used. Without one it is still good.
        if lost.is_some() || entry_has_changed {
            self.request = Request::None;
        }
        // With another name they have joined as somebody new.
        self.was_inside &= self.lost.is_some();
        self.lost = lost;
        if entry_has_changed {
            // The page for it says more than the failure does.
            self.joining = Joining::No;
            self.ask_about_link(Duration::ZERO, cx);
        } else if failure == Failure::Recorded {
            // It has begun since the page was told last. Now the page says it, and the next press knows of it.
            if let Invite::Known { info, .. } = &mut self.invite {
                info.recording_active = Some(true);
            }
            self.joining = Joining::No;
            // An answer that is on its way is older.
            self.ask_about_link(ASK_AGAIN, cx);
        } else {
            self.joining = Joining::Failed(failure);
        }
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let Invite::Known { token, .. } = &self.invite else {
            return;
        };
        let invite = token.clone();
        let answer = self.backend.ask(invite.clone(), self.display_name(cx));
        self.request = Request::Sending(cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(request) => this.wait(invite, request, cx),
                    Err(Failure::Refused(ErrorCode::WaitingFull)) => {
                        this.request = Request::Full;
                    }
                    Err(failure) => {
                        this.request = Request::None;
                        match failure {
                            // Nobody has to ask any more, or nobody can, or the link is another one.
                            Failure::Refused(
                                ErrorCode::Conflict | ErrorCode::EntryClosed | ErrorCode::NotFound,
                            ) => this.ask_about_link(Duration::ZERO, cx),
                            failure => this.joining = Joining::Failed(failure),
                        }
                    }
                }
                cx.notify();
            });
        }));
        self.joining = Joining::No;
        self.ended = None;
        cx.notify();
    }

    fn wait(&mut self, invite: InviteToken, token: RequestToken, cx: &mut Context<Self>) {
        let Pace { check, late, .. } = self.pace;
        let (backend, request) = (self.backend.clone(), token.clone());
        let checking = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(check).await;
                let answer = backend.check(invite.clone(), request.clone()).await;
                let is_over = this.update(cx, |this, cx| {
                    cx.notify();
                    this.is_over(answer, cx)
                });
                if !matches!(is_over, Ok(false)) {
                    return;
                }
            }
        });
        let patience = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(late).await;
            let _ = this.update(cx, |this, cx| {
                if let Request::Waiting { late, .. } = &mut this.request {
                    *late = true;
                    cx.notify();
                }
            });
        });
        self.request = Request::Waiting {
            token,
            late: false,
            offline: false,
            _checking: checking,
            _patience: patience,
        };
    }

    /// Goes on with the answer. False if there is none yet.
    fn is_over(&mut self, answer: Result<EntryAnswer, Failure>, cx: &mut Context<Self>) -> bool {
        let Request::Waiting { token, offline, .. } = &mut self.request else {
            return true;
        };
        match answer {
            Ok(EntryAnswer::Waiting) => {
                *offline = false;
                return false;
            }
            // Nobody knows whether the request is still there, so it goes on as if it were.
            Err(failure) if failure != Failure::Refused(ErrorCode::NotFound) => {
                *offline = true;
                return false;
            }
            Ok(EntryAnswer::LetIn { recording_active }) => {
                self.request = Request::LetIn {
                    token: token.clone(),
                    recording: recording_active,
                };
                if !recording_active || self.joins_by_itself {
                    self.join(cx);
                }
                return true;
            }
            Ok(EntryAnswer::Refused) => {
                let pause = self.pace.ask_again;
                let pause = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(pause).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Request::Refused { may_ask_again, .. } = &mut this.request {
                            *may_ask_again = true;
                            cx.notify();
                        }
                    });
                });
                self.request = Request::Refused {
                    may_ask_again: false,
                    _pause: pause,
                };
            }
            Ok(EntryAnswer::Ended) => self.request = Request::Ended,
            // The question about the link has the rest.
            Ok(EntryAnswer::Closed) | Err(_) => self.request = Request::None,
        }
        self.ask_about_link(Duration::ZERO, cx);
        true
    }

    /// Takes the request back, or does not come in after all.
    fn give_up(&mut self, cx: &mut Context<Self>) {
        if let Request::Waiting { token, .. } | Request::LetIn { token, .. } = &self.request
            && let Invite::Known { token: invite, .. } = &self.invite
        {
            // It goes on without anybody waiting for it.
            drop(self.backend.withdraw(invite.clone(), token.clone()));
        }
        self.request = Request::None;
        self.lost = None;
        self.joining = Joining::No;
        self.ask_about_link(Duration::ZERO, cx);
    }

    fn is_joining(&self) -> bool {
        matches!(self.joining, Joining::Yes(_))
    }

    /// The host has said yes, and they are not in the call yet. That lasts for as long as they read about the
    /// recording, and if the call could not be reached.
    fn is_let_in(&self) -> bool {
        let has_session = self.lost.is_some() && !self.was_inside;
        let had_to_ask = self
            .info()
            .is_some_and(|info| info.entry == GuestEntry::Ask);
        matches!(self.request, Request::LetIn { .. }) || (has_session && had_to_ask)
    }

    /// Whether the page says that there is a recording.
    fn is_recorded(&self) -> bool {
        match self.request {
            Request::LetIn { recording, .. } => recording,
            _ => self
                .info()
                .is_some_and(|info| info.recording_active == Some(true)),
        }
    }

    /// From asking until coming in. The host decides by the name, and the link is the one of the request.
    fn is_waiting(&self) -> bool {
        matches!(
            self.request,
            Request::Sending(_) | Request::Waiting { .. } | Request::LetIn { .. }
        )
    }

    /// Guests cannot come in, and we are one.
    fn is_closed(&self) -> bool {
        let is_closed = matches!(
            &self.invite,
            Invite::Known { info, .. } if info.entry == GuestEntry::Closed
        );
        is_closed && self.lost.is_none() && !self.is_waiting()
    }

    fn display_name(&self, cx: &Context<Self>) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn info(&self) -> Option<&InviteInfo> {
        match &self.invite {
            Invite::Known { info, .. } => Some(info),
            _ => None,
        }
    }

    fn render_login(&self, cx: &App) -> Option<Div> {
        let name = |name: &str| SharedString::from(name.to_owned());
        let line = match self.info() {
            Some(InviteInfo {
                role,
                logged_in_as: Some(own),
                ..
            }) => match role {
                Role::Guest => Line::Stranger(name(own)),
                _ => Line::LoggedIn(name(own)),
            },
            Some(_) => Line::LoggedOut(words::LOG_IN),
            None => {
                let login = self.login.read(cx);
                match login.name() {
                    Some(own) => Line::LoggedIn(name(own)),
                    None if *login.who() == Who::Unread => return None,
                    None if matches!(self.invite, Invite::Missing) => {
                        Line::LoggedOut(login_words::WHAT_FOR)
                    }
                    None => Line::LoggedOut(words::LOG_IN),
                }
            }
        };
        Some(login_line(&self.login, line, cx))
    }

    fn render_invite(&self) -> Div {
        // One line of the page, though the words in it are smaller.
        let quiet = |text: &'static str| {
            div()
                .typed(Type {
                    line: 14. * 1.6 / 12.,
                    ..theme::SMALL
                })
                .text_color(theme::QUIET)
                .child(text)
        };
        match &self.invite {
            Invite::Missing => quiet("招待リンクを貼り付けてください。"),
            Invite::Asking => quiet("招待を確認しています…"),
            Invite::Unusable(failure) => div().child(problem(
                "invite-problem",
                match failure {
                    Failure::Refused(ErrorCode::NotFound) => {
                        format!("この招待リンクは使えません。{}", words::LINK_UNUSABLE)
                    }
                    failure => failure.to_string(),
                },
            )),
            Invite::Known { info, .. } => div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(Icon::Done.view(icon::NORMAL, theme::GOOD))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .typed(theme::BODY_STRONG)
                                .child(info.room_title.clone()),
                        )
                        .child(tag(role_name(info.role))),
                )
                .children(self.assistant.as_ref().map(joining_card))
                .when(self.must_ask(), |this| {
                    this.child(quiet(words::MUST_ASK).map(|text| state(text, words::MUST_ASK)))
                })
                .when(self.is_recorded() && !self.is_let_in(), |this| {
                    this.child(problem("recording-warning", Failure::Recorded.to_string()))
                }),
        }
    }

    /// They have not asked yet, and joining would not work without it.
    fn must_ask(&self) -> bool {
        self.info()
            .is_some_and(|info| info.entry == GuestEntry::Ask)
            && self.lost.is_none()
            && matches!(self.request, Request::None | Request::Sending(_))
    }

    /// What has become of asking.
    fn render_request(&self) -> Vec<AnyElement> {
        let (text, tone) = match self.request {
            _ if self.is_let_in() => (words::LET_IN, Tone::Calm),
            _ if self.lost.is_some() => return Vec::new(),
            Request::None | Request::Sending(_) | Request::LetIn { .. } => return Vec::new(),
            Request::Waiting { .. } => (words::WAITING, Tone::Calm),
            Request::Refused { .. } => (words::REFUSED, Tone::Problem),
            Request::Ended => (words::ENDED, Tone::Calm),
            Request::Full => (words::FULL, Tone::Problem),
        };
        let mut notices = vec![state(notice(text, tone), text).into_any_element()];
        if let Request::Waiting { late, offline, .. } = self.request {
            notices.extend(late.then(|| hint("entry-late", words::LATE).into_any_element()));
            notices.extend(
                offline.then(|| problem("entry-offline", words::OFFLINE).into_any_element()),
            );
        }
        if self.is_let_in() && self.is_recorded() {
            let text = Failure::Recorded.to_string();
            notices.push(problem("recording-warning", text).into_any_element());
        }
        notices
    }

    fn render_main_button(&self, cx: &mut Context<Self>) -> Button {
        let joining = self.is_joining();
        let asks = self
            .info()
            .is_some_and(|info| info.entry == GuestEntry::Ask)
            && self.lost.is_none();
        let join = match self.is_recorded() {
            _ if joining => "接続しています…",
            true => "録画中の会議に参加",
            false => "参加する",
        };
        let (id, word, busy) = match &self.request {
            Request::LetIn { .. } => ("join", join, joining),
            _ if !asks || joining => ("join", join, joining),
            Request::Sending(_) | Request::Waiting { .. } => ("ask", "許可を待っています…", true),
            Request::Refused { may_ask_again, .. } => match may_ask_again {
                true => ("ask", "もう一度リクエスト", false),
                false => ("ask", "1分後にもう一度リクエストできます", true),
            },
            Request::None | Request::Ended | Request::Full => ("ask", "参加をリクエスト", false),
        };
        Button::new(id, word, Skin::PRIMARY)
            .track_focus(&self.main)
            .w_full()
            .h(px(46.))
            .enabled(matches!(self.invite, Invite::Known { .. }))
            .busy(busy)
            .child(word)
            .when(!busy, |button| button.icon(Icon::Right, icon::SMALL))
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
    }

    fn render_form(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let state_of = |input| match self.is_waiting() {
            true => State::Locked,
            false => State::missing(self.missing == Some(input)),
        };
        let problem_with_joining = match &self.joining {
            Joining::Failed(failure) => Some(problem("join-problem", failure.to_string())),
            _ => None,
        };
        let is_waiting = matches!(self.request, Request::Waiting { .. });
        let gives_up = !self.is_joining() && (is_waiting || self.is_let_in());
        let give_up = gives_up.then(|| {
            Button::new("ask-cancel", "やめる", Skin::NORMAL)
                .w_full()
                .h(px(46.))
                .child("やめる")
                .on_click(cx.listener(|this, _, _, cx| this.give_up(cx)))
        });
        let mut parts: Vec<AnyElement> = Vec::new();
        parts.extend(self.ended.map(|reason| ending(reason).into_any_element()));
        parts.extend(self.render_login(cx).map(IntoElement::into_any_element));
        parts.push(
            field(
                "link",
                "招待リンク",
                &self.link,
                state_of(Missing::Link),
                window,
                cx,
            )
            .into_any_element(),
        );
        parts.push(self.render_invite().into_any_element());
        parts.push(
            field(
                "name",
                "表示名",
                &self.name,
                state_of(Missing::Name),
                window,
                cx,
            )
            .into_any_element(),
        );
        parts.extend(problem_with_joining.map(IntoElement::into_any_element));
        parts.extend(self.render_request());
        parts.push(self.render_main_button(cx).into_any_element());
        parts.extend(give_up.map(IntoElement::into_any_element));
        self.page.form(window, parts)
    }

    /// In place of the form while guests cannot come in: another link, or another account.
    fn render_closed(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let stranger = self.info().and_then(|info| info.logged_in_as.as_ref());
        let login = self.login.read(cx);
        let is_offered = login.is_offered();
        let way_in: AnyElement = match login.attempt() {
            Attempt::Opening | Attempt::Waiting(_) => waiting(&self.login, cx).into_any_element(),
            _ if !is_offered => {
                login_line(&self.login, Line::LoggedOut(words::LOG_IN), cx).into_any_element()
            }
            attempt => {
                let failure = match attempt {
                    Attempt::Failed(failure) => Some(problem("login-problem", failure.to_string())),
                    _ => None,
                };
                let word = match stranger {
                    Some(_) => login_words::OTHER_ACCOUNT,
                    None => login_words::LOG_IN,
                };
                let login = self.login.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .children(failure)
                    .child(
                        Button::new("login", word, Skin::PRIMARY)
                            .w_full()
                            .h(px(46.))
                            .child(word)
                            .on_click(move |_, _, cx| {
                                login.update(cx, |login, cx| login.start(cx));
                            }),
                    )
                    .into_any_element()
            }
        };
        let mut parts: Vec<AnyElement> = Vec::new();
        parts.extend(self.ended.map(|reason| ending(reason).into_any_element()));
        parts.push(
            field("link", "招待リンク", &self.link, State::Open, window, cx).into_any_element(),
        );
        parts.push(self.render_invite().into_any_element());
        parts.push(way_in);
        self.page.form(window, parts)
    }
}

/// The one line that says how asking to come in stands.
fn state(line: Div, text: &'static str) -> impl IntoElement {
    line.id("entry-state")
        .role(Aria::Status)
        .aria_label(text)
        .test_support()
}

fn ending(reason: EndReason) -> impl IntoElement {
    let tone = match reason {
        EndReason::WeLeft | EndReason::RoomClosed => Tone::Calm,
        EndReason::JoinedElsewhere | EndReason::Removed | EndReason::ConnectionLost => {
            Tone::Problem
        }
    };
    let text = room::explain(reason);
    notice(text, tone)
        .id("ending")
        .role(Aria::Status)
        .aria_label(text)
        .test_support()
}

impl Render for Lobby {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.is_closed() {
            let stranger = self.info().and_then(|info| info.logged_in_as.as_deref());
            let why = match stranger {
                Some(name) => words::not_invited(name),
                None => words::CLOSED_TEXT.into(),
            };
            let text = state(sentences(&why), words::CLOSED);
            let intro = intro(Icon::People, DESKTOP, words::CLOSED, text, window);
            landing(intro, self.render_closed(window, cx), window)
        } else {
            let text = "招待リンクを貼り付けて、参加する会議と自分の役割を確認してください。";
            let intro = intro(Icon::Link, DESKTOP, TITLE, text, window);
            landing(intro, self.render_form(window, cx), window)
        };
        let beside: AnyElement = match self.login.read(cx).is_logged_in() {
            true => home_button()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.give_up(cx);
                    cx.emit(LobbyEvent::Home);
                }))
                .into_any_element(),
            false => div()
                .typed(theme::SMALL)
                .text_color(theme::QUIET)
                .child(DESKTOP)
                .into_any_element(),
        };
        self.page.render("lobby", beside, content, window, cx)
    }
}
