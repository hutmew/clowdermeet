//! The UI in headless windows against a backend that only remembers what it was asked.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_desktop::api::{Failure, ServerClock};
use clowdermeet_desktop::backend::{
    Backend, Joined, LostCall, RecordingRequest, Reply, RoomAccess,
};
use clowdermeet_desktop::call::{
    Call, CallControl, CallState, Command, Connection, EndReason, Member, Microphone, VideoFeed,
    Voice,
};
use clowdermeet_desktop::ui::assistant::{self, Ask, Assistant};
use clowdermeet_desktop::ui::captions::Words;
use clowdermeet_desktop::ui::lobby::{Lobby, Prefill};
use clowdermeet_desktop::ui::notes::{Notes, Todo};
use clowdermeet_desktop::ui::{Meeting, menu, theme};
use clowdermeet_protocol::{
    ErrorCode, FailureReason, InviteInfo, InviteToken, ParticipantId, RecordingMode,
    RecordingState, Role, RoomId, SessionToken, UnixMillis,
};
use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use gpui_kit::component::input::InputState;
use gpui_kit::test::{TestInput, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, ElementInputHandler, Entity, EntityInputHandler as _,
    OwnedMenuItem, Pixels, Render, Role as Aria, TestAppContext, Window, WindowOptions, px, size,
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

    /// Somebody else, who says nothing.
    fn let_in_another(&self, id: &str) {
        let member = Member {
            id: ParticipantId(id.into()),
            name: id.into(),
            role: Some(Role::Guest),
            is_self: false,
            voice: Voice::Quiet,
            video: None,
        };
        self.call.send_modify(|call| call.members.push(member));
    }

    /// Everybody else is quiet.
    fn let_speak(&self, id: &str) {
        self.call.send_modify(|call| {
            for member in &mut call.members {
                member.voice = match member.id.0 == id {
                    true => Voice::Speaking,
                    false => Voice::Quiet,
                };
            }
        });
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
    open_room_with(cx, server, None)
}

fn open_room_with(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    assistant: Option<Assistant>,
) -> (AnyWindowHandle, Entity<Meeting>) {
    let backend = server.clone();
    let opened = open(cx, |window, cx| {
        let prefill = Prefill {
            link: Some("abc".into()),
            name: Some("花子".into()),
            join_when_ready: true,
            assistant,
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

/// For buttons that stay pressed.
fn is_on(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).checked() == Some(true)
    })
    .unwrap()
}

fn has_focus(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).focused() == Some(true)
    })
    .unwrap()
}

/// Goes on from button to button, and says which one has the keyboard after each key.
fn walk(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &[&str]) -> Vec<String> {
    let mut reached = Vec::new();
    for key in keys {
        press(cx, window, key);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let has_keyboard = window.elements().into_iter().filter(|element| {
                matches!(element.role(), Some(Aria::Button | Aria::MenuItem))
                    && element.focused() == Some(true)
            });
            let ids: Vec<_> = has_keyboard
                .filter_map(|element| Some(element.path().last()?.to_string()))
                .collect();
            reached.push(ids.join(" "));
        })
        .unwrap();
    }
    reached
}

fn is_full_screen(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, _| window.is_fullscreen())
        .unwrap()
}

/// Whether this name is on the stage and not among the small pictures beside it.
fn is_large(cx: &mut TestAppContext, window: AnyWindowHandle, name: &'static str) -> bool {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("others").is_some(), "nobody is large");
        !window.find(name).path().contains(&"others".into())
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
    assert_eq!(
        label(cx, window, "invite-problem").as_deref(),
        Some("招待リンクが無効です。送信者に確認してください。")
    );
}

#[gpui_kit::test]
fn enter_with_an_unusable_link_says_what_to_check(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    *server.invite.borrow_mut() = Err(Failure::Refused(ErrorCode::NotFound));
    let (window, lobby) = open_lobby(cx, &server);
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    click(cx, window, "name");
    with_ime(cx, window, &name, |ime, cx| ime.commit_text("花子", cx));
    assert!(!is_shown(cx, window, "toast"));
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("招待リンクを確認してください")
    );
    cx.executor().advance_clock(theme::TOAST_TIME);
    assert!(!is_shown(cx, window, "toast"));
}

