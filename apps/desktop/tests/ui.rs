//! The UI in headless windows against a backend that only remembers what it was asked.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_desktop::api::{Failure, ServerClock};
use clowdermeet_desktop::backend::{
    Backend, Joined, LostCall, RecordingRequest, Reply, RoomAccess,
};
use clowdermeet_desktop::call::{
    Call, CallControl, CallState, Command, Connection, EndReason, Member, Microphone, Voice,
};
use clowdermeet_desktop::ui::lobby::{Lobby, Prefill};
use clowdermeet_desktop::ui::{Meeting, menu};
use clowdermeet_protocol::{
    ErrorCode, FailureReason, InviteInfo, InviteToken, ParticipantId, RecordingMode,
    RecordingState, Role, RoomId, SessionToken, UnixMillis,
};
use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use gpui_kit::component::input::InputState;
use gpui_kit::test::{TestInput, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, ElementInputHandler, Entity, EntityInputHandler as _,
    OwnedMenuItem, Pixels, Render, TestAppContext, Window, WindowOptions, px,
};
use tokio::sync::{mpsc, watch};

/// Five minutes ahead of this Mac.
const SERVER_CLOCK: ServerClock = ServerClock { ahead_ms: 300_000 };

struct FakeServer {
    role: Role,
    invite: RefCell<Result<InviteInfo, Failure>>,
    record: RefCell<Result<RecordingState, Failure>>,
    joined_as: RefCell<Vec<String>>,
    rejoined: RefCell<Vec<LostCall>>,
    session_is_over: Cell<bool>,
    recorded: RefCell<Vec<RecordingRequest>>,
    clock: ServerClock,
    call: watch::Sender<CallState>,
    commands: RefCell<Option<mpsc::UnboundedReceiver<Command>>>,
    said_goodbye: Rc<Cell<bool>>,
}

impl FakeServer {
    fn new(role: Role) -> Rc<Self> {
        let ourselves = Member {
            id: ParticipantId("us".into()),
            name: "花子".into(),
            role: Some(role),
            is_self: true,
            voice: Voice::Quiet,
            video: None,
        };
        let info = InviteInfo {
            room_title: "朝のラジオ".into(),
            role,
            recording_active: false,
        };
        Rc::new(Self {
            role,
            invite: RefCell::new(Ok(info)),
            record: RefCell::new(Ok(RecordingState::Starting)),
            joined_as: Default::default(),
            rejoined: Default::default(),
            session_is_over: Default::default(),
            recorded: Default::default(),
            clock: SERVER_CLOCK,
            call: watch::Sender::new(CallState {
                connection: Connection::Online,
                microphone: Microphone::On,
                members: vec![ourselves],
                recording: Some(RecordingState::Idle),
            }),
            commands: Default::default(),
            said_goodbye: Default::default(),
        })
    }

    fn set_recording(&self, recording: RecordingState) {
        self.call
            .send_modify(|call| call.recording = Some(recording));
    }

    fn end_call(&self, reason: EndReason) {
        self.call
            .send_modify(|call| call.connection = Connection::Ended(reason));
    }

    fn let_in(&self) -> Joined {
        let (control, commands) = CallControl::new();
        self.commands.replace(Some(commands));
        Joined {
            room_title: "朝のラジオ".into(),
            role: self.role,
            access: access(),
            clock: self.clock,
            call: Call {
                control,
                state: self.call.subscribe(),
            },
        }
    }

    fn next_command(&self) -> Option<Command> {
        self.commands.borrow_mut().as_mut()?.try_recv().ok()
    }
}

fn access() -> RoomAccess {
    RoomAccess {
        room: RoomId("room".into()),
        session: SessionToken("session".into()),
    }
}

impl Backend for FakeServer {
    fn invite(&self, _: InviteToken) -> Reply<InviteInfo> {
        std::future::ready(self.invite.borrow().clone()).boxed_local()
    }

    fn join(&self, _: InviteToken, display_name: String) -> Reply<Joined> {
        self.joined_as.borrow_mut().push(display_name);
        std::future::ready(Ok(self.let_in())).boxed_local()
    }

    fn rejoin(&self, lost: LostCall) -> Reply<Joined> {
        self.rejoined.borrow_mut().push(lost);
        let answer = match self.session_is_over.get() {
            true => Err(Failure::Refused(ErrorCode::Unauthorized)),
            false => Ok(self.let_in()),
        };
        std::future::ready(answer).boxed_local()
    }

