//! Inside a call: the pictures of the others, who is here, and the controls.

mod chip;
mod dock;
mod floor;
mod login;
mod notices;
mod panel;
mod remove;
mod requests;
mod roof;
mod settings;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use clowdermeet_protocol::{ParticipantId, RecordingState, Role};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable as _, KeystrokeEvent,
    ScrollHandle, SharedString, Subscription, Task, Window, div, point, px,
};

use super::account::Login;
use super::assistant::{Ask, Assistant, OnAsk, Place, card};
use super::captions::Words;
use super::dialog::Opened;
use super::outside::Outside;
use super::recording::Phase;
use super::space::Space;
use super::theme;
use super::toast::Toast;
use super::video::VideoTile;
use super::words::{LINK_COPIED, role_changed};
use crate::api::{Failure, ServerClock};
use crate::backend::{Backend, Joined, LostCall, RecordingRequest, RoomAccess};
use crate::call::{CallControl, CallState, Connection, EndReason, Member, Voice};
use notices::Closed;
use panel::Panel;
use remove::Removal;
use requests::Requests;
use settings::SettingsDialog;

use self::login::LoginDialog;

pub struct RoomView {
    backend: Rc<dyn Backend>,
    login: Entity<Login>,
    outside: Outside,
    title: SharedString,
    access: RoomAccess,
    server_clock: ServerClock,
    control: CallControl,
    state: CallState,
    /// When we came in.
    began: Instant,
    tiles: HashMap<ParticipantId, (String, Entity<VideoTile>)>,
    request: Request,
    requests: Requests,
    copying: Task<()>,
    layout: Layout,
    /// Each layout keeps its own.
    looks: [Look; 2],
    is_narrow: bool,
    choosing_layout: bool,
    /// Stays large on the stage, whoever speaks.
    pinned: Option<ParticipantId>,
    /// Who spoke last, apart from us.
    speaker: Option<ParticipantId>,
    closed: Closed,
    assistant: Option<Assistant>,
    /// For a question to the assistant.
    question: Option<Entity<InputState>>,
    /// What the panel shows of its content.
    panel_scroll: ScrollHandle,
    focus: Focus,
    over: Option<Over>,
    toast: Entity<Toast>,
    _state_updates: Task<()>,
    _clock: Task<()>,
    _subscriptions: Vec<Subscription>,
}

/// The dialog that is open over the call.
enum Over {
    Settings(SettingsDialog),
    Removal(Removal),
    Login(LoginDialog),
}

/// How the people are arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Grid,
    Stage,
}

/// What is open besides the pictures.
#[derive(Clone, Copy, Default)]
struct Look {
    panel: Option<Panel>,
    captions: bool,
}

/// The last thing we asked the server about the recording. Its state itself comes with the call.
enum Request {
    None,
    Sent {
        what: RecordingRequest,
        _answer: Task<()>,
    },
    Failed(Failure),
}

/// Controls that change what they are while the keyboard is on them, or get it back.
struct Focus {
    /// The whole page. Without it the keyboard would stay in the input of the lobby, from where Tab
    /// leads nowhere.
    room: FocusHandle,
    microphone: FocusHandle,
    recording: FocusHandle,
    people: FocusHandle,
    notes: FocusHandle,
    panel: FocusHandle,
}

pub enum RoomEvent {
    Ended(EndReason),
}

impl EventEmitter<RoomEvent> for RoomView {}

pub fn explain(reason: EndReason) -> &'static str {
    match reason {
        EndReason::WeLeft => "ミーティングから退出しました。",
        EndReason::JoinedElsewhere => "別の端末で参加しています。",
        EndReason::Removed => {
            "会議から退出させられました。ホストか共同ホストの操作によるか、参加してから24時間が過ぎたためです。もう一度参加したいときは、招待してくれた人に確認してください。"
        }
        EndReason::RoomClosed => "会議が終了しました。",
        EndReason::ConnectionLost => {
            "接続が切れました。再接続できませんでした。通信環境を確認してください。"
        }
    }
}