#[gpui_kit::test]
fn whoever_forgets_the_name_is_asked_for_it(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, lobby) = open_lobby(cx, &server);
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    click(cx, window, "join");
    assert!(is_shown(cx, window, "missing"));
    assert!(server.joined_as.borrow().is_empty());

    // The keyboard is already where the name goes.
    with_ime(cx, window, &name, |ime, cx| ime.commit_text("花子", cx));
    assert!(!is_shown(cx, window, "missing"));
    press(cx, window, "enter");
    assert_eq!(*server.joined_as.borrow(), ["花子"]);
}

#[gpui_kit::test]
fn the_keyboard_moves_a_low_lobby(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _lobby) = open_lobby(cx, &server);
    // The smallest window without its title bar.
    cx.simulate_window_resize(window, size(px(640.), px(448.)));
    click(cx, window, "name");
    let is_visible = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find("join").visible()
        })
        .unwrap()
    };
    assert!(!is_visible(cx));
    press(cx, window, "tab");
    assert!(has_focus(cx, window, "join"));
    assert!(is_visible(cx));
}

#[gpui_kit::test]
fn the_host_records_audio_adds_video_and_stops(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _meeting) = open_room(cx, &server);
    assert!(!is_shown(cx, window, "recording-notice"));

    click(cx, window, "record");
    click(cx, window, "record-audio");
    server.set_recording(recording(RecordingMode::Audio, None));
    assert!(is_shown(cx, window, "recording-notice"));
    assert!(!is_shown(cx, window, "record"));

    click(cx, window, "recording");
    click(cx, window, "record-video");
    server.set_recording(recording(RecordingMode::Video, Some(UnixMillis(5))));
    click(cx, window, "recording");
    assert!(is_shown(cx, window, "record-stop"));
    assert!(!is_shown(cx, window, "record-video"));

    click(cx, window, "record-stop");
    assert!(!is_shown(cx, window, "toast"));
    server.set_recording(RecordingState::Idle);
    assert!(!is_shown(cx, window, "recording-notice"));
    assert!(is_shown(cx, window, "record"));
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("録画を停止しました")
    );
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
    // The first line is chosen when the menu opens.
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
    assert_eq!(
        label(cx, window, "recording-notice").as_deref(),
        Some("音声のみを録音中")
    );
    // The button whose menu stops the recording.
    assert!(!is_shown(cx, window, "recording"));
}

#[gpui_kit::test]
fn a_refused_recording_can_be_tried_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    *server.record.borrow_mut() = Err(Failure::Refused(ErrorCode::Unavailable));
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "record");
    press(cx, window, "enter");
    assert_eq!(server.recorded.borrow().len(), 1);
    assert!(is_shown(cx, window, "record"));
    assert!(!is_shown(cx, window, "recording-notice"));
    let notice = label(cx, window, "request-notice").unwrap();
    assert!(notice.contains("応答していません"), "{notice}");
    click(cx, window, "close-request");
    assert!(!is_shown(cx, window, "request-notice"));
}

/// The server may answer before the files are written, and its answer may overtake the room.
#[gpui_kit::test]
fn a_stop_is_over_when_the_room_says_so(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    *server.record.borrow_mut() = Ok(RecordingState::Stopping);
    let (window, _meeting) = open_room(cx, &server);
    server.set_recording(recording(RecordingMode::Video, Some(UnixMillis(5))));
    assert!(is_shown(cx, window, "recording"));
    click(cx, window, "recording");
    click(cx, window, "record-stop");
    for _ in 0..2 {
        assert!(is_shown(cx, window, "record-wait"));
        assert!(!is_shown(cx, window, "recording") && !is_shown(cx, window, "record"));
        server.set_recording(RecordingState::Stopping);
    }
    server.set_recording(RecordingState::Failed {
        reason: FailureReason::VideoLost,
    });
    assert!(is_shown(cx, window, "record"));
    let notice = label(cx, window, "recording-notice").unwrap();
    assert!(notice.contains("音声はすべて保存されています"), "{notice}");
    assert!(!is_shown(cx, window, "toast"));
}