    fn record(&self, _: RoomAccess, request: RecordingRequest) -> Reply<RecordingState> {
        self.recorded.borrow_mut().push(request);
        std::future::ready(self.record.borrow().clone()).boxed_local()
    }

    fn leave(&self) -> LocalBoxFuture<'static, ()> {
        let said_goodbye = self.said_goodbye.clone();
        async move { said_goodbye.set(true) }.boxed_local()
    }
}

fn open<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    cx.update(gpui_kit::init);
    let opening = cx.update(|cx| gpui_kit::open_window(WindowOptions::default(), cx, build));
    cx.run_until_parked();
    let opened = opening.now_or_never().expect("the window is open").unwrap();
    settle(cx);
    opened
}

/// Lets the question about the link go out and its answer come in.
fn settle(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
}

fn open_lobby(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
) -> (AnyWindowHandle, Entity<Lobby>) {
    let server = server.clone();
    open(cx, |window, cx| {
        let prefill = Prefill {
            link: Some("http://127.0.0.1:5183/join/abc".into()),
            ..Default::default()
        };
        cx.new(|cx| Lobby::new(server, prefill, window, cx))
    })
}

fn open_room(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
) -> (AnyWindowHandle, Entity<Meeting>) {
    let backend = server.clone();
    let opened = open(cx, |window, cx| {
        let prefill = Prefill {
            link: Some("abc".into()),
            name: Some("花子".into()),
            join_when_ready: true,
            ..Default::default()
        };
        cx.new(|cx| Meeting::new(backend, prefill, window, cx))
    });
    assert_eq!(*server.joined_as.borrow(), ["花子"]);
    opened
}

/// Speaks to an input the way gpui's macOS window does for the input method.
fn with_ime<R>(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    input: &Entity<InputState>,
    act: impl FnOnce(&mut TestInput, &mut App) -> R,
) -> R {
    let input = input.clone();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let bounds = input.read(cx).text_bounds().expect("the input was drawn");
        act(
            &mut TestInput::new(ElementInputHandler::new(bounds, input), window),
            cx,
        )
    })
    .unwrap()
}

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    cx.update_window(window, |_, window, cx| window.press(key, cx))
        .unwrap();
    cx.run_until_parked();
}

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn is_shown(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

/// What a screen reader says for it.
fn label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> Option<String> {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        Some(window.try_find(id)?.label()?.to_string())
    })
    .unwrap()
}

fn recording(mode: RecordingMode, video_started_at: Option<UnixMillis>) -> RecordingState {
    RecordingState::Recording {
        mode,
        started_at: UnixMillis(0),
        video_started_at,
        video_lost: false,
    }
}

fn text(cx: &mut TestAppContext, input: &Entity<InputState>) -> String {
    input.read_with(cx, |input, _| input.value().to_string())
}

#[gpui_kit::test]
fn a_japanese_name_is_composed_converted_and_committed(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, lobby) = open_lobby(cx, &server);
    click(cx, window, "name");
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());

    with_ime(cx, window, &name, |ime, cx| {
        for kana in ["k", "か", "かn", "かの", "かのは", "かのはな"] {
            ime.compose_text(
                None,
                kana,
                Some(kana.chars().count()..kana.chars().count()),
                cx,
            );
        }
        assert_eq!(ime.marked_text_range(cx), Some(0..4));
        // The space key converts. The first of two clauses is the active one.
        ime.compose_text(None, "彼の花", Some(0..2), cx);
        assert_eq!(ime.marked_text_range(cx), Some(0..3));
        assert_eq!(ime.selected_text_range(cx).unwrap().range, 0..2);
        // The arrow key goes to the second clause, and space picks another candidate for it.
        ime.compose_text(None, "彼の花", Some(2..3), cx);
        ime.compose_text(None, "彼の華", Some(2..3), cx);
        assert_eq!(ime.selected_text_range(cx).unwrap().range, 2..3);
        ime.commit_text("彼の華", cx);
        assert_eq!(ime.marked_text_range(cx), None);
    });
    assert_eq!(text(cx, &name), "彼の華");
    assert!(server.joined_as.borrow().is_empty());
}