impl RoomView {
    pub fn new(
        backend: Rc<dyn Backend>,
        joined: Joined,
        assistant: Option<Assistant>,
        login: Entity<Login>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut updates = joined.call.state;
        let state = updates.borrow().clone();
        // Shows the first state here too: the call may be over by now, and nobody can have
        // subscribed to our events before this function returns.
        updates.mark_changed();
        let state_updates = cx.spawn_in(window, async move |this, cx| {
            while updates.changed().await.is_ok() {
                let state = updates.borrow_and_update().clone();
                let shown = this.update_in(cx, |this, window, cx| this.show(state, window, cx));
                let Ok(()) = shown else {
                    return;
                };
            }
        });
        // The call and the recording both show how long they have been going on.
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(()) = this.update(cx, |_, cx| cx.notify()) else {
                    return;
                };
            }
        });
        let mut subscriptions = vec![
            // Not a listener on an element: with nothing focused, keys reach only the root.
            cx.observe_keystrokes(Self::on_key),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.set_narrow(theme::is_narrow(window), window, cx);
            }),
            cx.observe(&login, |_, _, cx| cx.notify()),
            cx.subscribe_in(&login, window, |this, _, event, window, cx| {
                this.on_login(event, window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.refresh_settings(window, cx);
                }
            }),
        ];
        let question = assistant.as_ref().map(|assistant| {
            let placeholder = format!("{}に質問する…", assistant.name);
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            subscriptions.push(
                cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.send_question(window, cx),
                    _ => cx.notify(),
                }),
            );
            input
        });
        let focus = Focus {
            room: cx.focus_handle(),
            microphone: cx.focus_handle(),
            recording: cx.focus_handle(),
            people: cx.focus_handle(),
            notes: cx.focus_handle(),
            panel: cx.focus_handle(),
        };
        focus.room.focus(window, cx);
        let is_narrow = theme::is_narrow(window);
        let has_notes = assistant.is_some() && !is_narrow && state.members.len() > 1;
        let outside = login.read(cx).outside().clone();
        Self {
            backend,
            login,
            outside,
            title: joined.room_title.into(),
            access: joined.access,
            server_clock: joined.clock,
            control: joined.call.control,
            state,
            began: cx.background_executor().now(),
            tiles: HashMap::new(),
            request: Request::None,
            requests: Requests::default(),
            copying: Task::ready(()),
            layout: Layout::Grid,
            looks: [
                Look {
                    panel: has_notes.then_some(Panel::Notes),
                    captions: false,
                },
                Look {
                    panel: None,
                    captions: true,
                },
            ],
            is_narrow,
            choosing_layout: false,
            pinned: None,
            speaker: None,
            closed: Closed::default(),
            assistant,
            question,
            panel_scroll: ScrollHandle::new(),
            focus,
            over: None,
            toast: cx.new(|_| Toast::new()),
            _state_updates: state_updates,
            _clock: clock,
            _subscriptions: subscriptions,
        }
    }

    /// How to come back if the connection was lost.
    pub fn lost_call(&self) -> LostCall {
        LostCall {
            access: self.access.clone(),
            muted: self.state.microphone.is_muted(),
        }
    }

    pub fn assistant(&self) -> Option<&Assistant> {
        self.assistant.as_ref()
    }

    /// Ours, as everybody sees it. It can change during the call.
    fn role(&self) -> Role {
        role_in(&self.state)
    }

    fn show(&mut self, state: CallState, window: &mut Window, cx: &mut Context<Self>) {
        if let Connection::Ended(reason) = state.connection {
            self.forget_requests();
            self.state = state;
            cx.emit(RoomEvent::Ended(reason));
            return;
        }
        let tiles = &mut self.tiles;
        tiles.retain(|id, (track, _)| {
            let feed = state.members.iter().find(|member| member.id == *id);
            feed.and_then(|member| member.video.as_ref())
                .is_some_and(|feed| feed.track == *track)
        });
        for member in &state.members {
            if let Some(feed) = &member.video {
                tiles.entry(member.id.clone()).or_insert_with(|| {
                    let tile = cx.new(|cx| VideoTile::new(feed.clone(), cx));
                    (feed.track.clone(), tile)
                });
            }
        }
        if state.recording != self.state.recording {
            self.request = Request::None;
            let was_active = self
                .state
                .recording
                .as_ref()
                .is_some_and(RecordingState::is_active);
            if was_active && state.recording == Some(RecordingState::Idle) {
                self.say("録画を停止しました", cx);
            }
        }
        if state.connection != Connection::Reconnecting {
            self.closed.reconnecting = false;
        }
        if self.closed.microphone != Some(state.microphone) {
            self.closed.microphone = None;
        }
        let is_here = |id: &ParticipantId| state.members.iter().any(|member| member.id == *id);
        self.pinned = self.pinned.take().filter(is_here);
        // Whoever goes on speaking stays large, even if somebody else joins in.
        let speakers: Vec<_> = state
            .members
            .iter()
            .filter(|member| !member.is_self && member.voice == Voice::Speaking)
            .map(|member| &member.id)
            .collect();
        let still_speaks = self
            .speaker
            .as_ref()
            .is_some_and(|speaker| speakers.contains(&speaker));
        if let (false, Some(first)) = (still_speaks, speakers.first()) {
            self.speaker = Some((*first).clone());
        }
        self.speaker = self.speaker.take().filter(is_here);
        let role = role_in(&state);
        if role != self.role() {
            self.say(role_changed(role), cx);
        }
        let has_other_settings = state.guest_entry != self.state.guest_entry;
        self.state = state;
        self.follow_requests(cx);
        if has_other_settings {
            self.refresh_settings(window, cx);
        }
        let makes_sense = match &self.over {
            None => true,
            Some(Over::Settings(_)) => role.can_manage_entry(),
            Some(Over::Removal(removal)) => removal.makes_sense(role, &self.state.members),
            Some(Over::Login(_)) => role == Role::Guest,
        };
        if !makes_sense {
            self.close_dialog(window, cx);
        }
        cx.notify();
    }

    /// One dialog at a time. It gets the keyboard, and gives it back when it closes.
    fn open(
        &mut self,
        over: impl FnOnce(Opened) -> Over,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_dialog(window, cx);
        self.over = Some(over(Opened::new(window, cx)));
        cx.notify();
    }

    fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.over.take() {
            None => return,
            Some(Over::Settings(dialog)) => dialog.close(window, cx),
            Some(Over::Removal(dialog)) => dialog.close(window, cx),
            Some(Over::Login(dialog)) => {
                self.login.update(cx, |login, cx| login.cancel(cx));
                dialog.close(window, cx);
            }
        }
        cx.notify();
    }

    fn closing(cx: &Context<Self>) -> impl Fn(&mut Window, &mut App) + Clone + 'static {
        let room = cx.entity();
        move |window, cx| room.update(cx, |room, cx| room.close_dialog(window, cx))
    }

    fn render_dialog(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(match self.over.as_ref()? {
            Over::Settings(dialog) => dialog.render(window, cx),
            Over::Removal(removal) => removal.render(self.state.guest_entry, window, cx),
            Over::Login(dialog) => dialog.render(self, window, cx),
        })
    }

    /// The link may have been replaced since we came in, so the server has to say what it is now.
    fn copy_link(&mut self, cx: &mut Context<Self>) {
        let answer = self.backend.meeting(self.access.room.clone());
        self.copying = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| match answer {
                Ok(meeting) => {
                    (this.outside.copy)(meeting.url, cx);
                    this.say(LINK_COPIED, cx);
                }
                Err(failure) => {
                    this.login.update(cx, |login, cx| login.heard(&failure, cx));
                    this.say(failure.to_string(), cx);
                }
            });
        });
    }

    fn ask(&mut self, request: RecordingRequest, cx: &mut Context<Self>) {
        let answer = self.backend.record(self.access.clone(), request);
        let answer = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.request = match answer {
                    // The new state comes through the room, and `show` ends the waiting then. Until
                    // then the button would offer once more what has just been done.
                    Ok(state) if this.state.recording.as_ref() != Some(&state) => return,
                    Ok(_) => Request::None,
                    Err(failure) => Request::Failed(failure),
                };
                cx.notify();
            });
        });
        self.request = Request::Sent {
            what: request,
            _answer: answer,
        };
        cx.notify();
    }

    fn asked(&self) -> Option<RecordingRequest> {
        match self.request {
            Request::Sent { what, .. } => Some(what),
            Request::None | Request::Failed(_) => None,
        }
    }

    fn recording(&self) -> Phase {
        Phase::of(self.state.recording.as_ref(), self.asked())
    }

    fn is_reconnecting(&self) -> bool {
        self.state.connection == Connection::Reconnecting
    }

    fn is_alone(&self) -> bool {
        self.state.members.len() <= 1
    }

    fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast.update(cx, |toast, cx| toast.say(text, cx));
    }

    fn look(&self) -> Look {
        self.looks[self.layout as usize]
    }

    fn look_mut(&mut self) -> &mut Look {
        &mut self.looks[self.layout as usize]
    }

    fn panel(&self) -> Option<Panel> {
        self.look().panel
    }

    fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if self.layout == layout {
            return;
        }
        self.layout = layout;
        if self.is_narrow {
            self.look_mut().panel = None;
        }
        self.scroll_panel();
        cx.notify();
    }

    /// The panel would cover the pictures of a narrow window.
    fn set_narrow(&mut self, is_narrow: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_narrow == is_narrow {
            return;
        }
        self.is_narrow = is_narrow;
        let has_notes = self.assistant.is_some() && self.layout == Layout::Grid;
        if is_narrow {
            self.close_panel(window, cx);
        } else if has_notes && !self.is_alone() {
            self.open_panel(Panel::Notes, cx);
        }
        cx.notify();
    }

    fn open_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.look_mut().panel = Some(panel);
        self.scroll_panel();
        cx.notify();
    }

    /// The transcript starts at what was said last, everything else at its beginning.
    fn scroll_panel(&self) {
        let has_answer = self
            .assistant
            .as_ref()
            .is_some_and(|assistant| assistant.notes.answer.is_some());
        match self.panel() {
            Some(Panel::Transcript) if !has_answer => self.panel_scroll.scroll_to_bottom(),
            _ => self.panel_scroll.set_offset(point(px(0.), px(0.))),
        }
    }

    fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.look_mut().panel.take() else {
            return;
        };
        if self.focus.panel.contains_focused(window, cx) {
            let opener = match panel {
                Panel::People => &self.focus.people,
                Panel::Notes | Panel::Transcript => &self.focus.notes,
            };
            opener.focus(window, cx);
        }
        cx.notify();
    }

    fn toggle_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.panel() {
            Some(Panel::People) => self.close_panel(window, cx),
            _ => self.open_panel(Panel::People, cx),
        }
    }

    fn toggle_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.panel() {
            Some(Panel::Notes | Panel::Transcript) => self.close_panel(window, cx),
            _ => self.open_panel(Panel::Notes, cx),
        }
    }

    fn toggle_captions(&mut self, cx: &mut Context<Self>) {
        let look = self.look_mut();
        look.captions = !look.captions;
        cx.notify();
    }

    fn pin(&mut self, person: &ParticipantId, cx: &mut Context<Self>) {
        let is_large = self.layout == Layout::Stage && self.pinned.as_ref() == Some(person);
        self.pinned = (!is_large).then(|| person.clone());
        self.set_layout(
            if is_large {
                Layout::Grid
            } else {
                Layout::Stage
            },
            cx,
        );
        cx.notify();
    }

    /// Who is large on the stage.
    fn large(&self) -> Option<&Member> {
        let members = &self.state.members;
        let find = |id: &Option<ParticipantId>| {
            let id = id.as_ref()?;
            members.iter().find(|member| member.id == *id)
        };
        find(&self.pinned)
            .or_else(|| members.iter().find(|member| member.shares_screen()))
            .or_else(|| find(&self.speaker))
            .or_else(|| members.iter().find(|member| !member.is_self))
    }

    fn on_key(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let types = self
            .question
            .as_ref()
            .is_some_and(|input| input.focus_handle(cx).is_focused(window));
        // Something else already did what the key is for: Escape closes an open menu first.
        if event.action.is_some() || event.keystroke.modifiers.modified() || self.over.is_some() {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.close_panel(window, cx),
            "1" if !types => self.set_layout(Layout::Grid, cx),
            "2" if !types => self.set_layout(Layout::Stage, cx),
            _ => {}
        }
    }

    fn send_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.question.clone() else {
            return;
        };
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() || input.read(cx).is_composing() {
            return;
        }
        input.update(cx, |input, cx| input.set_value("", window, cx));
        self.on_ask()(Ask::Answer(text.into()), window, cx);
    }

    /// What somebody wants from the assistant goes to whoever brought it into the room.
    fn on_ask(&self) -> OnAsk {
        let assistant = self.assistant.clone();
        let toast = self.toast.clone();
        Rc::new(move |request, window, cx| {
            let Some(assistant) = &assistant else {
                return;
            };
            let said = match request {
                Ask::Stop => Some(format!("{}の発言を止めました", assistant.name)),
                Ask::NotNow => Some("今回は発言を見送りました".into()),
                _ => None,
            };
            if let Some(said) = said {
                toast.update(cx, |toast, cx| toast.say(said, cx));
            }
            (assistant.on_ask)(request, window, cx);
        })
    }

    /// What the captions show, if they are on.
    fn words(&self) -> Option<Words> {
        self.assistant
            .as_ref()
            .filter(|_| self.look().captions)
            .and_then(Assistant::captions)
    }
}

