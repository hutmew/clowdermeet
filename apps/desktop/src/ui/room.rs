//! Inside a call: the pictures of the others, who is here, and the controls.

mod chip;
mod devices;
mod dock;
mod floor;
mod notices;
mod panel;
mod remove;
mod requests;
mod roof;
mod settings;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{ParticipantId, RecordingAccess, RecordingId, RecordingState, Role};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable as _, KeystrokeEvent,
    ScrollHandle, SharedString, Subscription, Task, Window, WindowId, div, point, px,
};

use super::account::LoginEvent;
use super::account::dialog::{Closed as LoginClosed, LoginDialog, Place as LoginPlace};
use super::assistant::{Ask, Assistant, OnAsk, Place, card};
use super::captions::Words;
use super::dialog::Opened;
use super::files::{Files, Place as FilesPlace, Right};
use super::player::PlayerView;
use super::recording::Phase;
use super::shared::Shared;
use super::space::Space;
use super::theme;
use super::toast::Toast;
use super::video::VideoTile;
use super::words::entry::AWAY_TOO_LONG;
use super::words::entry::devices::{REFUSED, failed};
use super::words::{LINK_COPIED, role_changed, room as words};
use super::{Ending, Entered, Go, Prefill};
use crate::api::{Failure, ServerClock};
use crate::backend::{LostCall, MeetingChange, RecordingRequest, RecordingsOf, RoomAccess, Stay};
use crate::call::{
    CallControl, CallState, Choices, Command, Connection, EndReason, MediaFailure, Member, Refusal,
    Voice,
};
use devices::{DeviceMenu, DevicesDialog, Switching};
use notices::Closed;
use panel::Panel;
use remove::Removal;
use requests::Requests;
use settings::SettingsDialog;

pub struct RoomView {
    shared: Shared,
    window: WindowId,
    title: SharedString,
    access: RoomAccess,
    server_clock: ServerClock,
    control: CallControl,
    state: CallState,
    stay: Stay,
    /// For joining again after the call.
    again: Prefill,
    /// One for each camera and each screen, by its track.
    tiles: HashMap<String, Entity<VideoTile>>,
    /// The last thing we asked the server about the recording. Its state itself comes with the call.
    asked: Option<Asked>,
    requests: Requests,
    /// What somebody has just tried and did not work, until they close it or try something else.
    problem: Option<SharedString>,
    /// Shown as chosen until the room says so too.
    access_choice: Option<(RecordingAccess, Task<()>)>,
    /// The server works out our role again.
    identifying: Task<()>,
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
    /// Where audio and words may go, as this person has closed it since the recording of now began. With another service
    /// it is another sentence.
    told: Option<SharedString>,
    device_menu: Option<DeviceMenu>,
    switching: Option<Switching>,
    /// Only while the panel shows them, so that nothing plays that nobody sees.
    files: Option<(Entity<Files>, Subscription)>,
    /// What was said in this one stood in the panel of the other layout.
    reading: Option<RecordingId>,
    /// Whether this meeting can have texts, for what stands about them at the access to the recordings. False as long as
    /// nobody knows.
    has_texts: bool,
    /// Whether it has them is asked for with the first list.
    asking_for_texts: Option<Task<()>>,
    /// A recording is played over the whole window.
    plays_large: bool,
    assistant: Option<Assistant>,
    /// For a question to the assistant.
    question: Option<Entity<InputState>>,
    /// What the panel shows of its content.
    panel_scroll: ScrollHandle,
    /// The same for the small pictures.
    others_scroll: ScrollHandle,
    focus: Focus,
    /// The buttons that make somebody large. Each moves with its person.
    pins: HashMap<ParticipantId, FocusHandle>,
    over: Option<Over>,
    toast: Entity<Toast>,
    _state_updates: Task<()>,
    _clock: Task<()>,
    _subscriptions: Vec<Subscription>,
}

