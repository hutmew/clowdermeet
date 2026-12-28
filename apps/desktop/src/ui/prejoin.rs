//! The page before joining: see what the link leads to, enter a name, get the camera and the microphone ready, join.
//! Whoever needs a permission to come in asks for it here and waits.

mod asking;
mod preview;

use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{ErrorCode, GuestEntry, InviteInfo, InviteToken, Role};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Role as Aria, SharedString,
    Subscription, Task, TestSupportExt as _, Window, WindowId, canvas, div, px,
};

use super::account::dialog::{Closed, LoginDialog, Place};
use super::account::view::{Line, OnLogIn, login_line};
use super::account::{LoginEvent, Who};
use super::assistant::joining_card;
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::field::{State, field, first_chars, keep_within};
use super::icon::{self, Icon};
use super::page::{Page, problem};
use super::page_state::{message, text};
use super::parts::{eyebrow, tag};
use super::shared::Shared;
use super::space::Space;
use super::theme::{self, Type, Typed as _};
use super::words::transcript::told_sentence;
use super::words::{GO_HOME, account as login_words, entry as words, role_name};
use super::{Entered, Go, Pace, Prefill};
use crate::api::Failure;
use crate::backend::{LostCall, NotJoined, Stay};
use asking::{Request, state};
use preview::{OwnDevices, Refused, preview, settings};

/// The server takes no longer name.
const LONGEST_NAME: usize = 64;
/// A recording may start while somebody is still typing their name.
const ASK_AGAIN: Duration = Duration::from_secs(5);

pub struct Prejoin {
    shared: Shared,
    window: WindowId,
    /// As it was given to us, also if it leads nowhere.
    link: String,
    /// Of the link. None if that cannot be one.
    token: Option<InviteToken>,
    name: Entity<InputState>,
    /// The name of an account, which was put there by itself.
    filled_in: Option<String>,
    own: Entity<OwnDevices>,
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
    /// Why they are here and not in the call, until they try again.
    came_with: Option<SharedString>,
    /// Somebody wanted to join without a name.
    missing: bool,
    /// The settings of the devices push nothing out of the window.
    has_room: bool,
    /// Whatever else has to be there again after the call.
    prefill: Prefill,
    login: Option<OpenLogin>,
    pace: Pace,
    page: Page,
    /// What was on the page when the keyboard got its place there.
    keyboard: Option<Shown>,
    /// The name has just got the keyboard, and may be below the end of a low window.
    name_is_sought: bool,
    /// Of the button that joins or asks. It changes what it is while the keyboard is on it.
    main: FocusHandle,
    _subscriptions: [Subscription; 7],
}

struct OpenLogin {
    dialog: Entity<LoginDialog>,
    _subscriptions: [Subscription; 2],
}

enum Invite {
    Asking,
    Known(InviteInfo),
    Unusable(Failure),
}

enum Joining {
    No,
    Yes(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    Failed(Failure),
}

/// What the page has on it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// The link is being looked at.
    Checking,
    /// The link does not work, or nobody could tell.
    Unusable,
    /// Guests cannot come in, and this is one.
    Closed,
    Form,
}

impl EventEmitter<Go> for Prejoin {}