/// Whoever has none, or is not there, counts as a guest.
fn role_in(state: &CallState) -> Role {
    let ourselves = state.members.iter().find(|member| member.is_self);
    ourselves.map_or(Role::Guest, |member| member.role)
}

impl Render for RoomView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let gap = match self.layout {
            _ if space.is_narrow() => px(10.),
            Layout::Grid => space.across(12., 1.2, 24.),
            Layout::Stage => space.gap(),
        };
        let strip = self
            .assistant
            .as_ref()
            .filter(|_| space.is_narrow() && !self.is_alone())
            .map(|assistant| {
                let captions = self.words().is_some() && self.panel().is_none();
                let place = Place::Between { captions };
                div().flex_none().mt(px(10.)).mx(space.margin()).child(card(
                    assistant,
                    place,
                    space,
                    self.on_ask(),
                    cx,
                ))
            });
        div()
            .track_focus(&self.focus.room)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .child(self.render_roof(space, cx))
            .children(self.render_notices(space, cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(gap)
                    .px(space.margin())
                    .child(self.render_people(space, window, cx))
                    .children(self.render_panel(space, window, cx)),
            )
            .children(strip)
            .child(self.render_dock(space, cx))
            .children(self.render_dialog(window, cx))
            .child(self.toast.clone())
    }
}