#[gpui_kit::test]
fn everybody_is_told_that_video_was_lost_while_audio_goes_on(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    let mut state = recording(RecordingMode::Audio, None);
    server.set_recording(state.clone());
    assert!(!is_shown(cx, window, "video-lost"));
    if let RecordingState::Recording { video_lost, .. } = &mut state {
        *video_lost = true;
    }
    server.set_recording(state);
    let notice = label(cx, window, "video-lost").unwrap();
    assert!(notice.contains("失われた映像があります"), "{notice}");
    assert!(is_shown(cx, window, "recording-notice"));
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
        (Microphone::Refused, "設定でマイクを許可してください"),
    ] {
        server.call.send_modify(|call| call.microphone = microphone);
        let notice = label(cx, window, "microphone-notice").unwrap();
        assert!(notice.contains(explanation), "{notice}");
        assert!(!is_shown(cx, window, "mute"));
        // The next explanation is new, so it is shown although this one was closed.
        click(cx, window, "close-microphone");
        assert!(!is_shown(cx, window, "microphone-notice"));
        click(cx, window, "no-microphone");
        assert_eq!(
            label(cx, window, "toast").as_deref(),
            Some("機器へのアクセスが許可されていません")
        );
        assert_eq!(server.next_command(), None);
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
        // Nobody can close it: it is what they have to know.
        assert!(!is_shown(cx, window, "close-microphone"));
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
fn whoever_is_alone_waits_for_the_others(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _meeting) = open_room(cx, &server);
    assert!(is_shown(cx, window, "waiting"));
    server.let_in_another("次郎");
    assert!(!is_shown(cx, window, "waiting"));
    assert!(is_shown(cx, window, "name-次郎"));
    assert!(is_shown(cx, window, "name-us"));
}

#[gpui_kit::test]
fn the_layout_changes_by_button_by_key_and_from_the_menu(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("次郎");
    let (window, _meeting) = open_room(cx, &server);
    let assert_stage = |cx: &mut TestAppContext, stage: bool| {
        assert_eq!(is_on(cx, window, "stage"), stage);
        assert_eq!(is_on(cx, window, "grid"), !stage);
        assert_eq!(is_shown(cx, window, "others"), stage);
    };
    assert_stage(cx, false);
    click(cx, window, "stage");
    assert_stage(cx, true);
    click(cx, window, "grid");
    assert_stage(cx, false);
    press(cx, window, "2");
    assert_stage(cx, true);
    press(cx, window, "1");
    assert_stage(cx, false);
    click(cx, window, "more");
    click(cx, window, "more-layout");
    let checked = cx.update_window(window, |_, window, _| {
        let lines = window.find_all_by_role(Aria::MenuItemRadio);
        lines.iter().map(|line| line.checked()).collect::<Vec<_>>()
    });
    assert_eq!(checked.unwrap(), [Some(true), Some(false)]);
    click(cx, window, "choose-stage");
    assert_stage(cx, true);
    assert!(!is_shown(cx, window, "choose-stage"));
}

#[gpui_kit::test]
fn whoever_speaks_is_large_unless_somebody_is_pinned(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("次郎");
    server.let_in_another("三郎");
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "stage");
    assert!(is_large(cx, window, "name-次郎"));
    server.let_speak("三郎");
    assert!(is_large(cx, window, "name-三郎"));
    // Whoever spoke last stays there, and our own voice changes nothing.
    server.let_speak("us");
    assert!(is_large(cx, window, "name-三郎"));

    click(cx, window, "grid");
    click(cx, window, "pin-次郎");
    assert!(is_on(cx, window, "stage"));
    server.let_speak("三郎");
    assert!(is_large(cx, window, "name-次郎"));
    assert_eq!(label(cx, window, "pin-次郎").as_deref(), Some("固定を解除"));
    click(cx, window, "pin-次郎");
    assert!(is_on(cx, window, "grid"));
    click(cx, window, "stage");
    assert!(is_large(cx, window, "name-三郎"));
}

#[gpui_kit::test]
fn a_shared_screen_is_large_and_says_whose_it_is(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("次郎");
    server.let_in_another("三郎");
    let (window, _meeting) = open_room(cx, &server);
    server.let_speak("次郎");
    click(cx, window, "stage");
    assert!(is_large(cx, window, "name-次郎"));
    let show = |is_screen: bool| {
        server.call.send_modify(|call| {
            call.members[2].video = Some(VideoFeed {
                track: format!("track {is_screen}"),
                is_screen,
                pictures: watch::channel(None).1,
                meter: Default::default(),
            });
        });
    };
    show(true);
    assert!(is_large(cx, window, "name-三郎"));
    assert_eq!(
        label(cx, window, "name-三郎").as_deref(),
        Some("三郎 の画面　マイクオン")
    );
    show(false);
    assert!(is_large(cx, window, "name-次郎"));
    assert_eq!(
        label(cx, window, "name-三郎").as_deref(),
        Some("三郎　マイクオン")
    );
}