#[gpui_kit::test]
fn cancelling_brings_the_old_text_back(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, lobby) = open_lobby(cx, &server);
    click(cx, window, "name");
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    with_ime(cx, window, &name, |ime, cx| {
        ime.commit_text("山田", cx);
        ime.compose_text(None, "はなこ", Some(3..3), cx);
        ime.compose_text(None, "花子", Some(0..2), cx);
        ime.compose_text(None, "", None, cx);
        assert_eq!(ime.marked_text_range(cx), None);
    });
    assert_eq!(text(cx, &name), "山田");
}

#[gpui_kit::test]
fn enter_joins_only_when_the_name_is_finished(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, lobby) = open_lobby(cx, &server);
    click(cx, window, "name");
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());

    with_ime(cx, window, &name, |ime, cx| {
        ime.compose_text(None, "花子", Some(0..2), cx);
    });
    // Normally the input method keeps this Enter to itself. This is one that it hands back.
    press(cx, window, "enter");
    assert!(server.joined_as.borrow().is_empty());

    with_ime(cx, window, &name, |ime, cx| ime.commit_text("花子", cx));
    assert!(server.joined_as.borrow().is_empty());
    press(cx, window, "enter");
    assert_eq!(*server.joined_as.borrow(), ["花子"]);
}

#[gpui_kit::test]
fn the_candidate_window_goes_below_the_clause(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, lobby) = open_lobby(cx, &server);
    click(cx, window, "name");
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    with_ime(cx, window, &name, |ime, cx| {
        ime.compose_text(None, "彼の花", Some(2..3), cx);
    });
    let (field, first, second): (_, [Pixels; 2], [Pixels; 2]) = cx
        .update_window(window, |_, window, cx| {
            let field = window.find("name").bounds();
            name.update(cx, |name, cx| {
                let text = name.text_bounds().unwrap();
                let mut place = |clause| {
                    let bounds = name.bounds_for_range(clause, text, window, cx).unwrap();
                    assert!(bounds.top() >= field.top() && bounds.bottom() <= field.bottom());
                    [bounds.left(), bounds.right()]
                };
                let (first, second) = (place(0..2), place(2..3));
                (field, first, second)
            })
        })
        .unwrap();
    assert!(first[0] >= field.left() && second[1] <= field.right());
    assert!(first[1] - first[0] > px(10.));
    assert!(second[0] >= first[1], "{first:?} {second:?}");
}

#[gpui_kit::test]
fn a_recording_that_starts_before_joining_is_announced(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _lobby) = open_lobby(cx, &server);
    assert!(!is_shown(cx, window, "recording-warning"));
    if let Ok(info) = &mut *server.invite.borrow_mut() {
        info.recording_active = true;
    }
    cx.executor().advance_clock(Duration::from_secs(5));
    assert!(is_shown(cx, window, "recording-warning"));
}

#[gpui_kit::test]
fn an_unknown_link_cannot_be_joined(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    *server.invite.borrow_mut() = Err(Failure::Refused(ErrorCode::NotFound));
    let (window, lobby) = open_lobby(cx, &server);
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    click(cx, window, "name");
    with_ime(cx, window, &name, |ime, cx| ime.commit_text("花子", cx));
    press(cx, window, "enter");
    click(cx, window, "join");
    assert!(server.joined_as.borrow().is_empty());
}

#[gpui_kit::test]
fn the_host_records_audio_adds_video_and_stops(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _meeting) = open_room(cx, &server);
    assert!(!is_shown(cx, window, "recording-notice"));

    click(cx, window, "record");
    press(cx, window, "down");
    press(cx, window, "enter");
    server.set_recording(recording(RecordingMode::Audio, None));
    assert!(is_shown(cx, window, "recording-notice"));
    assert!(!is_shown(cx, window, "record"));

    click(cx, window, "record-video");
    server.set_recording(recording(RecordingMode::Video, Some(UnixMillis(5))));
    assert!(!is_shown(cx, window, "record-video"));

    click(cx, window, "record-stop");
    server.set_recording(RecordingState::Idle);
    assert!(!is_shown(cx, window, "recording-notice"));
    assert!(is_shown(cx, window, "record"));
    assert_eq!(
        *server.recorded.borrow(),
        [
            RecordingRequest::Start(RecordingMode::Audio),
            RecordingRequest::Start(RecordingMode::Video),
            RecordingRequest::Stop,
        ]
    );
}