/// The dialog that is open over the call.
enum Over {
    Devices(DevicesDialog),
    Settings(SettingsDialog),
    Removal(Removal),
    Login {
        dialog: Entity<LoginDialog>,
        _subscriptions: [Subscription; 2],
    },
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

struct Asked {
    what: RecordingRequest,
    _answer: Task<()>,
}

/// Controls that change what they are while the keyboard is on them, or get it back.
struct Focus {
    /// The whole page. Without it the keyboard would stay in an input of the page before joining, from where Tab
    /// leads nowhere.
    room: FocusHandle,
    microphone: FocusHandle,
    camera: FocusHandle,
    share: FocusHandle,
    recording: FocusHandle,
    people: FocusHandle,
    notes: FocusHandle,
    /// Around all of the panel.
    panel: FocusHandle,
    /// What leads to each panel at the head of it.
    tabs: [FocusHandle; 4],
    close_panel: FocusHandle,
    /// The small pictures.
    others: FocusHandle,
    /// The buttons of the notices, by their ids.
    notices: HashMap<&'static str, FocusHandle>,
    /// What the notice is about whose button has the keyboard, or had it last.
    after_notice: Option<FocusHandle>,
}

impl EventEmitter<Go> for RoomView {}

impl RoomView {
    pub fn new(
        Entered { joined, again }: Entered,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (login, toast) = (shared.login.clone(), shared.toast.clone());
        let assistant = again.assistant.clone();
        let own_window = window.window_handle().window_id();
        shared.calls.update(cx, |calls, cx| {
            calls.begin(own_window, joined.call.control.sound(), cx);
        });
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
                let Ok(()) = this.update(cx, |this, cx| {
                    if this.state.connection == Connection::Online {
                        this.look_at_clock(cx);
                    }
                    cx.notify();
                }) else {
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
            cx.subscribe(&login, |this, _, event, cx| match event {
                LoginEvent::LoggedIn => this.identify(cx),
                // The server knows it already, and with it our role.
                LoginEvent::LoggedOut => {}
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.refresh_settings(window, cx);
                }
            }),
            cx.on_focus_lost(window, Self::go_on_from),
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
            camera: cx.focus_handle(),
            share: cx.focus_handle(),
            recording: cx.focus_handle(),
            people: cx.focus_handle(),
            notes: cx.focus_handle(),
            panel: cx.focus_handle(),
            tabs: std::array::from_fn(|_| cx.focus_handle()),
            close_panel: cx.focus_handle(),
            others: cx.focus_handle().tab_stop(true),
            notices: notices::BUTTONS.map(|id| (id, cx.focus_handle())).into(),
            after_notice: None,
        };
        focus.room.focus(window, cx);
        let is_narrow = theme::is_narrow(window);
        let has_notes = assistant.is_some() && !is_narrow && state.members.len() > 1;
        let now = (shared.outside.now)();
        let stay = Stay {
            since: joined.stay.map_or(now, |stay| stay.since),
            last_connected: now,
        };
        Self {
            shared,
            window: own_window,
            title: joined.room_title.into(),
            access: joined.access,
            server_clock: joined.clock,
            control: joined.call.control,
            state,
            stay,
            again,
            tiles: HashMap::new(),
            asked: None,
            requests: Requests::default(),
            problem: None,
            access_choice: None,
            identifying: Task::ready(()),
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
            told: None,
            device_menu: None,
            switching: None,
            files: None,
            reading: None,
            has_texts: false,
            asking_for_texts: None,
            plays_large: false,
            assistant,
            question,
            panel_scroll: ScrollHandle::new(),
            others_scroll: ScrollHandle::new(),
            focus,
            pins: HashMap::new(),
            over: None,
            toast,
            _state_updates: state_updates,
            _clock: clock,
            _subscriptions: subscriptions,
        }
    }

    /// How to come back if the connection was lost.
    fn lost_call(&self) -> LostCall {
        LostCall {
            access: self.access.clone(),
            choices: Choices {
                microphone: !self.state.microphone.is_muted(),
                camera: self.state.camera.is_wanted(),
                devices: self.state.devices.clone(),
            },
            stay: Some(self.stay),
        }
    }

    fn end(&mut self, reason: EndReason, cx: &mut Context<Self>) {
        let lost = (reason == EndReason::ConnectionLost).then(|| self.lost_call());
        cx.emit(Go::Ended(Rc::new(Ending {
            reason,
            title: self.title.clone(),
            access: self.access.clone(),
            role: self.role(),
            recording_access: self.state.recording_access,
            again: Prefill {
                lost,
                ..self.again.clone()
            },
        })));
    }

    /// To be called while there is a connection. The Mac may have slept, and the call goes on as if nothing had been.
    /// Nobody expects to be on air then, so this leaves, and says so.
    fn look_at_clock(&mut self, cx: &mut Context<Self>) -> bool {
        let now = (self.shared.outside.now)();
        let is_over = self.stay.is_over(now);
        if is_over {
            self.control.send(Command::Leave);
            self.forget_requests();
            cx.emit(Go::prejoin(Prefill {
                problem: Some(AWAY_TOO_LONG.into()),
                ..self.again.clone()
            }));
        }
        self.stay.last_connected = now;
        is_over
    }