#[gpui_kit::test]
fn a_pinned_person_who_leaves_makes_room_for_the_others(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("次郎");
    server.let_in_another("三郎");
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "pin-三郎");
    assert!(is_large(cx, window, "name-三郎"));
    server.call.send_modify(|call| {
        call.members.pop();
    });
    assert!(is_large(cx, window, "name-次郎"));
}

/// The input in which Enter was pressed is gone by then.
#[gpui_kit::test]
fn the_keyboard_reaches_the_controls_right_after_joining(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    for back in [false, true] {
        let backend = server.clone();
        let (window, _meeting) = open(cx, |window, cx| {
            let prefill = Prefill {
                link: Some("abc".into()),
                name: Some("花子".into()),
                ..Default::default()
            };
            cx.new(|cx| Meeting::new(backend, prefill, window, cx))
        });
        press(cx, window, "enter");
        assert!(is_shown(cx, window, "leave"));
        match back {
            false => assert_eq!(walk(cx, window, &["tab", "tab"]), ["record", "grid"]),
            true => assert_eq!(walk(cx, window, &["shift-tab"]), ["leave"]),
        }
    }
}

#[gpui_kit::test]
fn the_keyboard_goes_on_when_what_had_it_is_gone(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _meeting) = open_room(cx, &server);
    server
        .call
        .send_modify(|call| call.connection = Connection::Reconnecting);
    assert!(is_shown(cx, window, "connection-notice"));
    click(cx, window, "grid");
    let to_close = walk(cx, window, &["tab", "tab", "tab"]);
    assert_eq!(to_close, ["stage", "full-screen", "close-connection"]);
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "connection-notice"));
    assert_eq!(walk(cx, window, &["tab"]), ["record"]);
}

#[gpui_kit::test]
fn the_list_of_people_says_who_is_who(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.let_in_another("次郎");
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "people");
    let lines = cx.update_window(window, |_, window, _| {
        assert_eq!(window.find_all_by_role(Aria::List).len(), 1);
        let lines = window.find_all_by_role(Aria::ListItem);
        let names = lines.iter().map(|line| line.label().unwrap().to_owned());
        names.collect::<Vec<_>>()
    });
    assert_eq!(
        lines.unwrap(),
        [
            "花子（あなた）　ホスト　マイクオン",
            "次郎　ゲスト　マイクオン"
        ]
    );
}

#[gpui_kit::test]
fn the_list_of_people_opens_and_closes(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("次郎");
    let (window, _meeting) = open_room(cx, &server);
    assert!(!is_shown(cx, window, "panel"));
    click(cx, window, "people");
    assert!(is_on(cx, window, "people"));
    assert_eq!(
        label(cx, window, "people-heading").as_deref(),
        Some("参加者　2人")
    );
    // The button that was used goes away, so the keyboard goes back to the one that opened the list.
    click(cx, window, "close-panel");
    assert!(!is_shown(cx, window, "panel"));
    assert!(has_focus(cx, window, "people"));
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "panel"));
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "panel"));
}

#[gpui_kit::test]
fn escape_closes_a_menu_before_the_list(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "people");
    click(cx, window, "more");
    assert!(is_shown(cx, window, "more-layout"));
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "more-layout"));
    assert!(is_shown(cx, window, "panel"));
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "panel"));
}

/// Otherwise it would cover the pictures while the keyboard is somewhere behind it.
#[gpui_kit::test]
fn the_keyboard_stays_in_an_open_menu(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "record");
    assert!(has_focus(cx, window, "record-audio"));
    assert_eq!(
        walk(cx, window, &["tab", "tab", "shift-tab", "down", "up"]),
        [
            "record-both",
            "record-audio",
            "record-both",
            "record-audio",
            "record-both"
        ]
    );
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "record-audio"));
    assert_eq!(walk(cx, window, &["tab"]), ["grid"]);
}