#[gpui_kit::test]
fn the_elapsed_time_does_not_depend_on_the_clock_of_this_mac(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    server.set_recording(RecordingState::Recording {
        mode: RecordingMode::Audio,
        started_at: UnixMillis(SERVER_CLOCK.now().0 - 7_000),
        video_started_at: None,
        video_lost: false,
    });
    let elapsed = label(cx, window, "elapsed").unwrap();
    assert!(["0:07", "0:08"].contains(&&*elapsed), "{elapsed}");
}

#[gpui_kit::test]
fn video_can_be_chosen_from_the_start(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "record");
    press(cx, window, "down");
    press(cx, window, "down");
    press(cx, window, "enter");
    assert_eq!(
        *server.recorded.borrow(),
        [RecordingRequest::Start(RecordingMode::Video)]
    );
}

#[gpui_kit::test]
fn a_guest_sees_the_notice_but_no_button(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    assert!(is_shown(cx, window, "mute"));
    assert!(!is_shown(cx, window, "record"));
    server.set_recording(recording(RecordingMode::Audio, None));
    assert!(is_shown(cx, window, "recording-notice"));
    assert!(!is_shown(cx, window, "record-stop"));
    assert!(!is_shown(cx, window, "record-video"));
}

#[gpui_kit::test]
fn a_refused_recording_can_be_tried_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    *server.record.borrow_mut() = Err(Failure::Refused(ErrorCode::Unavailable));
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "record");
    press(cx, window, "down");
    press(cx, window, "enter");
    assert_eq!(server.recorded.borrow().len(), 1);
    assert!(is_shown(cx, window, "record"));
    assert!(!is_shown(cx, window, "recording-notice"));
}

/// The server may answer before the files are written, and its answer may overtake the room.
#[gpui_kit::test]
fn a_stop_is_over_when_the_room_says_so(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    *server.record.borrow_mut() = Ok(RecordingState::Stopping);
    let (window, _meeting) = open_room(cx, &server);
    server.set_recording(recording(RecordingMode::Video, Some(UnixMillis(5))));
    assert!(is_shown(cx, window, "record-stop"));
    click(cx, window, "record-stop");
    for _ in 0..2 {
        assert!(is_shown(cx, window, "record-wait"));
        assert!(!is_shown(cx, window, "record-stop") && !is_shown(cx, window, "record"));
        server.set_recording(RecordingState::Stopping);
    }
    server.set_recording(RecordingState::Failed {
        reason: FailureReason::VideoLost,
    });
    assert!(is_shown(cx, window, "record"));
    let notice = label(cx, window, "recording-notice").unwrap();
    assert!(notice.contains("音声はすべて保存されています"), "{notice}");
}

#[gpui_kit::test]
fn everybody_is_told_that_video_was_lost_while_audio_goes_on(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    let mut state = recording(RecordingMode::Audio, None);
    server.set_recording(state.clone());
    let before = label(cx, window, "recording-notice").unwrap();
    if let RecordingState::Recording { video_lost, .. } = &mut state {
        *video_lost = true;
    }
    server.set_recording(state);
    let after = label(cx, window, "recording-notice").unwrap();
    assert!(!before.contains("失われた映像があります"), "{before}");
    assert!(after.contains("失われた映像があります"), "{after}");
}

#[gpui_kit::test]
fn a_microphone_that_macos_holds_back_is_explained(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    assert_eq!(label(cx, window, "microphone-notice"), None);
    for (microphone, explanation) in [
        (
            Microphone::Undecided,
            "許可するまで、あなたの声は届きません",
        ),
        (Microphone::Refused, "システム設定"),
    ] {
        server.call.send_modify(|call| call.microphone = microphone);
        let notice = label(cx, window, "microphone-notice").unwrap();
        assert!(notice.contains(explanation), "{notice}");
        assert!(!is_shown(cx, window, "mute"));
    }
    server
        .call
        .send_modify(|call| call.microphone = Microphone::On);
    assert_eq!(label(cx, window, "microphone-notice"), None);
    assert!(is_shown(cx, window, "mute"));
}

#[gpui_kit::test]
fn a_microphone_that_is_not_sent_is_explained_and_can_be_muted(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    for (muted, button) in [(false, "mute"), (true, "unmute")] {
        server
            .call
            .send_modify(|call| call.microphone = Microphone::Unsent { muted });
        let notice = label(cx, window, "microphone-notice").unwrap();
        assert!(
            notice.contains("あなたの声は誰にも届いていません"),
            "{notice}"
        );
        click(cx, window, button);
        assert_eq!(server.next_command(), Some(Command::SetMuted(!muted)));
    }
    server
        .call
        .send_modify(|call| call.microphone = Microphone::On);
    assert_eq!(label(cx, window, "microphone-notice"), None);
}