    /// Ours, as everybody sees it. It can change during the call.
    fn role(&self) -> Role {
        role_in(&self.state)
    }

    fn show(&mut self, state: CallState, window: &mut Window, cx: &mut Context<Self>) {
        // With a connection that has just come back they are on air at once.
        let has_been_online =
            [self.state.connection, state.connection].contains(&Connection::Online);
        if has_been_online && self.look_at_clock(cx) {
            return;
        }
        if let Connection::Ended(reason) = state.connection {
            self.forget_requests();
            // Without a connection nobody knows who is here, nor what is on. But whoever has just muted themselves must
            // not be on air when they come back.
            if state.microphone.is_muted() {
                self.state.microphone = state.microphone;
            }
            self.end(reason, cx);
            self.state.connection = state.connection;
            return;
        }
        let feeds = || {
            let members = state.members.iter();
            members.flat_map(|member| member.camera.iter().chain(&member.screen))
        };
        self.tiles
            .retain(|track, _| feeds().any(|feed| feed.track == *track));
        for feed in feeds() {
            self.tiles
                .entry(feed.track.clone())
                .or_insert_with(|| cx.new(|cx| VideoTile::new(feed.clone(), cx)));
        }
        if state.recording != self.state.recording {
            self.asked = None;
            if is_recorded(&self.state) && state.recording == Some(RecordingState::Idle) {
                self.say("録画を停止しました", cx);
            }
            if let Some((files, _)) = &self.files {
                files.update(cx, |files, cx| files.look_again(window, cx));
            }
        }
        if is_not_recorded(&state) {
            // Of the next one they have to read it again.
            self.told = None;
        }
        if state.connection != Connection::Reconnecting {
            self.closed.reconnecting = false;
        }
        if self.closed.microphone != Some(state.microphone) {
            self.closed.microphone = None;
        }
        if state.camera != self.state.camera {
            self.closed.camera = false;
        }
        if state.recording_access != self.state.recording_access {
            self.access_choice = None;
        }
        let is_here = |id: &ParticipantId| state.members.iter().any(|member| member.id == *id);
        self.pins.retain(|id, _| is_here(id));
        for member in &state.members {
            self.pins
                .entry(member.id.clone())
                .or_insert_with(|| cx.focus_handle());
        }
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
        let has_other_settings = state.guest_entry != self.state.guest_entry
            || state.recording_access != self.state.recording_access;
        // Also when they have stopped it in the menu bar of macOS.
        if state.sharing != self.state.sharing {
            let said = match state.sharing {
                true => "画面を共有しています",
                false => "画面共有を停止しました",
            };
            self.say(said, cx);
            if state.sharing && self.is_narrow {
                self.close_panel(window, cx);
            }
        }
        let refused = state.refused.filter(|new| {
            let last = self.state.refused.as_ref();
            last.is_none_or(|last| last.number != new.number)
        });
        self.state = state;
        if let Some(refused) = refused {
            self.hear_refusal(refused.what, cx);
        }
        self.follow_devices(cx);
        self.follow_right(window, cx);
        self.follow_requests(cx);
        if has_other_settings {
            self.refresh_settings(window, cx);
        }
        let makes_sense = match &self.over {
            None | Some(Over::Devices(_)) => true,
            Some(Over::Settings(_)) => role.can_manage_entry(),
            Some(Over::Removal(removal)) => removal.makes_sense(role, &self.state.members),
            Some(Over::Login { .. }) => role == Role::Guest,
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
            Some(Over::Devices(dialog)) => dialog.close(window, cx),
            Some(Over::Settings(dialog)) => dialog.close(window, cx),
            Some(Over::Removal(dialog)) => dialog.close(window, cx),
            Some(Over::Login { dialog, .. }) => {
                dialog.update(cx, |dialog, cx| dialog.close(window, cx));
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
            Over::Devices(dialog) => dialog.render(self.problem.clone(), window, cx),
            Over::Settings(dialog) => dialog.render(window, cx),
            Over::Removal(removal) => removal.render(self.state.guest_entry, window, cx),
            Over::Login { dialog, .. } => dialog.clone().into_any_element(),
        })
    }