/// There the list would cover the pictures.
#[gpui_kit::test]
fn a_window_that_becomes_narrow_closes_the_list(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    cx.simulate_window_resize(window, size(px(1200.), px(800.)));
    click(cx, window, "people");
    cx.simulate_window_resize(window, size(px(700.), px(600.)));
    assert!(!is_shown(cx, window, "panel"));
    click(cx, window, "people");
    assert!(is_shown(cx, window, "panel"));
}

#[gpui_kit::test]
fn the_time_in_the_call_is_shown(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    let before = label(cx, window, "call-time").unwrap();
    assert!(["0:00", "0:01"].contains(&&*before), "{before}");
    cx.executor().advance_clock(Duration::from_secs(65));
    let after = label(cx, window, "call-time").unwrap();
    assert!(["1:05", "1:06"].contains(&&*after), "{after}");
}

#[gpui_kit::test]
fn the_window_can_fill_the_screen(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    assert!(!is_full_screen(cx, window));
    click(cx, window, "full-screen");
    assert!(is_full_screen(cx, window));
    click(cx, window, "more");
    click(cx, window, "more-full-screen");
    assert!(!is_full_screen(cx, window));
}

#[gpui_kit::test]
fn a_connection_that_is_lost_again_is_announced_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    let set = |connection| {
        server.call.send_modify(|call| call.connection = connection);
    };
    for _ in 0..2 {
        set(Connection::Reconnecting);
        assert_eq!(
            label(cx, window, "connection-notice").as_deref(),
            Some("接続が不安定です。再接続しています。")
        );
        click(cx, window, "close-connection");
        assert!(!is_shown(cx, window, "connection-notice"));
        set(Connection::Online);
        assert!(!is_shown(cx, window, "connection-notice"));
    }
}

/// The product has none yet, so nothing may look as if it had.
#[gpui_kit::test]
fn without_an_ai_participant_nothing_hints_at_one(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.let_in_another("次郎");
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "people");
    click(cx, window, "more");
    assert!(is_shown(cx, window, "more-layout"));
    for id in [
        "assistant",
        "notes",
        "captions",
        "more-captions",
        "notes-tab",
        "question",
    ] {
        assert!(!is_shown(cx, window, id), "{id}");
    }
}

#[gpui_kit::test]
fn an_ai_participant_that_is_passed_in_hears_what_people_want(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.let_in_another("次郎");
    let asked = Rc::new(RefCell::new(Vec::new()));
    let notes = Notes {
        tasks: vec![Todo {
            text: "日程を決める".into(),
            who: "次郎".into(),
            is_done: false,
        }],
        ..Default::default()
    };
    let assistant = Assistant {
        name: "ナギ".into(),
        plan: Default::default(),
        voice: assistant::Voice::Hand {
            about: "日程について".into(),
        },
        notes,
        transcript: Vec::new(),
        words: Some(Words {
            name: "次郎".into(),
            text: "始めましょう。".into(),
            is_assistant: false,
        }),
        on_ask: Rc::new({
            let asked = asked.clone();
            move |ask, _, _| asked.borrow_mut().push(ask)
        }),
    };
    let (window, _meeting) = open_room_with(cx, &server, Some(assistant));
    assert!(is_shown(cx, window, "assistant") && is_shown(cx, window, "notes-tab"));
    click(cx, window, "assistant-speak");
    click(cx, window, "assistant-not-now");
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("今回は発言を見送りました")
    );
    // Digits belong to the question while somebody writes one.
    click(cx, window, "question");
    cx.update_window(window, |_, window, cx| window.input("2案の違いは？", cx))
        .unwrap();
    assert!(is_on(cx, window, "grid"));
    press(cx, window, "enter");
    assert_eq!(
        *asked.borrow(),
        [Ask::Speak, Ask::NotNow, Ask::Answer("2案の違いは？".into())]
    );
    click(cx, window, "close-panel");
    assert!(has_focus(cx, window, "notes"));
    click(cx, window, "notes");
    click(cx, window, "question");
    cx.simulate_window_resize(window, size(px(700.), px(600.)));
    assert!(!is_shown(cx, window, "question"));
    assert!(has_focus(cx, window, "notes"));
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
    assert_eq!(
        label(cx, window, "ending").as_deref(),
        Some("ミーティングから退出しました。")
    );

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