#[gpui_kit::test]
fn the_mute_button_follows_the_call(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "mute");
    assert_eq!(server.next_command(), Some(Command::SetMuted(true)));
    // Nothing changes on screen until the call says so.
    assert!(is_shown(cx, window, "mute"));
    server
        .call
        .send_modify(|call| call.microphone = Microphone::Muted);
    assert!(is_shown(cx, window, "unmute"));
    click(cx, window, "unmute");
    assert_eq!(server.next_command(), Some(Command::SetMuted(false)));
}

#[gpui_kit::test]
fn leaving_goes_back_to_the_lobby(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "leave");
    assert_eq!(server.next_command(), Some(Command::Leave));
    server.end_call(EndReason::WeLeft);
    assert!(is_shown(cx, window, "join"));
    assert!(!is_shown(cx, window, "leave"));

    // Link and name are still there, so one click brings us back.
    settle(cx);
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["花子", "花子"]);
}

#[gpui_kit::test]
fn whoever_lost_the_connection_comes_back_as_the_same_participant(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    for microphone in [Microphone::On, Microphone::Muted] {
        server.call.send_modify(|call| call.microphone = microphone);
        server.end_call(EndReason::ConnectionLost);
        assert!(!is_shown(cx, window, "leave"));
        settle(cx);
        server
            .call
            .send_modify(|call| call.connection = Connection::Online);
        click(cx, window, "join");
        assert!(is_shown(cx, window, "leave"));
    }
    let lost = |muted| LostCall {
        access: access(),
        muted,
    };
    assert_eq!(*server.rejoined.borrow(), [lost(false), lost(true)]);
    assert_eq!(*server.joined_as.borrow(), ["花子"]);
}

#[gpui_kit::test]
fn whoever_was_away_for_too_long_can_still_join_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    server.end_call(EndReason::ConnectionLost);
    cx.run_until_parked();
    settle(cx);
    server.session_is_over.set(true);
    click(cx, window, "join");
    assert_eq!(server.rejoined.borrow().len(), 1);
    click(cx, window, "join");
    assert_eq!(server.rejoined.borrow().len(), 1);
    assert_eq!(*server.joined_as.borrow(), ["花子", "花子"]);
}

#[gpui_kit::test]
fn another_name_makes_another_participant(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let backend = server.clone();
    let (window, lobby) = open(cx, |window, cx| {
        let prefill = Prefill {
            link: Some("abc".into()),
            lost: Some(LostCall {
                access: access(),
                muted: false,
            }),
            ..Default::default()
        };
        cx.new(|cx| Lobby::new(backend, prefill, window, cx))
    });
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    click(cx, window, "name");
    with_ime(cx, window, &name, |ime, cx| ime.commit_text("次郎", cx));
    click(cx, window, "join");
    assert!(server.rejoined.borrow().is_empty());
    assert_eq!(*server.joined_as.borrow(), ["次郎"]);
}

#[gpui_kit::test]
fn a_call_that_is_over_before_the_room_is_shown_leads_back_to_the_lobby(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.end_call(EndReason::ConnectionLost);
    let (window, _meeting) = open_room(cx, &server);
    assert!(is_shown(cx, window, "join"));
    assert!(!is_shown(cx, window, "leave"));
}

/// Nothing is opened here: the platform of the tests only writes down the address.
#[gpui_kit::test]
fn the_app_menu_leads_to_the_source(cx: &mut TestAppContext) {
    cx.update(menu::set_up);
    let menus = cx.update(|cx| cx.get_menus()).unwrap();
    let source = menus[0].items.iter().find_map(|item| match item {
        OwnedMenuItem::Action { name, action, .. } if name == "ソースコード" => Some(action),
        _ => None,
    });
    cx.update(|cx| cx.dispatch_action(&**source.expect("the menu has the item")));
    let opened = cx.opened_url();
    assert_eq!(
        opened.as_deref(),
        Some("https://github.com/hutmew/clowdermeet")
    );
}

#[gpui_kit::test]
fn closing_the_window_says_goodbye_before_the_app_quits(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, meeting) = open_room(cx, &server);
    let gone = meeting.downgrade();
    drop(meeting);
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(gone.upgrade().is_none());

    cx.update(|cx| cx.shutdown());
    assert!(server.said_goodbye.get());
}