impl Prejoin {
    pub fn new(
        mut prefill: Prefill,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let login = &shared.login;
        // Whoever comes back finds the name that they had.
        let own_name = login.read(cx).name().map(str::to_owned);
        let filled_in = own_name.filter(|_| prefill.name.is_none());
        let first_name = prefill.name.take();
        let first_name = first_name.map(|name| first_chars(&name, LONGEST_NAME));
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("表示名を入力")
                .default_value(first_name.or(filled_in.clone()).unwrap_or_default())
        });
        // Nobody comes back to a call after so long. They join anew.
        let now = (shared.outside.now)();
        let lost = prefill.lost.take();
        let lost = lost.filter(|lost| lost.stay.is_none_or(|stay| !stay.is_over(now)));
        let mut choices = std::mem::take(&mut prefill.choices);
        if let Some(lost) = &lost {
            choices = lost.choices.clone();
        }
        if choices.devices == Default::default() {
            choices.devices = shared.calls.read(cx).devices.clone();
        }
        let own = cx.new(|cx| {
            let (devices, calls) = (shared.outside.devices.clone(), shared.calls.clone());
            OwnDevices::new(choices, devices, calls, cx)
        });
        let subscriptions = [
            cx.subscribe_in(&name, window, |this, name, event, window, cx| match event {
                InputEvent::Change => {
                    name.update(cx, |name, cx| keep_within(name, LONGEST_NAME, window, cx));
                    this.lost = None;
                    this.missing = false;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
            cx.observe_in(login, window, |this, _, window, cx| {
                this.fill_in_name(window, cx);
                if std::mem::take(&mut this.unasked) {
                    this.ask_about_link(cx);
                }
                cx.notify();
            }),
            // Another role, and perhaps another way in.
            cx.subscribe(login, |this, _, _: &LoginEvent, cx| this.ask_about_link(cx)),
            cx.observe(&shared.calls, |_, _, cx| cx.notify()),
            cx.observe(&own, |_, _, cx| cx.notify()),
            cx.subscribe(&own, |this, _, Refused, cx| {
                this.page.say(words::devices::REFUSED, cx);
            }),
            // Everything that decides about the devices is on the page.
            cx.observe_self(Self::follow),
        ];
        // Whoever goes somewhere else does not want to come in any more.
        cx.on_release(|this, _| this.withdraw()).detach();
        let space = Space::of(window, cx);
        let link = std::mem::take(&mut prefill.link);
        let mut prejoin = Self {
            page: Page::new(Behind::Glow, &shared, cx),
            shared,
            window: window.window_handle().window_id(),
            token: InviteToken::from_link(&link),
            link,
            name,
            filled_in,
            own,
            invite: Invite::Asking,
            asking: Task::ready(()),
            unasked: false,
            request: Request::None,
            joining: Joining::No,
            join_when_ready: prefill.join_when_ready,
            joins_by_itself: prefill.join_when_ready,
            was_inside: lost.as_ref().is_some_and(|lost| lost.stay.is_some()),
            lost,
            came_with: prefill.problem.take(),
            missing: false,
            has_room: has_room(space),
            login: None,
            pace: prefill.pace,
            prefill,
            keyboard: None,
            name_is_sought: false,
            main: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        prejoin.ask_about_link(cx);
        prejoin
    }

    pub fn name_input(&self) -> &Entity<InputState> {
        &self.name
    }

    /// With the name of the account, once for each account, unless somebody has typed another one.
    fn fill_in_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(own) = self.shared.login.read(cx).name().map(str::to_owned) else {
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

    /// Asks now, and from then on again and again. Whoever waits to be let in has other questions.
    fn ask_about_link(&mut self, cx: &mut Context<Self>) {
        self.ask_about_link_after(Duration::ZERO, cx);
    }

    fn ask_about_link_after(&mut self, pause: Duration, cx: &mut Context<Self>) {
        cx.notify();
        if self.is_waiting() {
            return;
        }
        self.asking = Task::ready(());
        let Some(token) = self.token.clone() else {
            // What the server would say.
            self.join_when_ready = false;
            self.invite = Invite::Unusable(Failure::Refused(ErrorCode::NotFound));
            return;
        };
        self.unasked = *self.shared.login.read(cx).who() == Who::Unread;
        if self.unasked {
            return;
        }
        let backend = self.shared.backend.clone();
        // Replacing the task drops the question before this one.
        self.asking = cx.spawn(async move |this, cx| {
            let mut pause = pause;
            loop {
                cx.background_executor().timer(pause).await;
                pause = ASK_AGAIN;
                let answer = backend.invite(token.clone()).await;
                let Ok(()) = this.update(cx, |this, cx| this.hear_about_link(answer, cx)) else {
                    return;
                };
            }
        });
    }

    fn hear_about_link(&mut self, answer: Result<InviteInfo, Failure>, cx: &mut Context<Self>) {
        // Somebody has pressed the button while the answer was on its way.
        if self.is_waiting() || self.is_joining() {
            return;
        }
        let is_first = !matches!(self.invite, Invite::Known(_));
        match answer {
            Ok(mut info) => {
                self.check_login(&info, cx);
                if info.entry != GuestEntry::Ask {
                    self.request = Request::None;
                }
                // The server does not say it to somebody who would have to ask. Whoever was let in has heard it at that
                // moment.
                if self.lost.is_some() && info.recording_active.is_none() {
                    info.recording_active = self.info().and_then(|info| info.recording_active);
                }
                // Not where a notice about a recording comes below them, or those about asking to come in.
                if is_first {
                    self.has_room &= info.recording_active == Some(false);
                }
                self.has_room &= info.entry == GuestEntry::Open;
                let has_room = self.has_room;
                self.own.update(cx, |own, cx| own.set_room(has_room, cx));
                self.invite = Invite::Known(info);
            }
            // A server that is away for a moment must not take a form away that somebody is filling in.
            Err(Failure::Unreachable) if !is_first => {}
            Err(failure) => self.invite = Invite::Unusable(failure),
        }
        if std::mem::take(&mut self.join_when_ready) {
            self.go_on(cx);
        }
        cx.notify();
    }

    fn check_again(&mut self, cx: &mut Context<Self>) {
        self.invite = Invite::Asking;
        self.ask_about_link(cx);
    }

    /// The login goes along with the question. If the server does not know it, it has ended somewhere else.
    fn check_login(&self, info: &InviteInfo, cx: &mut Context<Self>) {
        if info.logged_in_as.is_none() && self.shared.login.read(cx).is_logged_in() {
            self.shared
                .login
                .update(cx, |login, cx| login.look_again(cx));
        }
    }

    /// Enter was pressed after the name, or the button.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // gpui offers Enter to the input method first, which normally keeps it. Some hand it back
        // with the text still unfinished, and that Enter must not send half a name.
        if self.name.read(cx).is_composing() || self.is_elsewhere(cx) {
            return;
        }
        if self.display_name(cx).is_empty() {
            self.missing = true;
            self.name.update(cx, |name, cx| name.focus(window, cx));
            cx.notify();
            return;
        }
        self.go_on(cx);
    }

    /// Joins, or asks whether that is allowed.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        let Some(info) = self.info() else {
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
        let (Some(token), false) = (self.token.clone(), self.is_joining()) else {
            return;
        };
        // Another window may have been faster.
        let (calls, window) = (self.shared.calls.clone(), self.window);
        if !calls.update(cx, |calls, cx| calls.claim(window, cx)) {
            return;
        }
        let request = match &self.request {
            Request::LetIn { token, .. } => Some(token.clone()),
            _ => None,
        };
        // Whoever comes back to a call finds in it whether it is recorded, as before.
        let comes_back = self.lost.is_some() && self.was_inside;
        let knows_of_recording = self.is_recorded() || self.joins_by_itself || comes_back;
        let (backend, name) = (self.shared.backend.clone(), self.display_name(cx));
        let lost = self.lost.clone();
        let now = self.shared.outside.now.clone();
        let pressed = now();
        // The call opens the camera anew.
        let closed = self.own.update(cx, |own, cx| own.close(cx));
        self.joining = Joining::Yes(cx.spawn(async move |this, cx| {
            closed.await;
            let choices = this.read_with(cx, |this, cx| this.own.read(cx).choices().clone());
            let Ok(choices) = choices else {
                return;
            };
            let entry = match lost {
                Some(lost) => backend.rejoin(LostCall { choices, ..lost }, knows_of_recording),
                None => backend.join(token, name, request, choices, knows_of_recording),
            };
            // The buttons go on working while it connects.
            let live = entry.choices.clone();
            let following = this.update(cx, |this, cx| {
                cx.observe(&this.own, move |_, own, cx| {
                    let now = own.read(cx).choices();
                    live.send_if_modified(|sent| {
                        let is_other = sent != now;
                        sent.clone_from(now);
                        is_other
                    });
                })
            });
            let answer = entry.await;
            drop(following);
            let _ = this.update(cx, |this, cx| {
                match answer {
                    // The Mac has slept until the answer came, and nobody expects to be on air. Letting go of the call
                    // leaves it.
                    Ok(_) if Stay::was_away(pressed, now()) => {
                        this.release(cx);
                        this.joining = Joining::No;
                        (this.request, this.lost) = (Request::None, None);
                        this.came_with = Some(words::AWAY_TOO_LONG.into());
                        this.ask_about_link(cx);
                    }
                    Ok(joined) => {
                        // It has been used.
                        this.request = Request::None;
                        let again = Prefill {
                            link: this.link.clone(),
                            name: Some(this.display_name(cx)),
                            join_when_ready: false,
                            ..this.prefill.clone()
                        };
                        cx.emit(Go::joined(Entered { joined, again }));
                    }
                    Err(NotJoined { failure, lost }) => {
                        this.release(cx);
                        this.not_joined(failure, lost, cx);
                    }
                }
                cx.notify();
            });
        }));
        self.came_with = None;
        cx.notify();
    }

    fn release(&self, cx: &mut Context<Self>) {
        let window = self.window;
        self.shared
            .calls
            .update(cx, |calls, cx| calls.release(window, cx));
    }

    /// Another window has a call.
    fn is_elsewhere(&self, cx: &App) -> bool {
        self.shared.calls.read(cx).is_elsewhere(self.window)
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
            self.ask_about_link(cx);
        } else if failure == Failure::Recorded {
            // It has begun since the page was told last. Now the page says it, and the next press knows of it.
            if let Invite::Known(info) = &mut self.invite {
                info.recording_active = Some(true);
            }
            self.joining = Joining::No;
            // An answer that is on its way is older.
            self.ask_about_link_after(ASK_AGAIN, cx);
        } else {
            self.joining = Joining::Failed(failure);
        }
    }

    /// Camera and microphone are open only while somebody gets ready here.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let in_use = self.shown() == Shown::Form && !self.is_joining() && !self.is_elsewhere(cx);
        self.own.update(cx, |own, cx| own.set_in_use(in_use, cx));
    }

    fn open_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(invite) = self.token.clone() else {
            return;
        };
        let (place, shared) = (Place::BeforeJoining(invite), self.shared.clone());
        let dialog = cx.new(|cx| LoginDialog::new(place, shared, window, cx));
        let subscriptions = [
            cx.subscribe(&dialog, |this, _, Closed, cx| {
                this.login = None;
                cx.notify();
            }),
            // `AppView` opens a window for it, and this page stays as it is.
            cx.subscribe(&dialog, |_, _, go: &Go, cx| cx.emit(go.clone())),
        ];
        self.login = Some(OpenLogin {
            dialog,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    fn log_in(cx: &Context<Self>) -> OnLogIn {
        let this = cx.entity();
        Rc::new(move |window, cx| this.update(cx, |this, cx| this.open_login(window, cx)))
    }

    fn is_joining(&self) -> bool {
        matches!(self.joining, Joining::Yes(_))
    }

    /// Whether the page says that there is a recording. None as long as the server does not tell somebody who would
    /// have to ask.
    fn recording(&self) -> Option<bool> {
        match self.request {
            Request::LetIn { recording, .. } => Some(recording),
            _ => self.info()?.recording_active,
        }
    }

    fn is_recorded(&self) -> bool {
        self.recording() == Some(true)
    }

    /// Where audio and words may go. It stands on the page only together with the recording.
    fn told(&self) -> Option<String> {
        let info = self.info().filter(|_| self.is_recorded())?;
        told_sentence(info.text_services.as_ref())
    }

    fn shown(&self) -> Shown {
        match &self.invite {
            Invite::Asking => Shown::Checking,
            Invite::Unusable(_) => Shown::Unusable,
            Invite::Known(info) => {
                let is_on_the_way = self.lost.is_some() || self.is_waiting() || self.is_joining();
                match info.entry == GuestEntry::Closed && !is_on_the_way {
                    true => Shown::Closed,
                    false => Shown::Form,
                }
            }
        }
    }

    fn display_name(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn info(&self) -> Option<&InviteInfo> {
        match &self.invite {
            Invite::Known(info) => Some(info),
            _ => None,
        }
    }

    /// Whatever the page shows now, Tab goes on from there, and the name can be typed at once.
    fn place_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown();
        // The dialog has it, and gives it back.
        if self.login.is_some() || self.keyboard == Some(shown) {
            return;
        }
        self.keyboard = Some(shown);
        self.name_is_sought = shown == Shown::Form;
        cx.defer_in(window, move |this, window, cx| match shown {
            Shown::Form => this.name.update(cx, |name, cx| name.focus(window, cx)),
            _ => this.page.focus.focus(window, cx),
        });
    }

    /// Nobody types into something that they do not see.
    fn seek_name(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        canvas(
            move |bounds, window, cx| {
                let is_sought = this.update(cx, |this, _| {
                    let is_sought = std::mem::take(&mut this.name_is_sought);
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
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    fn render_checking(&self, window: &Window) -> AnyElement {
        let home = Button::new("home", GO_HOME, Skin::PRIMARY)
            .min_h(px(38.))
            .px(px(15.))
            .mt(px(12.))
            .icon(Icon::Left, icon::NORMAL)
            .child(GO_HOME);
        message("prejoin-checking", Icon::Clock, words::CHECKING, window)
            .child(text("page-text", words::CHECKING_TEXT, Aria::Status))
            .child(self.page.leads(home, Go::Home))
            .into_any_element()
    }

    fn render_unusable(
        &self,
        failure: &Failure,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (icon, title, why) = match failure {
            Failure::Refused(ErrorCode::NotFound) => (
                Icon::Link,
                words::LINK_UNUSABLE_TITLE,
                words::LINK_UNUSABLE.into(),
            ),
            failure => (Icon::Info, words::NOT_CHECKED, failure.to_string()),
        };
        let again = Button::new("check-again", words::CHECK_AGAIN, Skin::NORMAL)
            .min_h(px(38.))
            .px(px(15.))
            .mt(px(12.))
            .icon(Icon::Left, icon::NORMAL)
            .child(words::CHECK_AGAIN)
            .on_click(cx.listener(|this, _, _, cx| this.check_again(cx)));
        message("prejoin-unusable", icon, title, window)
            .child(text("invite-problem", why, Aria::Alert))
            .child(again)
            .into_any_element()
    }

    /// In place of the form: the way to another account.
    fn render_closed(
        &self,
        info: &InviteInfo,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (why, word) = match &info.logged_in_as {
            Some(name) => (words::not_invited(name), login_words::OTHER_ACCOUNT),
            None => (words::CLOSED_TEXT.into(), login_words::LOG_IN),
        };
        let way_in = match self.shared.login.read(cx).is_offered() {
            true => {
                let log_in = Self::log_in(cx);
                Button::new("login", word, Skin::PRIMARY)
                    .min_h(px(38.))
                    .px(px(15.))
                    .mt(px(12.))
                    .child(word)
                    .on_click(move |_, window, cx| log_in(window, cx))
                    .into_any_element()
            }
            false => {
                let why = Failure::NotEncrypted.to_string();
                text("login-state", why, Aria::Status).into_any_element()
            }
        };
        let closed = message("prejoin-closed", Icon::People, words::CLOSED, window)
            .child(text("page-text", why, Aria::Label))
            .child(way_in);
        // It takes the place of the form while somebody looks at that.
        state(div().m_auto().child(closed), words::CLOSED).into_any_element()
    }

    /// The own picture, and beside it or below it everything that somebody has to do.
    fn render_form(
        &self,
        info: &InviteInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const PADDING: f32 = 14.;
        const GAP: f32 = 18.;
        let space = Space::of(window, cx);
        let narrow = space.is_narrow();
        let (margins, widest) = match space {
            _ if narrow => (36., 510.),
            _ if space.is_up_to(940.) => (54., 1180.),
            _ => (72., 1180.),
        };
        let width = (space.width - margins).min(widest);
        // Its borders are inside too.
        let inner = width - 2. * (PADDING + 1.);
        let (left, right) = match space {
            _ if narrow => (inner, inner),
            _ if space.is_up_to(940.) => ((inner - GAP) / 2., (inner - GAP) / 2.),
            _ => {
                let part = (inner - GAP) / 2.45;
                (part * 1.45, part)
            }
        };
        let name = self.name.read(cx).value();
        let picture = preview(&self.own, &name, left, space, cx);
        let fields = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(right))
            .map(|fields| match narrow {
                true => fields.gap(px(14.)),
                false => fields.gap(px(GAP)).p(px(20.)),
            })
            .children(self.render_fields(info, space, window, cx));
        div()
            .id("prejoin-form")
            .test_support()
            .m_auto()
            .flex()
            .flex_none()
            .w(px(width))
            .gap(px(GAP))
            .p(px(PADDING))
            .rounded(px(28.))
            .border_1()
            .border_color(theme::LINE)
            .bg(theme::PAPER)
            .map(|card| match narrow {
                true => card.flex_col().child(picture),
                // The picture is as high as the form.
                false => card.items_center().child(picture.self_stretch()),
            })
            .child(fields)
            .into_any_element()
    }

    fn render_fields(
        &self,
        info: &InviteInfo,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let state_of_name = match self.is_waiting() {
            true => State::Locked,
            false => State::missing(self.missing),
        };
        let problems = self.own.read(cx).problems();
        let ids = ["microphone-problem", "camera-problem"];
        let devices = ids.into_iter().zip(problems);
        let devices = devices.filter_map(|(id, text)| Some(problem(id, text?).into_any_element()));
        let mut parts: Vec<AnyElement> = vec![
            heading(info, space).into_any_element(),
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(tag(role_name(info.role)))
                .when(self.recording() == Some(false), |row| {
                    row.child(small(words::NOT_RECORDED))
                })
                .into_any_element(),
            self.render_login(info, cx),
        ];
        if self.must_ask() {
            let line = state(small(words::MUST_ASK), words::MUST_ASK);
            parts.push(line.into_any_element());
        }
        let assistant = self.prefill.assistant.as_ref();
        parts.extend(assistant.map(|assistant| joining_card(assistant).into_any_element()));
        let name = field("name", "表示名", &self.name, state_of_name, window, cx);
        let name = div().relative().child(self.seek_name(cx)).child(name);
        parts.push(name.into_any_element());
        parts.push(settings(&self.own, cx).into_any_element());
        parts.extend(devices);
        if let Some(why) = self.came_with.clone() {
            parts.push(problem("came-with", why).into_any_element());
        }
        if let Joining::Failed(failure) = &self.joining {
            parts.push(problem("join-problem", failure.to_string()).into_any_element());
        }
        parts.extend(self.render_request());
        if self.is_recorded() {
            let text = Failure::Recorded.to_string() + &self.told().unwrap_or_default();
            parts.push(problem("recording-warning", text).into_any_element());
        }
        if self.is_elsewhere(cx) {
            parts.push(problem("other-call", words::OTHER_CALL).into_any_element());
        }
        parts.push(self.render_main_button(cx).into_any_element());
        let give_up = self.render_give_up(cx);
        parts.extend(give_up.map(IntoElement::into_any_element));
        parts
    }

    /// Who is logged in, and the way to another role.
    fn render_login(&self, info: &InviteInfo, cx: &Context<Self>) -> AnyElement {
        let line = match &info.logged_in_as {
            None => Line::LoggedOut(words::LOG_IN),
            Some(name) if info.role == Role::Guest => Line::Stranger(name.clone().into()),
            Some(name) => {
                let text = login_words::logged_in_as(name);
                return small(text.clone())
                    .id("logged-in-as")
                    .role(Aria::Status)
                    .aria_label(text)
                    .test_support()
                    .into_any_element();
            }
        };
        login_line(&self.shared, line, &Self::log_in(cx), cx).into_any_element()
    }
}

impl Render for Prejoin {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.place_keyboard(window, cx);
        if self.info().is_none() {
            self.has_room = has_room(Space::of(window, cx));
        }
        let content = match (&self.invite, self.shown()) {
            (Invite::Asking, _) => self.render_checking(window),
            (Invite::Unusable(failure), _) => self.render_unusable(failure, window, cx),
            (Invite::Known(info), Shown::Closed) => self.render_closed(info, window, cx),
            (Invite::Known(info), _) => self.render_form(info, window, cx),
        };
        let is_logged_in = self.shared.login.read(cx).is_logged_in();
        let way_back = match self.invite {
            // The page has the same button.
            Invite::Asking if is_logged_in => div().into_any_element(),
            _ => self.page.way_back(cx),
        };
        self.page
            .render("prejoin", way_back, content, window, cx)
            .track_focus(&self.page.focus)
            .children(self.login.as_ref().map(|login| login.dialog.clone()))
    }
}

/// Whether the settings of the devices fit into the window with everything else.
fn has_room(space: Space) -> bool {
    space.height > 960. && space.width > 760.
}

/// The meeting to which the link leads.
fn heading(info: &InviteInfo, space: Space) -> Div {
    let title = SharedString::from(info.room_title.clone());
    let narrow = space.is_narrow();
    div()
        .when(!narrow, |heading| {
            heading.child(eyebrow(Icon::Camera, words::GET_READY))
        })
        .child(
            div()
                .id("title")
                .role(Aria::Heading)
                .aria_label(title.clone())
                .test_support()
                .when(!narrow, |title| title.mt(px(10.)))
                .typed(Type::new(space.across(22., 2.1, 32.).as_f32(), 700., 1.4))
                .child(title),
        )
}

fn small(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .typed(theme::SMALL)
        .text_color(theme::QUIET)
        .child(text.into())
}