    fn open_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
        let place = LoginPlace::InCall(self.access.clone());
        let dialog = cx.new(|cx| LoginDialog::new(place, self.shared.clone(), window, cx));
        let subscriptions = [
            cx.subscribe(&dialog, |this, _, LoginClosed, cx| {
                if let Some(Over::Login { .. }) = this.over {
                    this.over = None;
                    cx.notify();
                }
            }),
            // `AppView` opens a window for it, and the call goes on in this one.
            cx.subscribe(&dialog, |_, _, go: &Go, cx| cx.emit(go.clone())),
        ];
        self.over = Some(Over::Login {
            dialog,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    /// Our own line in the list changes a moment after the answer, and with it the buttons.
    fn identify(&mut self, cx: &mut Context<Self>) {
        // The dialog asks by itself, and says what has come of it.
        if let Some(Over::Login { .. }) = self.over {
            return;
        }
        let answer = self.shared.backend.identify(self.access.clone());
        self.identifying = cx.spawn(async move |_, _| {
            if let Err(failure) = answer.await {
                tracing::warn!(%failure, "the server did not say which role the new login has here");
            }
        });
    }

    /// The link may have been replaced since we came in, so the server has to say what it is now.
    fn copy_link(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
        let answer = self.shared.backend.meeting(self.access.room.clone());
        self.copying = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| match answer {
                Ok(meeting) => {
                    (this.shared.outside.copy)(meeting.url, cx);
                    this.say(LINK_COPIED, cx);
                }
                Err(failure) => this.tell(&failure, cx),
            });
        });
    }

    /// What the server has said to something that somebody has just tried.
    fn tell(&mut self, failure: &Failure, cx: &mut Context<Self>) {
        self.shared
            .login
            .update(cx, |login, cx| login.heard(failure, cx));
        self.problem = Some(failure.to_string().into());
        cx.notify();
    }

    fn hear_refusal(&mut self, what: Refusal, cx: &mut Context<Self>) {
        match what {
            Refusal::Microphone(failure) | Refusal::Camera(failure) => {
                // It may be the same as before, and yet somebody has tried again.
                self.closed.microphone = None;
                self.closed.camera = false;
                // Otherwise the notice is enough.
                if failure == MediaFailure::Denied {
                    self.say(REFUSED, cx);
                }
            }
            Refusal::Screen(failure) => {
                self.problem = Some(words::devices::screen(failure).into());
            }
            Refusal::Device(kind, failure) => {
                self.switching = None;
                self.problem = Some(failed(kind, failure).into());
            }
        }
    }

    fn set_camera(&mut self, on: bool, cx: &mut Context<Self>) {
        self.problem = None;
        self.control.send(Command::SetCamera(on));
        cx.notify();
    }

    fn set_sharing(&mut self, on: bool, cx: &mut Context<Self>) {
        self.problem = None;
        self.control.send(match on {
            true => Command::Share,
            false => Command::StopSharing,
        });
        cx.notify();
    }

    fn right(&self) -> Right {
        Right {
            role: self.role(),
            access: self.state.recording_access,
        }
    }

    /// Whoever loses the right to the recordings loses the list, and it does not come back by itself.
    fn follow_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let right = self.right();
        if !right.is_given() {
            if self.panel() == Some(Panel::Records) {
                self.close_panel(window, cx);
            }
            for look in &mut self.looks {
                look.panel = look.panel.filter(|panel| *panel != Panel::Records);
            }
        }
        if let Some((files, _)) = &self.files {
            files.update(cx, |files, cx| files.set_right(right, window, cx));
        }
        self.ask_for_texts(cx);
    }

    /// To be called whenever another panel may be open than before.
    fn follow_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shows_files = self.panel() == Some(Panel::Records);
        if shows_files == self.files.is_some() {
            return;
        }
        self.files = shows_files.then(|| {
            let of = RecordingsOf {
                room: self.access.room.clone(),
                session: Some(self.access.session.clone()),
            };
            let (right, shared) = (self.right(), self.shared.clone());
            let scroll = self.panel_scroll.clone();
            let place = FilesPlace::Panel;
            let files = cx.new(|cx| Files::new(of, right, place, scroll, shared, window, cx));
            if let Some(recording) = self.reading.take() {
                files.update(cx, |files, cx| files.read(recording, window, cx));
            }
            let changes = cx.observe(&files, |_, _, cx| cx.notify());
            (files, changes)
        });
        self.ask_for_texts(cx);
    }

    /// Only the choice above the list needs to know that, and only the host has it.
    fn ask_for_texts(&mut self, cx: &mut Context<Self>) {
        if self.files.is_none() || !self.role().can_change_recording_access() {
            return;
        }
        let backend = self.shared.backend.clone();
        self.asking_for_texts.get_or_insert_with(|| {
            let answer = backend.meeting(self.access.room.clone());
            cx.spawn(async move |this, cx| {
                let answer = answer.await;
                let _ = this.update(cx, |this, cx| {
                    match answer {
                        Ok(meeting) => this.has_texts = meeting.texts,
                        // The next list asks again.
                        Err(_) => this.asking_for_texts = None,
                    }
                    cx.notify();
                });
            })
        });
    }

    /// Whether what was said in a recording stands in the panel, in place of the list.
    fn is_reading(&self, cx: &App) -> bool {
        let files = self.files.as_ref();
        files.is_some_and(|(files, _)| files.read(cx).reads().is_some())
    }

    /// Whether one of the dialogs about the transcripts is open.
    fn has_dialog_of_files(&self, cx: &App) -> bool {
        let files = self.files.as_ref();
        files.is_some_and(|(files, _)| files.read(cx).has_dialog(cx))
    }

    /// A recording that is played over the whole window.
    fn large_player(&self, cx: &App) -> Option<Entity<PlayerView>> {
        let (files, _) = self.files.as_ref()?;
        files.read(cx).large_player(cx).cloned()
    }

    fn choose_access(&mut self, access: RecordingAccess, cx: &mut Context<Self>) {
        self.problem = None;
        let change = MeetingChange::RecordingAccess(access);
        let answer = self.shared.backend.change(self.access.room.clone(), change);
        let answer = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(failure) = answer {
                    this.access_choice = None;
                    this.tell(&failure, cx);
                }
            });
        });
        self.access_choice = Some((access, answer));
        cx.notify();
    }

    fn ask(&mut self, request: RecordingRequest, cx: &mut Context<Self>) {
        self.problem = None;
        let answer = self.shared.backend.record(self.access.clone(), request);
        let answer = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    // The new state comes through the room, and `show` ends the waiting then. Until
                    // then the button would offer once more what has just been done.
                    Ok(state) if this.state.recording.as_ref() != Some(&state) => return,
                    Ok(_) => {}
                    Err(failure) => this.tell(&failure, cx),
                }
                this.asked = None;
                cx.notify();
            });
        });
        self.asked = Some(Asked {
            what: request,
            _answer: answer,
        });
        cx.notify();
    }

    fn asked(&self) -> Option<RecordingRequest> {
        self.asked.as_ref().map(|asked| asked.what)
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

    fn set_layout(&mut self, layout: Layout, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout == layout {
            return;
        }
        // Whoever comes back to this layout goes on where they were.
        let files = self.files.as_ref();
        let reading = files.and_then(|(files, _)| files.read(cx).reads().cloned());
        self.reading = reading.or(self.reading.take());
        self.layout = layout;
        if self.is_narrow {
            self.look_mut().panel = None;
        }
        self.scroll_panel();
        self.follow_panel(window, cx);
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
            self.show_panel(Panel::Notes, window, cx);
        }
        cx.notify();
    }

    /// With the list of the recordings, also where the panel has what was said in one of them.
    fn show_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        self.reading = None;
        if let Some((files, _)) = &self.files {
            files.update(cx, |files, cx| files.read_no_more(cx));
        }
        self.look_mut().panel = Some(panel);
        self.scroll_panel();
        self.follow_panel(window, cx);
        cx.notify();
    }

    /// Whoever opens it wants to go on in it, so the keyboard goes to its head. From there Tab leads into the rest.
    fn open_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(panel, window, cx);
        if !self.focus.panel.contains_focused(window, cx) {
            let head = match self.has_tabs(panel) {
                true => &self.focus.tabs[panel as usize],
                false => &self.focus.close_panel,
            };
            head.focus(window, cx);
        }
    }

    fn open_records(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.right().is_given() {
            self.open_panel(Panel::Records, window, cx);
        }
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
        self.reading = None;
        let Some(panel) = self.look_mut().panel.take() else {
            return;
        };
        if self.focus.panel.contains_focused(window, cx) {
            let opener = match panel {
                Panel::People | Panel::Records => &self.focus.people,
                Panel::Notes | Panel::Transcript => &self.focus.notes,
            };
            opener.focus(window, cx);
        }
        self.follow_panel(window, cx);
        cx.notify();
    }

    /// Whatever had the keyboard is gone. Without another place for it, Tab would begin at the first button again.
    fn go_on_from(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let after_notice = self.focus.after_notice.take();
        let next_notice = self.first_notice_button();
        if next_notice.is_none()
            && let Some(player) = self.large_player(cx)
        {
            // Nothing behind it can be used.
            player.update(cx, |player, cx| player.take_keyboard(window, cx));
            return cx.notify();
        }
        let next = match after_notice {
            Some(control) => next_notice.unwrap_or(control),
            None => match window.focus_lost_restore_target(cx) {
                Some(around) => around,
                None => self.focus.room.clone(),
            },
        };
        next.focus(window, cx);
        cx.notify();
    }

    fn toggle_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.panel() {
            Some(Panel::People) => self.close_panel(window, cx),
            _ => self.open_panel(Panel::People, window, cx),
        }
    }

    fn toggle_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.panel() {
            Some(Panel::Notes | Panel::Transcript) => self.close_panel(window, cx),
            _ => self.open_panel(Panel::Notes, window, cx),
        }
    }

    fn toggle_captions(&mut self, cx: &mut Context<Self>) {
        let look = self.look_mut();
        look.captions = !look.captions;
        cx.notify();
    }

    fn toggle_full_screen(&self, window: &mut Window) {
        (self.shared.outside.fill_screen)(!window.is_fullscreen(), window);
    }

    fn pin(&mut self, person: &ParticipantId, window: &mut Window, cx: &mut Context<Self>) {
        let is_large = self.layout == Layout::Stage && self.pinned.as_ref() == Some(person);
        self.pinned = (!is_large).then(|| person.clone());
        self.set_layout(
            if is_large {
                Layout::Grid
            } else {
                Layout::Stage
            },
            window,
            cx,
        );
        cx.notify();
    }

    /// Who is large on the stage, as long as nobody shares a screen.
    fn large(&self) -> Option<&Member> {
        let members = &self.state.members;
        let find = |id: &Option<ParticipantId>| {
            let id = id.as_ref()?;
            members.iter().find(|member| member.id == *id)
        };
        find(&self.pinned)
            .or_else(|| find(&self.speaker))
            .or_else(|| members.iter().find(|member| !member.is_self))
    }

    fn on_key(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Every window hears of the keys of the others.
        if window.window_handle().window_id() != self.window {
            return;
        }
        let asks = self
            .question
            .as_ref()
            .is_some_and(|input| input.focus_handle(cx).is_focused(window));
        let files = self.files.as_ref().map(|(files, _)| files.clone());
        let types = asks
            || files
                .as_ref()
                .is_some_and(|files| files.read(cx).types(window, cx));
        // Something else already did what the key is for: Escape closes an open menu first.
        if event.action.is_some()
            || event.keystroke.modifiers.modified()
            || self.over.is_some()
            || self.has_dialog_of_files(cx)
            || self.plays_large
        {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => {
                // One thing after the other: what is open in a transcript goes before the panel does.
                let is_done = files
                    .is_some_and(|files| files.update(cx, |files, cx| files.escape(window, cx)));
                if !is_done {
                    self.close_panel(window, cx);
                }
            }
            "1" if !types => self.set_layout(Layout::Grid, window, cx),
            "2" if !types => self.set_layout(Layout::Stage, window, cx),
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

/// Also while it begins or ends.
fn is_recorded(state: &CallState) -> bool {
    let recording = state.recording.as_ref();
    recording.is_some_and(RecordingState::is_active)
}

/// False too if we cannot read what the server says.
fn is_not_recorded(state: &CallState) -> bool {
    let recording = state.recording.as_ref();
    recording.is_some_and(|recording| !recording.is_active())
}

/// Whoever has none, or is not there, counts as a guest.
fn role_in(state: &CallState) -> Role {
    let ourselves = state.members.iter().find(|member| member.is_self);
    ourselves.map_or(Role::Guest, |member| member.role)
}

impl Render for RoomView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        self.look_for_notice(window);
        let large_player = self.large_player(cx);
        self.plays_large = large_player.is_some();
        let large_player = large_player.and_then(|player| {
            let above = self.render_urgent_notices(space, cx);
            player.update(cx, |player, cx| player.render_full(above, window, cx))
        });
        let files = self.files.as_ref().map(|(files, _)| files.clone());
        let over_files =
            files.and_then(|files| files.update(cx, |files, cx| files.render_over(window, cx)));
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
            .children(large_player)
            .children(over_files)
            .children(self.render_dialog(window, cx))
            .child(self.toast.clone())
    }
}
