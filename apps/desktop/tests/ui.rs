//! The UI in headless windows against a backend that only remembers what it was asked.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{Backend as _, LostCall, MeetingChange, RecordingRequest};
use clowdermeet_desktop::call::{CallError, Command, Connection, EndReason, Microphone, VideoFeed};
use clowdermeet_desktop::ui::account::{InMemory, KeptLogin, Login};
use clowdermeet_desktop::ui::assistant::{self, Ask, Assistant};
use clowdermeet_desktop::ui::captions::Words;
use clowdermeet_desktop::ui::create::Create;
use clowdermeet_desktop::ui::lobby::{Lobby, Prefill};
use clowdermeet_desktop::ui::notes::{Notes, Todo};
use clowdermeet_desktop::ui::outside::Outside;
use clowdermeet_desktop::ui::{AppView, frame, home, menu, room, theme, words};
use clowdermeet_protocol::{
    AccountId, CreateRoomRequest, EntryAnswer, EntryDecision, EntryRequestId, ErrorCode,
    FailureReason, GuestEntry, InvitedAccount, InvitedPerson, LoginToken, ParticipantId,
    RecordingAccess, RecordingMode, RecordingState, RemovalRequest, RequestToken, Role, RoomId,
    UnixMillis,
};
use futures_util::FutureExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::test::{TestInput, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, ClipboardItem, ElementInputHandler, Entity,
    EntityInputHandler as _, OwnedMenuItem, Pixels, Render, Role as Aria, ScrollDelta,
    TestAppContext, Window, WindowOptions, point, px, size,
};
use tokio::sync::watch;

mod support;
use support::fake::{
    FakeServer, LOGIN, Question, SERVER_CLOCK, access, link, meeting, person, token_in,
};
use support::rules::Seat;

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
            link: Some(link("room")),
            ..Default::default()
        };
        let login = nobody(&server, cx);
        cx.new(|cx| Lobby::new(server, prefill, login, window, cx))
    })
}

/// Nobody has logged in on this Mac.
fn nobody(server: &Rc<FakeServer>, cx: &mut App) -> Entity<Login> {
    let backend = server.clone();
    cx.new(|cx| Login::new(backend, Outside::in_background(), cx))
}

fn open_room(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
) -> (AnyWindowHandle, Entity<AppView>) {
    open_room_with(cx, server, None)
}

fn open_room_with(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    assistant: Option<Assistant>,
) -> (AnyWindowHandle, Entity<AppView>) {
    let backend = server.clone();
    let opened = open(cx, |window, cx| {
        let prefill = Prefill {
            link: Some(link("room")),
            name: Some("参加者E".into()),
            join_when_ready: true,
            assistant,
            ..Default::default()
        };
        cx.new(|cx| AppView::new(backend, Outside::in_background(), prefill, window, cx))
    });
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
    opened
}

/// What the app does outside of its window. None of it reaches this Mac.
struct Mac {
    outside: Outside,
    /// Shown in the browser.
    pages: Rc<RefCell<Vec<String>>>,
    copied: Rc<RefCell<Vec<String>>>,
    times_in_front: Rc<Cell<usize>>,
    /// Each number that was shown in the Dock.
    dock: Rc<RefCell<Vec<usize>>>,
}

impl Mac {
    fn new() -> Self {
        let pages = Rc::new(RefCell::new(Vec::new()));
        let copied = Rc::new(RefCell::new(Vec::new()));
        let times_in_front = Rc::new(Cell::new(0));
        let dock = Rc::new(RefCell::new(Vec::new()));
        let outside = Outside {
            logins: Rc::new(InMemory::default()),
            browse: Rc::new({
                let pages = pages.clone();
                move |_, page, _| pages.borrow_mut().push(page.to_string())
            }),
            copy: Rc::new({
                let copied = copied.clone();
                move |link, _| copied.borrow_mut().push(link)
            }),
            come_to_front: Rc::new({
                let times = times_in_front.clone();
                move |_| times.set(times.get() + 1)
            }),
            show_requests: Rc::new({
                let dock = dock.clone();
                move |count| dock.borrow_mut().push(count)
            }),
        };
        Self {
            outside,
            pages,
            copied,
            times_in_front,
            dock,
        }
    }

    /// 参加者A has logged in the last time.
    fn with_login(cx: &mut TestAppContext) -> Self {
        let mac = Self::new();
        let login = KeptLogin {
            token: LoginToken(LOGIN.into()),
            name: "参加者A".into(),
        };
        cx.update(|cx| mac.outside.logins.write(&login, cx))
            .detach();
        mac
    }

    fn keeps_a_login(&self, cx: &mut TestAppContext) -> bool {
        let reading = cx.update(|cx| self.outside.logins.read(cx));
        reading.now_or_never().unwrap().unwrap().is_some()
    }
}

fn open_app(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    mac: &Mac,
    prefill: Prefill,
) -> AnyWindowHandle {
    let (backend, outside) = (server.clone(), mac.outside.clone());
    let (window, _app) = open(cx, |window, cx| {
        cx.new(|cx| AppView::new(backend, outside, prefill, window, cx))
    });
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    window
}

fn open_home(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let mac = Mac::with_login(cx);
    let window = open_app(cx, server, &mac, Prefill::default());
    assert!(is_shown(cx, window, "home-page"));
    (window, mac)
}

fn with_link() -> Prefill {
    Prefill {
        link: Some(link("room")),
        ..Default::default()
    }
}

/// 参加者A in the call, with a login.
fn open_call(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let mac = Mac::with_login(cx);
    let prefill = Prefill {
        join_when_ready: true,
        ..with_link()
    };
    let window = open_app(cx, server, &mac, prefill);
    assert!(is_shown(cx, window, "leave"));
    (window, mac)
}

/// 参加者E has the link and no account, and the host wants to be asked.
fn open_for_asking(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> AnyWindowHandle {
    server.set_guest_entry(GuestEntry::Ask);
    let prefill = Prefill {
        name: Some("参加者E".into()),
        ..with_link()
    };
    open_app(cx, server, &Mac::new(), prefill)
}

fn wait(cx: &mut TestAppContext, seconds: u64) {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
}

/// Into whatever has the keyboard.
fn type_text(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    cx.update_window(window, |_, window, cx| window.input(text, cx))
        .unwrap();
    cx.run_until_parked();
}

fn is_visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).visible()
    })
    .unwrap()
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

/// Otherwise the tests here would say little about the app in front of the real one.
#[test]
fn the_fake_server_has_the_rules_of_the_real_one() {
    for (role, is_logged_in) in [
        (Role::Guest, false),
        (Role::Guest, true),
        (Role::Invited, true),
        (Role::CoHost, true),
        (Role::Host, true),
    ] {
        let server = FakeServer::new(role);
        server.is_logged_in.set(is_logged_in);
        server.set_guest_entry(GuestEntry::Ask);
        let host = if role == Role::Host { "us" } else { "host" };
        if role != Role::Host {
            server.let_in_somebody(host, Role::Host);
        }
        let seat = Seat {
            backend: &*server,
            role,
            access: access(),
            invite: token_in(&link("room")),
            host: ParticipantId(host.into()),
        };
        let asking = seat.follows_the_rules();
        asking.now_or_never().expect("it answers at once");
    }

    // Whoever was taken out has no session any more, until they come in anew.
    let server = FakeServer::new(Role::Guest);
    let lost = LostCall {
        access: access(),
        muted: false,
    };
    let come_back = || {
        let back = server.rejoin(lost.clone(), false).now_or_never().unwrap();
        let role = server.identify(access()).now_or_never().unwrap();
        (back.map(|_| ()).map_err(|not| not.failure), role)
    };
    assert_eq!(come_back(), (Ok(()), Ok(Role::Guest)));
    server.end_call(EndReason::Removed);
    let ended = || Failure::Refused(ErrorCode::Unauthorized);
    assert_eq!(come_back(), (Err(ended()), Err(ended())));
    let invite = token_in(&link("room"));
    let joining = server.join(invite, "参加者E".into(), None, false);
    assert!(joining.now_or_never().unwrap().is_ok());
    assert_eq!(come_back(), (Ok(()), Ok(Role::Guest)));
}

#[gpui_kit::test]
fn a_japanese_name_is_composed_converted_and_committed(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, lobby) = open_lobby(cx, &server);
    click(cx, window, "name");
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());

    with_ime(cx, window, &name, |ime, cx| {
        for kana in ["s", "さ", "さn", "さん", "さんか", "さんかしゃ"] {
            ime.compose_text(
                None,
                kana,
                Some(kana.chars().count()..kana.chars().count()),
                cx,
            );
        }
        assert_eq!(ime.marked_text_range(cx), Some(0..5));
        // The space key converts. The first of two clauses is the active one.
        ime.compose_text(None, "参加社", Some(0..2), cx);
        assert_eq!(ime.marked_text_range(cx), Some(0..3));
        assert_eq!(ime.selected_text_range(cx).unwrap().range, 0..2);
        // The arrow key goes to the second clause, and space picks another candidate for it.
        ime.compose_text(None, "参加社", Some(2..3), cx);
        ime.compose_text(None, "参加者", Some(2..3), cx);
        assert_eq!(ime.selected_text_range(cx).unwrap().range, 2..3);
        ime.commit_text("参加者", cx);
        assert_eq!(ime.marked_text_range(cx), None);
    });
    assert_eq!(text(cx, &name), "参加者");
    assert!(server.joined_as.borrow().is_empty());
}

#[gpui_kit::test]
fn cancelling_brings_the_old_text_back(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, lobby) = open_lobby(cx, &server);
    click(cx, window, "name");
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    with_ime(cx, window, &name, |ime, cx| {
        ime.commit_text("参加者A", cx);
        ime.compose_text(None, "さんかしゃ", Some(5..5), cx);
        ime.compose_text(None, "参加者", Some(0..3), cx);
        ime.compose_text(None, "", None, cx);
        assert_eq!(ime.marked_text_range(cx), None);
    });
    assert_eq!(text(cx, &name), "参加者A");
}

#[gpui_kit::test]
fn enter_joins_only_when_the_name_is_finished(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, lobby) = open_lobby(cx, &server);
    click(cx, window, "name");
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());

    with_ime(cx, window, &name, |ime, cx| {
        ime.compose_text(None, "参加者E", Some(0..4), cx);
    });
    // Normally the input method keeps this Enter to itself. This is one that it hands back.
    press(cx, window, "enter");
    assert!(server.joined_as.borrow().is_empty());

    with_ime(cx, window, &name, |ime, cx| ime.commit_text("参加者E", cx));
    assert!(server.joined_as.borrow().is_empty());
    press(cx, window, "enter");
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

/// It would refuse them, and nobody could tell why.
#[gpui_kit::test]
fn no_name_is_longer_than_the_server_takes(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let prefill = Prefill {
        name: Some("あ".repeat(70)),
        ..with_link()
    };
    let backend = server.clone();
    let (window, lobby) = open(cx, |window, cx| {
        let login = nobody(&backend, cx);
        cx.new(|cx| Lobby::new(backend, prefill, login, window, cx))
    });
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    let filled = |number| "あ".repeat(number);
    assert_eq!(text(cx, &name), filled(64));

    click(cx, window, "name");
    press(cx, window, "end");
    press(cx, window, "backspace");
    type_text(cx, window, "A");
    type_text(cx, window, "B");
    assert_eq!(text(cx, &name), filled(63) + "A");

    // The end of what was pasted goes, and not what stood there before. The keyboard stays between them.
    press(cx, window, "home");
    for _ in 0..3 {
        press(cx, window, "delete");
    }
    cx.write_to_clipboard(ClipboardItem::new_string("12345".into()));
    press(cx, window, "cmd-v");
    assert_eq!(text(cx, &name), format!("123{}A", filled(60)));
    press(cx, window, "backspace");
    type_text(cx, window, "4");
    assert_eq!(text(cx, &name), format!("124{}A", filled(60)));

    // What is not finished yet may be longer, because it can become shorter.
    with_ime(cx, window, &name, |ime, cx| {
        ime.compose_text(None, "さんかしゃ", Some(5..5), cx);
    });
    assert_eq!(text(cx, &name).chars().count(), 69);
    with_ime(cx, window, &name, |ime, cx| ime.commit_text("参加者", cx));
    assert_eq!(text(cx, &name), format!("124{}A", filled(60)));
    press(cx, window, "enter");
    assert_eq!(*server.joined_as.borrow(), [text(cx, &name)]);
    assert!(!is_shown(cx, window, "join-problem"));
}

#[gpui_kit::test]
fn the_candidate_window_goes_below_the_clause(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, lobby) = open_lobby(cx, &server);
    click(cx, window, "name");
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    with_ime(cx, window, &name, |ime, cx| {
        ime.compose_text(None, "参加者", Some(2..3), cx);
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
    server.set_recording(recording(RecordingMode::Audio, None));
    cx.executor().advance_clock(Duration::from_secs(5));
    assert!(is_shown(cx, window, "recording-warning"));
}

#[gpui_kit::test]
fn an_unknown_link_cannot_be_joined(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.fails(Question::Invite, Failure::Refused(ErrorCode::NotFound));
    let (window, lobby) = open_lobby(cx, &server);
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    click(cx, window, "name");
    with_ime(cx, window, &name, |ime, cx| ime.commit_text("参加者E", cx));
    press(cx, window, "enter");
    click(cx, window, "join");
    assert!(server.joined_as.borrow().is_empty());
    assert_eq!(
        label(cx, window, "invite-problem").as_deref(),
        Some(
            "この招待リンクは使えません。リンクが新しくなったか、途中で切れている可能性があります。送ってくれた人に確認してください。"
        )
    );
}

/// That shows without the server, and is told in the same words.
#[gpui_kit::test]
fn a_link_that_was_broken_off_cannot_be_joined(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let whole = link("room");
    let prefill = Prefill {
        link: Some(whole[..whole.len() - 1].into()),
        name: Some("参加者E".into()),
        join_when_ready: true,
        ..Default::default()
    };
    let window = open_app(cx, &server, &Mac::new(), prefill);
    settle(cx);
    assert_eq!(server.times(Question::Invite), 0);
    assert_eq!(
        label(cx, window, "invite-problem").as_deref(),
        Some(
            "この招待リンクは使えません。リンクが新しくなったか、途中で切れている可能性があります。送ってくれた人に確認してください。"
        )
    );
    // Whoever repairs it presses the button themselves.
    click(cx, window, "link");
    press(cx, window, "cmd-a");
    type_text(cx, window, &whole);
    settle(cx);
    assert!(!is_shown(cx, window, "invite-problem"));
    assert!(server.joined_as.borrow().is_empty());
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

#[gpui_kit::test]
fn enter_with_an_unusable_link_says_what_to_check(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.fails(Question::Invite, Failure::Refused(ErrorCode::NotFound));
    let (window, lobby) = open_lobby(cx, &server);
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    click(cx, window, "name");
    with_ime(cx, window, &name, |ime, cx| ime.commit_text("参加者E", cx));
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
    with_ime(cx, window, &name, |ime, cx| ime.commit_text("参加者E", cx));
    assert!(!is_shown(cx, window, "missing"));
    press(cx, window, "enter");
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

#[gpui_kit::test]
fn the_keyboard_moves_a_low_lobby(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _lobby) = open_lobby(cx, &server);
    // The smallest window without its title bar.
    cx.simulate_window_resize(window, size(px(640.), px(448.)));
    click(cx, window, "name");
    assert!(!is_visible(cx, window, "join"));
    press(cx, window, "tab");
    assert!(has_focus(cx, window, "join"));
    assert!(is_visible(cx, window, "join"));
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
    server.let_in_another("参加者B");
    assert!(!is_shown(cx, window, "waiting"));
    assert!(is_shown(cx, window, "name-参加者B"));
    assert!(is_shown(cx, window, "name-us"));
}

#[gpui_kit::test]
fn the_layout_changes_by_button_by_key_and_from_the_menu(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("参加者B");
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
    server.let_in_another("参加者B");
    server.let_in_another("参加者C");
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "stage");
    assert!(is_large(cx, window, "name-参加者B"));
    server.let_speak("参加者C");
    assert!(is_large(cx, window, "name-参加者C"));
    // Whoever spoke last stays there, and our own voice changes nothing.
    server.let_speak("us");
    assert!(is_large(cx, window, "name-参加者C"));

    click(cx, window, "grid");
    click(cx, window, "pin-参加者B");
    assert!(is_on(cx, window, "stage"));
    server.let_speak("参加者C");
    assert!(is_large(cx, window, "name-参加者B"));
    assert_eq!(
        label(cx, window, "pin-参加者B").as_deref(),
        Some("固定を解除")
    );
    click(cx, window, "pin-参加者B");
    assert!(is_on(cx, window, "grid"));
    click(cx, window, "stage");
    assert!(is_large(cx, window, "name-参加者C"));
}

#[gpui_kit::test]
fn a_shared_screen_is_large_and_says_whose_it_is(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("参加者B");
    server.let_in_another("参加者C");
    let (window, _meeting) = open_room(cx, &server);
    server.let_speak("参加者B");
    click(cx, window, "stage");
    assert!(is_large(cx, window, "name-参加者B"));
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
    assert!(is_large(cx, window, "name-参加者C"));
    assert_eq!(
        label(cx, window, "name-参加者C").as_deref(),
        Some("参加者C の画面　マイクオン")
    );
    show(false);
    assert!(is_large(cx, window, "name-参加者B"));
    assert_eq!(
        label(cx, window, "name-参加者C").as_deref(),
        Some("参加者C　マイクオン")
    );
}

#[gpui_kit::test]
fn a_pinned_person_who_leaves_makes_room_for_the_others(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("参加者B");
    server.let_in_another("参加者C");
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "pin-参加者C");
    assert!(is_large(cx, window, "name-参加者C"));
    server.call.send_modify(|call| {
        call.members.pop();
    });
    assert!(is_large(cx, window, "name-参加者B"));
}

/// The input in which Enter was pressed is gone by then.
#[gpui_kit::test]
fn the_keyboard_reaches_the_controls_right_after_joining(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    for back in [false, true] {
        let backend = server.clone();
        let (window, _meeting) = open(cx, |window, cx| {
            let prefill = Prefill {
                link: Some(link("room")),
                name: Some("参加者E".into()),
                ..Default::default()
            };
            cx.new(|cx| AppView::new(backend, Outside::in_background(), prefill, window, cx))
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
    server.let_in_another("参加者B");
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
            "参加者E（あなた）　ホスト　マイクオン",
            "参加者B　ゲスト　マイクオン"
        ]
    );
}

#[gpui_kit::test]
fn the_list_of_people_opens_and_closes(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("参加者B");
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
    server.let_in_another("参加者B");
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
    server.let_in_another("参加者B");
    let asked = Rc::new(RefCell::new(Vec::new()));
    let notes = Notes {
        tasks: vec![Todo {
            text: "日程を決める".into(),
            who: "参加者B".into(),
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
            name: "参加者B".into(),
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
    assert_eq!(*server.joined_as.borrow(), ["参加者E", "参加者E"]);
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
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

#[gpui_kit::test]
fn whoever_was_away_for_too_long_can_still_join_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    server.end_call(EndReason::ConnectionLost);
    cx.run_until_parked();
    settle(cx);
    server.fails(Question::Rejoin, Failure::Refused(ErrorCode::Unauthorized));
    click(cx, window, "join");
    assert_eq!(server.rejoined.borrow().len(), 1);
    click(cx, window, "join");
    assert_eq!(server.rejoined.borrow().len(), 1);
    assert_eq!(*server.joined_as.borrow(), ["参加者E", "参加者E"]);
}

/// The server has let us in by then, and with a request it would not do so twice.
#[gpui_kit::test]
fn whoever_was_let_in_and_has_no_call_comes_back_with_the_session(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.fails(Question::Call, CallError::Unreachable.into());
    let (window, _meeting) = open_room(cx, &server);
    assert!(is_shown(cx, window, "join"));
    click(cx, window, "join");
    server.answers_again(Question::Call);
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
    let access = LostCall {
        access: access(),
        muted: false,
    };
    assert_eq!(*server.rejoined.borrow(), [access.clone(), access]);
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

#[gpui_kit::test]
fn another_name_makes_another_participant(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let backend = server.clone();
    let (window, lobby) = open(cx, |window, cx| {
        let prefill = Prefill {
            link: Some(link("room")),
            lost: Some(LostCall {
                access: access(),
                muted: false,
            }),
            ..Default::default()
        };
        let login = nobody(&backend, cx);
        cx.new(|cx| Lobby::new(backend, prefill, login, window, cx))
    });
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    click(cx, window, "name");
    with_ime(cx, window, &name, |ime, cx| ime.commit_text("参加者B", cx));
    click(cx, window, "join");
    assert!(server.rejoined.borrow().is_empty());
    assert_eq!(*server.joined_as.borrow(), ["参加者B"]);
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

#[gpui_kit::test]
fn whoever_was_logged_in_starts_on_the_dashboard(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_home(cx, &server);
    assert_eq!(
        label(cx, window, "account").as_deref(),
        Some("アカウント：参加者A")
    );
    assert!(is_shown(cx, window, "meeting-room"));
    assert!(mac.keeps_a_login(cx));
    // Nothing comes to the front by itself, and nothing opens.
    assert_eq!(mac.times_in_front.get(), 0);
    assert!(mac.pages.borrow().is_empty());
}

#[gpui_kit::test]
fn without_a_login_the_app_starts_in_the_lobby(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let window = open_app(cx, &server, &Mac::new(), Prefill::default());
    assert!(is_shown(cx, window, "lobby") && is_shown(cx, window, "login"));
    assert!(!is_shown(cx, window, "home") && !is_shown(cx, window, "account"));
    assert_eq!(server.times(Question::Meetings), 0);
    // The keyboard is where the link goes.
    type_text(cx, window, &link("room"));
    settle(cx);
    assert_eq!(server.times(Question::Invite), 1);
}

#[gpui_kit::test]
fn a_link_leads_to_the_lobby_also_with_a_login(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let mac = Mac::with_login(cx);
    let window = open_app(cx, &server, &mac, with_link());
    assert_eq!(
        label(cx, window, "logged-in-as").as_deref(),
        Some("参加者Aさんでログイン中")
    );
    // The name of the account is filled in, so one click is enough.
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者A"]);
    assert!(is_shown(cx, window, "leave"));
}

#[gpui_kit::test]
fn the_dashboard_waits_for_a_server_that_is_away(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    for question in [Question::ResumeLogin, Question::Account, Question::Meetings] {
        server.fails(question, Failure::Unreachable);
    }
    let (window, mac) = open_home(cx, &server);
    assert!(is_shown(cx, window, "home-problem"));
    // Whose login it is, only the server can say. Until then no page can open for it.
    click(cx, window, "account");
    assert!(is_shown(cx, window, "logout") && !is_shown(cx, window, "settings"));
    press(cx, window, "escape");

    server.answers_again(Question::Account);
    server.answers_again(Question::Meetings);
    click(cx, window, "reload");
    assert!(is_shown(cx, window, "meeting-room"));
    wait(cx, home::ASK_AGAIN.as_secs());
    click(cx, window, "account");
    assert!(is_shown(cx, window, "settings"));
    assert!(mac.keeps_a_login(cx));
}

#[gpui_kit::test]
fn a_login_that_has_ended_elsewhere_leads_to_the_lobby(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_home(cx, &server);
    server.is_logged_in.set(false);
    wait(cx, home::ASK_AGAIN.as_secs());
    assert!(is_shown(cx, window, "lobby") && is_shown(cx, window, "login"));
    let why = Failure::Refused(ErrorCode::LoginRequired).to_string();
    assert_eq!(label(cx, window, "toast"), Some(why));
    assert!(!mac.keeps_a_login(cx));
}

#[gpui_kit::test]
fn logging_in_leads_to_the_dashboard_and_logging_out_back(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.is_logged_in.set(false);
    let mac = Mac::new();
    let window = open_app(cx, &server, &mac, Prefill::default());
    click(cx, window, "login");
    assert_eq!(
        *mac.pages.borrow(),
        ["https://meet.example.com/app-login#port=50000&challenge=c4a11e"]
    );
    assert_eq!(
        label(cx, window, "login-state").as_deref(),
        Some("ブラウザでログインを続けてください。")
    );
    click(cx, window, "login-address");
    assert_eq!(*mac.copied.borrow(), *mac.pages.borrow());
    assert_eq!(mac.times_in_front.get(), 0);

    server.browser_logs_in();
    assert!(is_shown(cx, window, "home-page"));
    assert_eq!(mac.times_in_front.get(), 1);
    assert!(mac.keeps_a_login(cx));

    click(cx, window, "account");
    click(cx, window, "logout");
    assert!(is_shown(cx, window, "lobby") && is_shown(cx, window, "login"));
    assert!(!is_shown(cx, window, "toast"));
    assert_eq!(server.times(Question::LogOut), 1);
    assert!(!mac.keeps_a_login(cx));
}

#[gpui_kit::test]
fn logging_in_with_a_link_shows_the_place_in_the_meeting(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    server.is_logged_in.set(false);
    server.set_guest_entry(GuestEntry::Ask);
    let window = open_app(cx, &server, &Mac::new(), with_link());
    assert!(is_shown(cx, window, "ask") && !is_shown(cx, window, "join"));
    click(cx, window, "login");
    server.browser_logs_in();
    // Still here, with the name of the account, and nobody has to be asked.
    assert!(is_shown(cx, window, "logged-in-as"));
    settle(cx);
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者A"]);
    assert!(server.asked_as.borrow().is_empty());
}

#[gpui_kit::test]
fn a_name_that_somebody_has_typed_stays_when_they_log_in(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.is_logged_in.set(false);
    let window = open_app(cx, &server, &Mac::new(), with_link());
    type_text(cx, window, "参加者E");
    click(cx, window, "login");
    server.browser_logs_in();
    settle(cx);
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

#[gpui_kit::test]
fn a_login_can_be_given_up_and_can_fail(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new();
    let window = open_app(cx, &server, &mac, Prefill::default());
    click(cx, window, "login");
    assert!(server.waits_for_browser());
    click(cx, window, "login-cancel");
    assert!(!server.waits_for_browser());
    assert!(!is_shown(cx, window, "login-state"));

    click(cx, window, "login");
    server.browser_fails(Failure::LoginTooLate);
    assert_eq!(
        label(cx, window, "login-problem"),
        Some(Failure::LoginTooLate.to_string())
    );
    server.fails(Question::StartLogin, Failure::Unreachable);
    click(cx, window, "login");
    assert_eq!(
        label(cx, window, "login-problem"),
        Some(Failure::Unreachable.to_string())
    );
    assert!(!mac.keeps_a_login(cx));
    assert_eq!(mac.times_in_front.get(), 0);
}

/// Anybody on the way could read it.
#[gpui_kit::test]
fn without_encryption_there_is_no_login(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.offers_login.set(false);
    // Not even one from before is used.
    let mac = Mac::with_login(cx);
    let window = open_app(cx, &server, &mac, with_link());
    assert_eq!(
        label(cx, window, "login-state"),
        Some(Failure::NotEncrypted.to_string())
    );
    assert!(!is_shown(cx, window, "login"));
    type_text(cx, window, "参加者E");
    press(cx, window, "enter");
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
    // Nor during the call.
    click(cx, window, "more");
    assert!(is_shown(cx, window, "more-layout") && !is_shown(cx, window, "more-login"));
}

#[gpui_kit::test]
fn the_dashboard_offers_what_the_role_allows(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let mut shared = meeting("shared", "振り返り", Role::Invited, GuestEntry::Open);
    shared.recording_access = RecordingAccess::Everyone;
    server.meetings.borrow_mut().extend([
        meeting("co", "進捗確認", Role::CoHost, GuestEntry::Open),
        meeting("invited", "準備", Role::Invited, GuestEntry::Open),
        shared,
    ]);
    server.set_guest_entry(GuestEntry::Ask);
    server.asks_to_come_in("参加者B", None);
    server.meetings.borrow_mut()[0].people_inside = 4;
    let (window, mac) = open_home(cx, &server);
    let line = label(cx, window, "meeting-room").unwrap();
    assert!(
        line.starts_with("定例ミーティング　通話中 4人　リクエスト 1件　ホスト・"),
        "{line}"
    );
    let line = label(cx, window, "meeting-co").unwrap();
    assert!(
        line.starts_with("進捗確認　ホスト：参加者B・共同ホスト・"),
        "{line}"
    );
    for id in ["join-room", "join-co", "join-invited", "join-shared"] {
        assert!(is_shown(cx, window, id), "{id}");
    }
    for (id, allowed) in [
        ("recordings-room", true),
        ("recordings-co", true),
        ("recordings-invited", false),
        ("recordings-shared", true),
        ("copy-room", true),
        ("copy-co", true),
        ("copy-shared", false),
        ("settings-room", true),
        ("settings-co", true),
        ("settings-shared", false),
    ] {
        assert_eq!(is_shown(cx, window, id), allowed, "{id}");
    }

    click(cx, window, "copy-co");
    assert_eq!(*mac.copied.borrow(), [link("co")]);
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("リンクをコピーしました")
    );
    click(cx, window, "recordings-shared");
    click(cx, window, "account");
    click(cx, window, "settings");
    assert_eq!(
        *mac.pages.borrow(),
        [
            "https://meet.example.com/meetings/shared/recordings#account=account-a",
            "https://meet.example.com/settings#account=account-a",
        ]
    );
    server.fails(Question::WebAddress, Failure::Unreachable);
    click(cx, window, "recordings-room");
    assert_eq!(
        label(cx, window, "toast"),
        Some(Failure::Unreachable.to_string())
    );
}

#[gpui_kit::test]
fn only_administrators_get_to_the_accounts(cx: &mut TestAppContext) {
    for is_admin in [false, true] {
        let server = FakeServer::new(Role::Host);
        server.account.borrow_mut().is_admin = is_admin;
        let (window, mac) = open_home(cx, &server);
        click(cx, window, "account");
        assert_eq!(is_shown(cx, window, "accounts"), is_admin);
        if is_admin {
            click(cx, window, "accounts");
            assert_eq!(
                *mac.pages.borrow(),
                ["https://meet.example.com/accounts#account=account-a"]
            );
        }
    }
}

#[gpui_kit::test]
fn the_dashboard_stays_up_to_date(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.is_logged_in.set(true);
    let (window, _mac) = open_home(cx, &server);
    assert!(is_shown(cx, window, "home-empty"));
    server.set_role(Role::Invited);
    wait(cx, home::ASK_AGAIN.as_secs());
    assert!(is_shown(cx, window, "meeting-room") && !is_shown(cx, window, "home-empty"));

    server.fails(Question::Meetings, Failure::Unreachable);
    wait(cx, home::ASK_AGAIN.as_secs());
    // What is known stays, with a word about it.
    assert!(is_shown(cx, window, "home-stale") && is_shown(cx, window, "meeting-room"));
    server.answers_again(Question::Meetings);
    wait(cx, home::ASK_AGAIN.as_secs());
    assert!(!is_shown(cx, window, "home-stale"));

    let many = (0..25).map(|at| {
        let id = format!("many-{at}");
        meeting(&id, "週次", Role::Invited, GuestEntry::Open)
    });
    server.meetings.borrow_mut().extend(many);
    wait(cx, home::ASK_AGAIN.as_secs());
    let count = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find_all_by_role(Aria::ListItem).len()
        })
        .unwrap()
    };
    assert_eq!(count(cx), 20);
    // The last button of the page, which the keyboard brings into sight.
    press(cx, window, "shift-tab");
    assert!(has_focus(cx, window, "more-meetings"));
    press(cx, window, "enter");
    assert_eq!(count(cx), 26);
    assert!(!is_shown(cx, window, "more-meetings"));
}

#[gpui_kit::test]
fn a_meeting_is_joined_from_the_dashboard(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "join-room");
    settle(cx);
    click(cx, window, "home");
    assert!(is_shown(cx, window, "home-page"));
    click(cx, window, "join-room");
    settle(cx);
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者A"]);

    // Whoever leaves gets back to where they came from.
    server.end_call(EndReason::WeLeft);
    assert!(is_shown(cx, window, "home-page"));
}

#[gpui_kit::test]
fn a_link_is_joined_from_the_dashboard(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.is_logged_in.set(true);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "join-by-link");
    // Nothing was typed, and now the keyboard is where it goes.
    assert!(is_shown(cx, window, "missing"));
    type_text(cx, window, "明日の会議");
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "link-problem").as_deref(),
        Some("招待リンクが無効です。送信者に確認してください。")
    );
    let whole = link("room");
    for text in [&whole[..whole.len() - 1], &whole.to_uppercase()] {
        press(cx, window, "cmd-a");
        type_text(cx, window, text);
        press(cx, window, "enter");
        assert!(is_shown(cx, window, "link-problem"), "{text}");
    }
    press(cx, window, "cmd-a");
    type_text(cx, window, &whole);
    assert!(!is_shown(cx, window, "link-problem"));
    press(cx, window, "enter");
    settle(cx);
    assert!(is_shown(cx, window, "lobby") && is_shown(cx, window, "join"));
}

#[gpui_kit::test]
fn the_name_in_the_lobby_follows_the_account_until_somebody_types(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let mac = Mac::with_login(cx);
    let (backend, outside) = (server.clone(), mac.outside.clone());
    let opened = Rc::new(RefCell::new(None));
    let (window, lobby) = open(cx, {
        let opened = opened.clone();
        move |window, cx| {
            let calls = backend.clone();
            let login = cx.new(|cx| Login::new(calls, outside, cx));
            *opened.borrow_mut() = Some(login.clone());
            cx.new(|cx| Lobby::new(backend, with_link(), login, window, cx))
        }
    });
    let login = opened.borrow_mut().take().unwrap();
    let name = lobby.read_with(cx, |lobby, _| lobby.name_input().clone());
    let rename = |to: &str, cx: &mut TestAppContext| {
        server.account.borrow_mut().display_name = to.into();
        login.update(cx, |login, cx| login.look_again(cx));
        cx.run_until_parked();
    };
    assert_eq!(text(cx, &name), "参加者A");
    // In the browser, or because another account has logged in.
    rename("参加者B", cx);
    assert_eq!(text(cx, &name), "参加者B");
    // Whoever clears it wants to type something, and does not get it back.
    click(cx, window, "name");
    press(cx, window, "cmd-a");
    press(cx, window, "backspace");
    login.update(cx, |_, cx| cx.notify());
    assert_eq!(text(cx, &name), "");
    type_text(cx, window, "参加者E");
    rename("参加者C", cx);
    assert_eq!(text(cx, &name), "参加者E");
}

#[gpui_kit::test]
fn a_meeting_is_created_with_everything_that_was_chosen(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "new-meeting");
    // The title that stands there is selected, so typing replaces it.
    type_text(cx, window, "企画会議");
    for id in ["add-account-b", "add-account-c", "add-account-d"] {
        click(cx, window, "add-person");
        click(cx, window, id);
    }
    assert_eq!(
        label(cx, window, "invited-count").as_deref(),
        Some("3 / 100")
    );
    click(cx, window, "co-host-account-c");
    click(cx, window, "uninvite-account-b");
    // Whoever is on the list is not offered again, and whoever is taken off is.
    click(cx, window, "add-person");
    assert!(is_shown(cx, window, "add-account-b") && !is_shown(cx, window, "add-account-c"));
    press(cx, window, "escape");
    assert!(is_on(cx, window, "guest-entry-ask"));
    click(cx, window, "guest-entry-closed");
    click(cx, window, "recording-access-everyone");
    // The button is half below the window. The keyboard brings it into sight.
    press(cx, window, "tab");
    assert!(has_focus(cx, window, "create"));
    press(cx, window, "enter");

    let invited = |letter: &str, co_host| InvitedAccount {
        account_id: AccountId(format!("account-{letter}")),
        co_host,
    };
    assert_eq!(
        *server.created.borrow(),
        [CreateRoomRequest {
            title: "企画会議".into(),
            invited: vec![invited("c", true), invited("d", false)],
            guest_entry: GuestEntry::Closed,
            recording_access: RecordingAccess::Everyone,
        }]
    );
    assert!(is_shown(cx, window, "meeting-page") && is_shown(cx, window, "created"));
    assert_eq!(label(cx, window, "title").as_deref(), Some("企画会議"));
    assert!(is_on(cx, window, "guest-entry-closed"));
    assert!(is_on(cx, window, "co-host-account-c"));
    click(cx, window, "home");
    assert!(is_shown(cx, window, "meeting-created-1"));
    // The hint about sending the link was for the moment after creating.
    click(cx, window, "settings-created-1");
    assert!(is_shown(cx, window, "meeting-page") && !is_shown(cx, window, "created"));
}

#[gpui_kit::test]
fn a_title_is_needed_and_enter_creates(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "new-meeting");
    press(cx, window, "backspace");
    click(cx, window, "create");
    assert!(is_shown(cx, window, "missing"));
    assert!(server.created.borrow().is_empty());
    // The keyboard is in the title again.
    type_text(cx, window, "企画会議");
    assert!(!is_shown(cx, window, "missing"));
    press(cx, window, "enter");
    assert_eq!(server.created.borrow().len(), 1);
    assert!(is_shown(cx, window, "meeting-page"));
}

#[gpui_kit::test]
fn a_japanese_title_is_composed_before_enter_creates(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let mac = Mac::with_login(cx);
    let (backend, outside) = (server.clone(), mac.outside.clone());
    let (window, create) = open(cx, |window, cx| {
        let calls = backend.clone();
        let login = cx.new(|cx| Login::new(calls, outside, cx));
        cx.new(|cx| Create::new(backend, login, window, cx))
    });
    let title = create.read_with(cx, |create, _| create.title_input().clone());
    with_ime(cx, window, &title, |ime, cx| {
        for kana in ["きかく", "きかくかいぎ"] {
            let end = kana.chars().count();
            ime.compose_text(None, kana, Some(end..end), cx);
        }
        ime.compose_text(None, "企画会議", Some(0..4), cx);
        assert_eq!(ime.marked_text_range(cx), Some(0..4));
    });
    press(cx, window, "enter");
    assert!(server.created.borrow().is_empty());
    with_ime(cx, window, &title, |ime, cx| {
        ime.commit_text("企画会議", cx)
    });
    press(cx, window, "enter");
    assert_eq!(server.created.borrow()[0].title, "企画会議");
}

#[gpui_kit::test]
fn nothing_is_lost_when_creating_does_not_work(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.fails(Question::People, Failure::Unreachable);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "new-meeting");
    assert!(is_shown(cx, window, "people-problem") && !is_shown(cx, window, "add-person"));
    server.answers_again(Question::People);
    click(cx, window, "people-again");
    click(cx, window, "add-person");
    click(cx, window, "add-account-b");

    server.fails(Question::Create, Failure::Unreachable);
    click(cx, window, "create");
    assert_eq!(
        label(cx, window, "create-problem").as_deref(),
        Some("ミーティングを作成できませんでした。もう一度お試しください。")
    );
    server.answers_again(Question::Create);
    click(cx, window, "create");
    let created = server.created.borrow();
    assert_eq!(created[0], created[1]);
    assert_eq!(created[1].title, "参加者Aさんのミーティング");
    drop(created);
    assert!(is_shown(cx, window, "meeting-page"));
}

#[gpui_kit::test]
fn nobody_can_be_invited_beyond_the_most(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let everybody = (0..101).map(|at| person(&format!("f-{at}")));
    *server.people.borrow_mut() = everybody.clone().collect();
    let invited = everybody.take(100).enumerate().map(|(at, person)| {
        let co_host = at < 10;
        InvitedPerson { person, co_host }
    });
    let control = server.meetings.borrow_mut()[0]
        .control
        .as_mut()
        .map(|control| {
            control.invited = invited.collect();
        });
    assert!(control.is_some());
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    assert!(is_shown(cx, window, "invited-full") && is_shown(cx, window, "co-hosts-full"));
    // Another mark would be one too many. Those that are there can be taken away.
    click(cx, window, "co-host-account-f-0");
    assert!(!is_shown(cx, window, "co-hosts-full"));
    click(cx, window, "uninvite-account-f-1");
    assert!(!is_shown(cx, window, "invited-full"));
    assert_eq!(
        label(cx, window, "invited-count").as_deref(),
        Some("99 / 100")
    );
}

#[gpui_kit::test]
fn the_host_changes_the_meeting_on_its_page(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    click(cx, window, "guest-entry-closed");
    assert!(is_on(cx, window, "guest-entry-closed"));
    click(cx, window, "add-person");
    click(cx, window, "add-account-b");
    click(cx, window, "co-host-account-b");
    click(cx, window, "uninvite-account-b");
    click(cx, window, "recording-access-everyone");
    let account = AccountId("account-b".into());
    let invite = |co_host| MeetingChange::Invite {
        account: account.clone(),
        co_host,
    };
    let expected = [
        MeetingChange::GuestEntry(GuestEntry::Closed),
        invite(false),
        invite(true),
        MeetingChange::Uninvite(account.clone()),
        MeetingChange::RecordingAccess(RecordingAccess::Everyone),
    ];
    let room = RoomId("room".into());
    assert_eq!(
        *server.changed.borrow(),
        expected.map(|change| (room.clone(), change))
    );

    click(cx, window, "copy-link");
    click(cx, window, "new-link");
    assert!(is_shown(cx, window, "new-link-question"));
    click(cx, window, "new-link-cancel");
    assert!(!is_shown(cx, window, "new-link-question"));
    assert_eq!(server.changed.borrow().len(), 5);
    click(cx, window, "new-link");
    click(cx, window, "new-link-confirm");
    assert!(!is_shown(cx, window, "new-link-question"));
    let replaced = label(cx, window, "link-replaced").unwrap();
    assert!(
        replaced.ends_with("に参加者Aさんが招待リンクを作り直しました。前のリンクは使えません。"),
        "{replaced}"
    );
    click(cx, window, "copy-link");
    assert_eq!(*mac.copied.borrow(), [link("room"), link("room-new")]);
    click(cx, window, "recordings-room");
    assert_eq!(
        *mac.pages.borrow(),
        ["https://meet.example.com/meetings/room/recordings#account=account-a"]
    );
    click(cx, window, "join-room");
    settle(cx);
    assert!(is_shown(cx, window, "lobby") && is_shown(cx, window, "join"));
}

#[gpui_kit::test]
fn a_co_host_changes_only_who_comes_in(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    server.meetings.borrow_mut()[0]
        .control
        .as_mut()
        .unwrap()
        .invited = vec![InvitedPerson {
        person: person("a"),
        co_host: true,
    }];
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    assert!(is_shown(cx, window, "invited-account-a") && is_shown(cx, window, "new-link"));
    for id in [
        "add-person",
        "co-host-account-a",
        "uninvite-account-a",
        "recording-access-everyone",
    ] {
        assert!(!is_shown(cx, window, id), "{id}");
    }
    click(cx, window, "guest-entry-ask");
    assert_eq!(server.guest_entry(), GuestEntry::Ask);
    // Nobody but the host may ask for the accounts.
    assert_eq!(server.times(Question::People), 0);
}

#[gpui_kit::test]
fn a_change_that_does_not_work_is_taken_back(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    server.fails(Question::Change, Failure::Unreachable);
    click(cx, window, "guest-entry-open");
    assert_eq!(
        label(cx, window, "change-problem").as_deref(),
        Some("変更できませんでした。もう一度お試しください。")
    );
    assert!(is_on(cx, window, "guest-entry-ask"));
    click(cx, window, "new-link");
    click(cx, window, "new-link-confirm");
    assert!(is_shown(cx, window, "new-link-question") && is_shown(cx, window, "dialog-problem"));
    server.answers_again(Question::Change);
    click(cx, window, "new-link-confirm");
    assert!(!is_shown(cx, window, "new-link-question") && is_shown(cx, window, "link-replaced"));
    click(cx, window, "guest-entry-open");
    assert!(!is_shown(cx, window, "change-problem") && is_on(cx, window, "guest-entry-open"));
}

/// The server may have saved a change although its answer never came.
#[gpui_kit::test]
fn after_a_failure_the_page_finds_out_what_was_saved(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    let (window, mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    let goes_away = || {
        for question in [Question::Change, Question::Meeting] {
            server.fails(question, Failure::Unreachable);
        }
    };
    let comes_back = |cx: &mut TestAppContext| {
        for question in [Question::Change, Question::Meeting] {
            server.answers_again(question);
        }
        wait(cx, 5);
    };

    goes_away();
    click(cx, window, "guest-entry-open");
    assert!(is_on(cx, window, "guest-entry-ask") && is_shown(cx, window, "change-problem"));
    server.set_guest_entry(GuestEntry::Open);
    // It goes on asking until there is an answer.
    wait(cx, 11);
    assert!(is_on(cx, window, "guest-entry-ask"));
    comes_back(cx);
    assert!(is_on(cx, window, "guest-entry-open") && !is_shown(cx, window, "change-problem"));
    let asked = server.times(Question::Meeting);
    wait(cx, 11);
    assert_eq!(server.times(Question::Meeting), asked);

    goes_away();
    click(cx, window, "new-link");
    click(cx, window, "new-link-confirm");
    assert!(is_shown(cx, window, "dialog-problem"));
    server.meetings.borrow_mut()[0].url = link("room-new");
    comes_back(cx);
    assert!(!is_shown(cx, window, "new-link-question"));
    click(cx, window, "copy-link");
    assert_eq!(*mac.copied.borrow(), [link("room-new")]);

    // Something else has changed, and this was not saved.
    goes_away();
    click(cx, window, "guest-entry-closed");
    server.meetings.borrow_mut()[0].recording_access = RecordingAccess::Everyone;
    comes_back(cx);
    assert!(is_on(cx, window, "recording-access-everyone"));
    assert!(is_on(cx, window, "guest-entry-open") && is_shown(cx, window, "change-problem"));
}

#[gpui_kit::test]
fn whoever_loses_the_meeting_loses_its_page(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    server.set_role(Role::Invited);
    click(cx, window, "guest-entry-ask");
    assert!(is_shown(cx, window, "home-page"));
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("このページは表示できません")
    );
}

/// The backend is not even asked for a call before the host has said yes.
#[gpui_kit::test]
fn whoever_asks_comes_in_once_the_host_says_so(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let window = open_for_asking(cx, &server);
    assert_eq!(
        label(cx, window, "entry-state").as_deref(),
        Some("参加にはホストの許可が必要です。")
    );
    assert!(!is_shown(cx, window, "join"));
    click(cx, window, "ask");
    assert_eq!(*server.asked_as.borrow(), ["参加者E"]);
    assert_eq!(
        label(cx, window, "entry-state").as_deref(),
        Some(words::entry::WAITING)
    );
    wait(cx, 6);
    assert_eq!(server.times(Question::Check), 2);
    assert_eq!(server.times(Question::Call), 0);
    assert!(server.joined_as.borrow().is_empty());

    server.entry.set(EntryAnswer::LetIn {
        recording_active: false,
    });
    wait(cx, 3);
    assert!(is_shown(cx, window, "leave"));
    assert_eq!(
        *server.joined_with.borrow(),
        [Some(RequestToken("request-1".into()))]
    );
    assert_eq!(server.times(Question::Call), 1);
}

/// They did not know of the recording when they asked.
#[gpui_kit::test]
fn whoever_is_let_in_during_a_recording_decides_once_more(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let window = open_for_asking(cx, &server);
    assert!(!is_shown(cx, window, "recording-warning"));
    click(cx, window, "ask");
    server.set_recording(recording(RecordingMode::Audio, None));
    server.entry.set(EntryAnswer::LetIn {
        recording_active: true,
    });
    wait(cx, 3);
    assert_eq!(
        label(cx, window, "entry-state").as_deref(),
        Some(words::entry::LET_IN)
    );
    assert!(is_shown(cx, window, "recording-warning"));
    assert_eq!(server.times(Question::Call), 0);
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
    assert_eq!(server.joined_with.borrow().len(), 1);
}

/// Nobody tells the page that a recording begins after they were let in.
#[gpui_kit::test]
fn a_recording_that_has_begun_since_the_connection_failed_is_read_about_first(
    cx: &mut TestAppContext,
) {
    let server = FakeServer::new(Role::Guest);
    let window = open_for_asking(cx, &server);
    server.fails(Question::Call, CallError::Unreachable.into());
    click(cx, window, "ask");
    server.entry.set(EntryAnswer::LetIn {
        recording_active: false,
    });
    wait(cx, 3);
    assert!(is_shown(cx, window, "join-problem"));
    assert!(!is_shown(cx, window, "recording-warning"));
    let let_in = Some(words::entry::LET_IN);
    assert_eq!(label(cx, window, "entry-state").as_deref(), let_in);

    server.answers_again(Question::Call);
    server.set_recording(recording(RecordingMode::Audio, None));
    click(cx, window, "join");
    // Longer than it takes to ask about the link again.
    for seconds in [0, 6] {
        wait(cx, seconds);
        assert!(is_shown(cx, window, "recording-warning"));
        assert!(!is_shown(cx, window, "join-problem"));
        assert_eq!(label(cx, window, "entry-state").as_deref(), let_in);
        assert_eq!(
            label(cx, window, "join").as_deref(),
            Some("録画中の会議に参加")
        );
    }
    assert_eq!(server.times(Question::Call), 1);
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
    assert_eq!(server.joined_as.borrow().len(), 1);
    assert_eq!(server.rejoined.borrow().len(), 2);

    // Whoever has been in the call comes back to it without a second press.
    server.end_call(EndReason::ConnectionLost);
    settle(cx);
    server
        .call
        .send_modify(|call| call.connection = Connection::Online);
    assert!(!is_shown(cx, window, "recording-warning"));
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
}

#[gpui_kit::test]
fn whoever_was_let_in_can_still_stay_outside(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let window = open_for_asking(cx, &server);
    click(cx, window, "ask");
    // It begins between the answer of the host and joining.
    server.set_recording(RecordingState::Starting);
    server.entry.set(EntryAnswer::LetIn {
        recording_active: false,
    });
    wait(cx, 3);
    assert!(is_shown(cx, window, "recording-warning"));
    assert_eq!(server.times(Question::Call), 0);
    click(cx, window, "ask-cancel");
    settle(cx);
    assert!(!is_shown(cx, window, "recording-warning"));
    assert_eq!(
        label(cx, window, "entry-state").as_deref(),
        Some(words::entry::MUST_ASK)
    );
    click(cx, window, "ask");
    assert_eq!(server.asked_as.borrow().len(), 2);
}

#[gpui_kit::test]
fn a_recording_that_begins_between_looking_and_pressing_is_read_about_first(
    cx: &mut TestAppContext,
) {
    for role in [Role::Guest, Role::Invited] {
        let server = FakeServer::new(role);
        let prefill = Prefill {
            name: Some("参加者E".into()),
            ..with_link()
        };
        let mac = match role {
            Role::Guest => Mac::new(),
            _ => Mac::with_login(cx),
        };
        let window = open_app(cx, &server, &mac, prefill);
        assert_eq!(label(cx, window, "join").as_deref(), Some("参加する"));
        server.set_recording(RecordingState::Starting);
        click(cx, window, "join");
        assert!(is_shown(cx, window, "recording-warning"));
        assert!(!is_shown(cx, window, "entry-state"));
        assert_eq!(server.times(Question::Call), 0);
        click(cx, window, "join");
        assert!(is_shown(cx, window, "leave"));
        assert_eq!(server.joined_as.borrow().len(), 1);
    }
}

#[gpui_kit::test]
fn whoever_is_refused_can_ask_again_after_a_minute(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let window = open_for_asking(cx, &server);
    click(cx, window, "ask");
    server.entry.set(EntryAnswer::Refused);
    wait(cx, 3);
    assert_eq!(
        label(cx, window, "entry-state").as_deref(),
        Some("参加は許可されませんでした。")
    );
    wait(cx, 57);
    click(cx, window, "ask");
    press(cx, window, "enter");
    assert_eq!(server.asked_as.borrow().len(), 1);
    wait(cx, 3);
    server.entry.set(EntryAnswer::Waiting);
    click(cx, window, "ask");
    assert_eq!(server.asked_as.borrow().len(), 2);
    assert_eq!(
        label(cx, window, "entry-state").as_deref(),
        Some(words::entry::WAITING)
    );
}

#[gpui_kit::test]
fn a_request_can_end_and_there_can_be_too_many(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.fails(Question::Ask, Failure::Refused(ErrorCode::WaitingFull));
    let window = open_for_asking(cx, &server);
    click(cx, window, "ask");
    assert_eq!(
        label(cx, window, "entry-state").as_deref(),
        Some(words::entry::FULL)
    );
    server.answers_again(Question::Ask);
    click(cx, window, "ask");
    server.entry.set(EntryAnswer::Ended);
    wait(cx, 3);
    assert_eq!(
        label(cx, window, "entry-state").as_deref(),
        Some(words::entry::ENDED)
    );
    server.entry.set(EntryAnswer::Waiting);
    click(cx, window, "ask");
    assert_eq!(server.asked_as.borrow().len(), 3);
}

#[gpui_kit::test]
fn whoever_waits_can_give_up_or_go_home(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let window = open_for_asking(cx, &server);
    click(cx, window, "ask");
    click(cx, window, "ask-cancel");
    assert_eq!(server.times(Question::Withdraw), 1);
    assert!(!is_shown(cx, window, "ask-cancel"));
    wait(cx, 6);
    assert_eq!(server.times(Question::Check), 0);
    click(cx, window, "ask");
    assert_eq!(server.asked_as.borrow().len(), 2);

    // Somebody with an account who has no place in the meeting.
    let server = FakeServer::new(Role::Guest);
    server.is_logged_in.set(true);
    server.set_guest_entry(GuestEntry::Ask);
    let mac = Mac::with_login(cx);
    let window = open_app(cx, &server, &mac, with_link());
    assert_eq!(
        label(cx, window, "login").as_deref(),
        Some("別のアカウントでログイン")
    );
    click(cx, window, "ask");
    click(cx, window, "home");
    assert!(is_shown(cx, window, "home-page"));
    assert_eq!(server.times(Question::Withdraw), 1);
}

/// `tests/api.rs` has what that ends.
#[gpui_kit::test]
fn whoever_goes_home_while_joining_turns_back(cx: &mut TestAppContext) {
    for question in [Question::Join, Question::Call] {
        let server = FakeServer::new(Role::Host);
        server.never_answers(question);
        let mac = Mac::with_login(cx);
        let window = open_app(cx, &server, &mac, with_link());
        click(cx, window, "join");
        assert_eq!(
            label(cx, window, "join").as_deref(),
            Some("接続しています…")
        );
        assert!(server.waits_to_come_in());
        click(cx, window, "home");
        assert!(is_shown(cx, window, "home-page"));
        assert!(!server.waits_to_come_in());
    }
}

#[gpui_kit::test]
fn the_host_changes_guest_entry_while_somebody_waits(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let window = open_for_asking(cx, &server);
    click(cx, window, "ask");
    server.set_guest_entry(GuestEntry::Closed);
    wait(cx, 3);
    assert_eq!(
        label(cx, window, "entry-state").as_deref(),
        Some("招待された人だけが参加できます")
    );
    for id in ["name", "ask", "join", "ask-cancel"] {
        assert!(!is_shown(cx, window, id), "{id}");
    }
    // An invited person who had not logged in.
    server.set_role(Role::Invited);
    click(cx, window, "login");
    server.browser_logs_in();
    settle(cx);
    assert!(is_shown(cx, window, "name"));
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));

    let server = FakeServer::new(Role::Guest);
    let window = open_for_asking(cx, &server);
    click(cx, window, "ask");
    server.set_guest_entry(GuestEntry::Open);
    wait(cx, 3);
    assert!(is_shown(cx, window, "leave"));
}

#[gpui_kit::test]
fn guests_who_wait_hear_when_it_takes_long(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let window = open_for_asking(cx, &server);
    click(cx, window, "ask");
    server.fails(Question::Check, Failure::Unreachable);
    wait(cx, 3);
    assert!(is_shown(cx, window, "entry-offline"));
    server.answers_again(Question::Check);
    wait(cx, 3);
    assert!(!is_shown(cx, window, "entry-offline") && !is_shown(cx, window, "entry-late"));
    wait(cx, 3 * 60);
    assert!(is_shown(cx, window, "entry-late"));
    assert_eq!(server.asked_as.borrow().len(), 1);
}

/// `--join` on the command line. Nobody is there to press anything.
#[gpui_kit::test]
fn whoever_joins_by_themselves_asks_by_themselves(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.set_guest_entry(GuestEntry::Ask);
    let prefill = Prefill {
        name: Some("参加者E".into()),
        join_when_ready: true,
        ..with_link()
    };
    let window = open_app(cx, &server, &Mac::new(), prefill);
    assert_eq!(*server.asked_as.borrow(), ["参加者E"]);
    server.set_recording(recording(RecordingMode::Audio, None));
    server.entry.set(EntryAnswer::LetIn {
        recording_active: true,
    });
    wait(cx, 3);
    assert!(is_shown(cx, window, "leave"));
}

/// The session of the last call is good for one try only.
#[gpui_kit::test]
fn whoever_cannot_come_back_asks(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _app) = open_room(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    server.end_call(EndReason::ConnectionLost);
    cx.run_until_parked();
    server.set_guest_entry(GuestEntry::Ask);
    settle(cx);
    server.fails(Question::Rejoin, Failure::Refused(ErrorCode::MustAsk));
    click(cx, window, "join");
    settle(cx);
    assert_eq!(server.rejoined.borrow().len(), 1);
    click(cx, window, "ask");
    assert_eq!(*server.asked_as.borrow(), ["参加者E"]);
    assert_eq!(server.rejoined.borrow().len(), 1);
}

#[gpui_kit::test]
fn the_host_sees_who_asks_and_answers(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    let (window, mac) = open_call(cx, &server);
    assert!(!is_shown(cx, window, "requests-notice"));
    server.asks_to_come_in("参加者B", None);
    wait(cx, 3);
    // Without the name, which is whatever a stranger has typed.
    assert_eq!(
        label(cx, window, "requests-notice").as_deref(),
        Some("参加のリクエストが1件あります。")
    );
    server.asks_to_come_in("参加者D", Some("参加者C"));
    wait(cx, 3);
    assert_eq!(
        label(cx, window, "requests-notice").as_deref(),
        Some("参加のリクエストが2件あります。")
    );
    click(cx, window, "show-requests");
    assert!(is_shown(cx, window, "panel"));
    assert_eq!(
        label(cx, window, "request-参加者B").as_deref(),
        Some("参加者B　ゲスト（名前は本人が入力）")
    );
    assert_eq!(
        label(cx, window, "request-参加者D").as_deref(),
        Some("参加者D　ログイン中のアカウント：参加者C")
    );
    click(cx, window, "let-in-参加者B");
    assert!(!is_shown(cx, window, "request-参加者B"));
    // The button went away with the line, and the keyboard goes on in the list.
    press(cx, window, "tab");
    press(cx, window, "tab");
    assert!(has_focus(cx, window, "let-in-参加者D"));
    click(cx, window, "refuse-参加者D");
    assert!(!is_shown(cx, window, "requests") && !is_shown(cx, window, "requests-notice"));
    let decision = |name: &str, let_in| EntryDecision {
        requests: vec![EntryRequestId(name.into())],
        let_in,
    };
    assert_eq!(
        *server.answered.borrow(),
        [decision("参加者B", true), decision("参加者D", false)]
    );
    assert_eq!(*mac.dock.borrow(), [1, 2, 1, 0]);
}

#[gpui_kit::test]
fn the_line_about_requests_comes_back_for_somebody_new(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    server.asks_to_come_in("参加者B", None);
    let (window, mac) = open_call(cx, &server);
    click(cx, window, "close-requests");
    wait(cx, 3);
    assert!(!is_shown(cx, window, "requests-notice"));
    server.asks_to_come_in("参加者C", None);
    wait(cx, 3);
    assert!(is_shown(cx, window, "requests-notice"));
    click(cx, window, "people");
    // Only those that somebody has seen are let in.
    server.asks_to_come_in("参加者D", None);
    click(cx, window, "let-in-all");
    assert_eq!(
        *server.answered.borrow(),
        [EntryDecision {
            requests: ["参加者B", "参加者C"]
                .map(|name| EntryRequestId(name.into()))
                .into(),
            let_in: true,
        }]
    );
    assert!(is_shown(cx, window, "request-参加者D"));
    assert_eq!(mac.dock.borrow().last(), Some(&1));

    // The number is about this call and goes with it.
    server.end_call(EndReason::WeLeft);
    assert!(is_shown(cx, window, "home-page"));
    assert_eq!(mac.dock.borrow().last(), Some(&0));
}

#[gpui_kit::test]
fn an_answer_that_does_not_arrive_can_be_given_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    server.set_guest_entry(GuestEntry::Ask);
    server.asks_to_come_in("参加者B", None);
    let (window, _mac) = open_call(cx, &server);
    click(cx, window, "people");
    server.fails(Question::Answer, Failure::Unreachable);
    click(cx, window, "let-in-参加者B");
    assert_eq!(
        label(cx, window, "answer-problem").as_deref(),
        Some("返事を送れませんでした。もう一度お試しください。")
    );
    server.answers_again(Question::Answer);
    click(cx, window, "let-in-参加者B");
    assert!(!is_shown(cx, window, "requests"));
    assert_eq!(server.answered.borrow().len(), 2);
}

/// Otherwise nobody can be there, or the server would refuse the question.
#[gpui_kit::test]
fn requests_are_only_followed_by_those_who_can_answer(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_call(cx, &server);
    wait(cx, 9);
    assert_eq!(server.times(Question::Requests), 0);
    server.set_guest_entry(GuestEntry::Ask);
    server.asks_to_come_in("参加者B", None);
    wait(cx, 3);
    assert!(is_shown(cx, window, "requests-notice"));
    server.set_role(Role::Invited);
    assert!(!is_shown(cx, window, "requests-notice"));
    assert_eq!(*mac.dock.borrow(), [1, 0]);
    let times = server.times(Question::Requests);
    wait(cx, 9);
    assert_eq!(server.times(Question::Requests), times);
}

#[gpui_kit::test]
fn the_settings_open_over_the_call(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.let_in_another("参加者B");
    let (window, mac) = open_call(cx, &server);
    click(cx, window, "more");
    click(cx, window, "more-settings");
    assert!(is_shown(cx, window, "settings-dialog"));
    // Keys that change the layout mean nothing here.
    press(cx, window, "2");
    assert!(is_on(cx, window, "grid"));
    click(cx, window, "guest-entry-ask");
    assert_eq!(server.guest_entry(), GuestEntry::Ask);
    click(cx, window, "copy-link");
    assert_eq!(*mac.copied.borrow(), [link("room")]);
    click(cx, window, "new-link");
    assert!(is_shown(cx, window, "new-link-question"));
    assert!(!is_shown(cx, window, "settings-dialog"));
    press(cx, window, "escape");
    assert!(is_shown(cx, window, "settings-dialog"));
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "settings-dialog"));
    press(cx, window, "2");
    assert!(is_on(cx, window, "stage"));

    click(cx, window, "people");
    click(cx, window, "copy-invite");
    assert_eq!(mac.copied.borrow().len(), 2);
    assert_eq!(mac.copied.borrow()[0], mac.copied.borrow()[1]);
    click(cx, window, "meeting-settings");
    click(cx, window, "settings-done");
    assert!(!is_shown(cx, window, "settings-dialog"));
    assert!(has_focus(cx, window, "meeting-settings"));
    assert!(is_shown(cx, window, "leave"));
}

#[gpui_kit::test]
fn the_settings_in_the_call_follow_the_role(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    let (window, _mac) = open_call(cx, &server);
    server.fails(Question::Meeting, Failure::Unreachable);
    click(cx, window, "people");
    click(cx, window, "meeting-settings");
    assert!(is_shown(cx, window, "dialog-problem"));
    server.answers_again(Question::Meeting);
    click(cx, window, "reload");
    assert!(is_shown(cx, window, "guest-entry-ask"));
    assert!(!is_shown(cx, window, "add-person"));
    server.set_role(Role::Invited);
    assert!(!is_shown(cx, window, "settings-dialog"));
    assert!(!is_shown(cx, window, "meeting-settings") && !is_shown(cx, window, "copy-invite"));
    click(cx, window, "more");
    assert!(!is_shown(cx, window, "more-settings"));
}

#[gpui_kit::test]
fn somebody_is_taken_out_of_the_call(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    for name in ["参加者B", "参加者C", "参加者D"] {
        server.let_in_another(name);
    }
    let (window, _mac) = open_call(cx, &server);
    click(cx, window, "people");
    click(cx, window, "remove-参加者B");
    assert!(is_shown(cx, window, "remove-question"));
    click(cx, window, "remove-cancel");
    assert!(!is_shown(cx, window, "remove-question"));

    // Guests come in freely, so they would be back a moment later. The box is ticked.
    click(cx, window, "remove-参加者B");
    assert!(is_on(cx, window, "remove-ask"));
    click(cx, window, "remove-ask");
    server.fails(Question::Remove, Failure::Unreachable);
    click(cx, window, "remove-confirm");
    assert!(is_shown(cx, window, "dialog-problem"));
    server.answers_again(Question::Remove);
    click(cx, window, "remove-confirm");
    assert!(!is_shown(cx, window, "remove-question"));
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("参加者Bさんを退出させました。")
    );
    click(cx, window, "remove-参加者C");
    click(cx, window, "remove-confirm");
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("参加者Cさんを退出させ、ゲストの参加を「リクエスト」に変えました。")
    );
    // From now on there is no box.
    click(cx, window, "remove-参加者D");
    assert!(!is_shown(cx, window, "remove-ask"));
    click(cx, window, "remove-confirm");
    let removal = |name: &str, guest_entry| RemovalRequest {
        participant_id: ParticipantId(name.into()),
        guest_entry,
    };
    assert_eq!(
        *server.removed.borrow(),
        [
            removal("参加者B", None),
            removal("参加者B", None),
            removal("参加者C", Some(GuestEntry::Ask)),
            removal("参加者D", None),
        ]
    );
    assert!(!is_shown(cx, window, "remove-参加者D"));
}

#[gpui_kit::test]
fn nobody_takes_out_somebody_above_them(cx: &mut TestAppContext) {
    for (own, allowed) in [
        (Role::Host, ["参加者C", "参加者D", "参加者F"].as_slice()),
        (Role::CoHost, &["参加者F"]),
        (Role::Invited, &[]),
        (Role::Guest, &[]),
    ] {
        let server = FakeServer::new(own);
        server.is_logged_in.set(true);
        if own != Role::Host {
            server.let_in_somebody("参加者B", Role::Host);
        }
        server.let_in_somebody("参加者C", Role::CoHost);
        server.let_in_somebody("参加者D", Role::Invited);
        server.let_in_another("参加者F");
        let (window, _mac) = open_call(cx, &server);
        click(cx, window, "people");
        for (id, name) in [
            ("remove-us", "us"),
            ("remove-参加者B", "参加者B"),
            ("remove-参加者C", "参加者C"),
            ("remove-参加者D", "参加者D"),
            ("remove-参加者F", "参加者F"),
        ] {
            let is_allowed = allowed.contains(&name);
            assert_eq!(is_shown(cx, window, id), is_allowed, "{own:?} {name}");
        }
    }
}

#[gpui_kit::test]
fn the_question_goes_with_the_person(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.let_in_another("参加者B");
    let (window, _mac) = open_call(cx, &server);
    click(cx, window, "people");
    click(cx, window, "remove-参加者B");
    server.call.send_modify(|call| {
        call.members.pop();
    });
    assert!(!is_shown(cx, window, "remove-question"));
    assert!(server.removed.borrow().is_empty());
}

#[gpui_kit::test]
fn buttons_follow_our_own_role(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Invited);
    let (window, _mac) = open_call(cx, &server);
    assert_eq!(
        label(cx, window, "own-role").as_deref(),
        Some("招待メンバー")
    );
    assert!(!is_shown(cx, window, "record"));
    server.set_role(Role::CoHost);
    assert!(is_shown(cx, window, "record"));
    assert_eq!(label(cx, window, "own-role").as_deref(), Some("共同ホスト"));
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("あなたの役割が「共同ホスト」に変わりました。")
    );
    // A server that says no role at all means the least one.
    server.set_role(Role::Guest);
    assert!(!is_shown(cx, window, "record"));
    assert_eq!(label(cx, window, "own-role").as_deref(), Some("ゲスト"));
}

/// The role with which somebody came in means nothing any more once it has changed.
#[gpui_kit::test]
fn every_button_goes_with_the_role(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    server.let_in_another("参加者B");
    server.let_in_somebody("参加者C", Role::Invited);
    server.asks_to_come_in("参加者D", None);
    let (window, _mac) = open_call(cx, &server);
    click(cx, window, "people");
    let mut check = |role: Role, expected: [bool; 6]| {
        server.set_role(role);
        wait(cx, 3);
        let buttons = [
            "record",
            "copy-invite",
            "meeting-settings",
            "let-in-参加者D",
            "remove-参加者B",
            "remove-参加者C",
        ];
        assert_eq!(
            buttons.map(|id| is_shown(cx, window, id)),
            expected,
            "{role:?}"
        );
        click(cx, window, "more");
        assert_eq!(
            is_shown(cx, window, "more-settings"),
            role.can_manage_entry()
        );
        press(cx, window, "escape");
    };
    check(Role::Host, [true; 6]);
    check(Role::Guest, [false; 6]);
    check(Role::CoHost, [true, true, true, true, true, false]);
    check(Role::Invited, [false; 6]);
    check(Role::Host, [true; 6]);

    // Also what is open already.
    server.set_recording(recording(RecordingMode::Audio, None));
    assert!(is_shown(cx, window, "recording"));
    click(cx, window, "recording");
    assert!(is_shown(cx, window, "record-stop"));
    server.set_role(Role::Invited);
    assert!(!is_shown(cx, window, "record-stop") && is_shown(cx, window, "recording-notice"));
    assert!(server.recorded.borrow().is_empty());
}

#[gpui_kit::test]
fn whoever_was_taken_out_does_not_slip_back_in(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.is_logged_in.set(true);
    let (window, _mac) = open_call(cx, &server);
    server.end_call(EndReason::Removed);
    // Also with a login the reason comes first, and the dashboard is one click away.
    assert!(is_shown(cx, window, "lobby") && is_shown(cx, window, "home"));
    let why = label(cx, window, "ending").unwrap();
    assert!(why.starts_with("会議から退出させられました。"), "{why}");
    settle(cx);
    click(cx, window, "join");
    assert!(server.rejoined.borrow().is_empty());
    assert_eq!(server.joined_as.borrow().len(), 2);
}

#[gpui_kit::test]
fn an_invited_person_logs_in_during_the_call(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    server.is_logged_in.set(false);
    let mac = Mac::new();
    let prefill = Prefill {
        name: Some("参加者E".into()),
        join_when_ready: true,
        ..with_link()
    };
    let window = open_app(cx, &server, &mac, prefill);
    assert_eq!(label(cx, window, "own-role").as_deref(), Some("ゲスト"));
    click(cx, window, "more");
    click(cx, window, "more-login");
    assert_eq!(mac.pages.borrow().len(), 1);
    assert!(is_shown(cx, window, "login-dialog") && is_shown(cx, window, "login-state"));
    // Whoever closes the dialog does not want it any more.
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "login-dialog") && !server.waits_for_browser());

    click(cx, window, "more");
    click(cx, window, "more-login");
    server.fails(Question::Identify, Failure::Unreachable);
    server.browser_logs_in();
    assert!(is_shown(cx, window, "dialog-problem"));
    server.answers_again(Question::Identify);
    click(cx, window, "identify-again");
    assert!(!is_shown(cx, window, "login-dialog"));
    assert_eq!(label(cx, window, "own-role").as_deref(), Some("共同ホスト"));
    assert!(is_shown(cx, window, "record") && is_shown(cx, window, "leave"));
    assert_eq!(server.joined_as.borrow().len(), 1);
    click(cx, window, "more");
    assert!(!is_shown(cx, window, "more-login"));
}

#[gpui_kit::test]
fn an_account_without_a_place_stays_a_guest(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new();
    let prefill = Prefill {
        name: Some("参加者E".into()),
        join_when_ready: true,
        ..with_link()
    };
    let window = open_app(cx, &server, &mac, prefill);
    click(cx, window, "more");
    click(cx, window, "more-login");
    server.browser_logs_in();
    let why = label(cx, window, "not-invited").unwrap();
    assert!(
        why.starts_with("参加者Aさんは、このミーティングに招待されていません。"),
        "{why}"
    );
    assert_eq!(
        label(cx, window, "login").as_deref(),
        Some("別のアカウントでログイン")
    );
    click(cx, window, "login-close");
    assert!(!is_shown(cx, window, "login-dialog") && is_shown(cx, window, "leave"));
}

/// Whoever left knows why. Everybody else has to read it.
#[gpui_kit::test]
fn a_call_leads_back_to_where_it_makes_sense(cx: &mut TestAppContext) {
    for reason in [
        EndReason::RoomClosed,
        EndReason::JoinedElsewhere,
        EndReason::ConnectionLost,
    ] {
        let server = FakeServer::new(Role::Host);
        let (window, _mac) = open_call(cx, &server);
        server.end_call(reason);
        assert_eq!(
            label(cx, window, "ending").as_deref(),
            Some(room::explain(reason))
        );
        click(cx, window, "home");
        assert!(is_shown(cx, window, "home-page"));
    }
}

/// 640 x 480 with the title bar.
#[gpui_kit::test]
fn everything_can_be_reached_in_the_smallest_window(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    for name in ["参加者B", "参加者C", "参加者D"] {
        server.let_in_another(name);
    }
    server.asks_to_come_in("参加者F", None);
    let (window, _mac) = open_call(cx, &server);
    cx.simulate_window_resize(window, size(px(640.), px(448.)));
    click(cx, window, "show-requests");
    for id in [
        "copy-invite",
        "meeting-settings",
        "close-panel",
        "let-in-参加者F",
    ] {
        assert!(is_visible(cx, window, id), "{id}");
    }
    click(cx, window, "meeting-settings");
    let place = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).bounds()
        })
        .unwrap()
    };
    let dialog = place(cx, "settings-dialog");
    assert!(
        dialog.top() >= px(0.) && dialog.bottom() <= px(448.),
        "{dialog:?}"
    );
    // Backwards through the dialog, which the keyboard does not leave. The button at the foot stays where it is
    // while the rest moves into sight.
    let done = place(cx, "settings-done");
    for id in [
        "settings-done",
        "recording-access-hosts",
        "add-person",
        "guest-entry-ask",
        "new-link",
        "copy-link",
        "invite-link",
        "close-dialog",
        "settings-done",
    ] {
        press(cx, window, "shift-tab");
        assert!(has_focus(cx, window, id), "{id}");
        assert!(is_visible(cx, window, id), "{id}");
        assert_eq!(place(cx, "settings-done"), done);
    }
}

/// It is the last one in the list, and the smallest window has room for two.
#[gpui_kit::test]
fn the_newest_request_can_always_be_seen(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    let (window, _mac) = open_call(cx, &server);
    cx.simulate_window_resize(window, size(px(640.), px(448.)));
    let names = ["参加者B", "参加者C", "参加者D", "参加者E"];
    for name in names {
        server.asks_to_come_in(name, None);
    }
    wait(cx, 3);
    click(cx, window, "show-requests");
    for id in ["let-in-参加者E", "refuse-参加者E", "let-in-参加者D"] {
        assert!(is_visible(cx, window, id), "{id}");
    }
    assert!(!is_visible(cx, window, "let-in-参加者B"));

    // One more comes while the list is open. It stays where it is, so that nobody presses the wrong button, and
    // the line above it leads there.
    server.asks_to_come_in("参加者F", Some("参加者C"));
    wait(cx, 3);
    assert!(is_visible(cx, window, "let-in-参加者E") && !is_visible(cx, window, "let-in-参加者F"));
    click(cx, window, "show-requests");
    assert!(is_visible(cx, window, "let-in-参加者F"));

    // The keyboard gets to all of them, from the first one on.
    for _ in ["close-panel", "let-in-all", "refuse-all"] {
        press(cx, window, "tab");
    }
    for name in names {
        for what in ["let-in", "refuse"] {
            press(cx, window, "tab");
            let id = &*Box::leak(format!("{what}-{name}").into_boxed_str());
            assert!(has_focus(cx, window, id), "{id}");
            assert!(is_visible(cx, window, id), "{id}");
        }
    }

    // Where everything fits, nothing moves.
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    server.requests.borrow_mut().truncate(2);
    wait(cx, 3);
    server.asks_to_come_in("参加者D", None);
    wait(cx, 3);
    click(cx, window, "show-requests");
    assert!(is_visible(cx, window, "let-in-all") && is_visible(cx, window, "let-in-参加者D"));
}

/// As `main` opens it, on a screen that is high enough.
#[gpui_kit::test]
fn the_first_window_shows_all_of_the_lobby_and_the_dashboard(cx: &mut TestAppContext) {
    const LONG: &str =
        "来年度のホーム画面リニューアルに向けた先行公開の対象と日程を決める臨時の打ち合わせ";
    type Act = fn(&FakeServer, AnyWindowHandle, &mut TestAppContext);
    let states: [(&str, Option<EndReason>, Act); 8] = [
        ("nothing yet", None, |_, _, _| {}),
        (
            "taken out, and no login",
            Some(EndReason::Removed),
            |server, window, cx| {
                server.set_recording(recording(RecordingMode::Video, None));
                click(cx, window, "login");
                server.browser_fails(Failure::LoginTooLate);
                wait(cx, 5);
            },
        ),
        ("joining fails", None, |server, window, cx| {
            server.set_recording(recording(RecordingMode::Video, None));
            server.fails(Question::Join, CallError::Other.into());
            click(cx, window, "login");
            server.browser_fails(Failure::LoginTooLate);
            wait(cx, 5);
            click(cx, window, "join");
        }),
        ("waiting for long", None, |server, window, cx| {
            server.set_guest_entry(GuestEntry::Ask);
            wait(cx, 5);
            click(cx, window, "ask");
            wait(cx, 200);
        }),
        (
            "waiting without a connection",
            None,
            |server, window, cx| {
                server.set_guest_entry(GuestEntry::Ask);
                wait(cx, 5);
                click(cx, window, "ask");
                wait(cx, 200);
                server.fails(Question::Check, Failure::Unreachable);
                wait(cx, 5);
            },
        ),
        ("let in, and joining fails", None, |server, window, cx| {
            server.set_guest_entry(GuestEntry::Ask);
            server.entry.set(EntryAnswer::LetIn {
                recording_active: true,
            });
            wait(cx, 5);
            click(cx, window, "ask");
            wait(cx, 5);
            server.fails(Question::Join, CallError::Other.into());
            click(cx, window, "join");
        }),
        ("refused, and no login", None, |server, window, cx| {
            server.set_guest_entry(GuestEntry::Ask);
            server.entry.set(EntryAnswer::Refused);
            click(cx, window, "login");
            server.browser_fails(Failure::LoginTooLate);
            wait(cx, 5);
            click(cx, window, "ask");
            wait(cx, 200);
        }),
        (
            "closed, and no login",
            Some(EndReason::Removed),
            |server, window, cx| {
                server.set_guest_entry(GuestEntry::Closed);
                wait(cx, 5);
                click(cx, window, "login");
                server.browser_fails(Failure::LoginTooLate);
            },
        ),
    ];
    for (state, ended, act) in states {
        let server = FakeServer::new(Role::Guest);
        server.set_title(LONG);
        let prefill = Prefill {
            name: Some("参加者E".into()),
            ended,
            ..with_link()
        };
        let window = open_first(cx, &server, &Mac::new(), prefill);
        act(&server, window, cx);
        let hidden = scrolls_by(cx, window, "lobby", "title");
        assert_eq!(hidden, px(0.), "{state}");
    }

    let server = FakeServer::new(Role::Host);
    server.set_title(LONG);
    for number in 1..=4 {
        let id = format!("another-{number}");
        let another = meeting(&id, "進捗の共有", Role::Host, GuestEntry::Ask);
        server.meetings.borrow_mut().push(another);
    }
    let mac = Mac::with_login(cx);
    let window = open_first(cx, &server, &mac, Prefill::default());
    click(cx, window, "link");
    type_text(cx, window, "リンクではない");
    click(cx, window, "join-by-link");
    server.fails(Question::Meetings, Failure::Unreachable);
    wait(cx, 10);
    assert_eq!(scrolls_by(cx, window, "home-page", "new-meeting"), px(0.));
}

fn open_first(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    mac: &Mac,
    prefill: Prefill,
) -> AnyWindowHandle {
    let (backend, outside) = (server.clone(), mac.outside.clone());
    let (window, _frame) = open(cx, |window, cx| {
        let app = cx.new(|cx| AppView::new(backend, outside, prefill, window, cx));
        cx.new(|_| frame::Frame::new(app))
    });
    cx.simulate_window_resize(window, frame::first_size());
    cx.run_until_parked();
    window
}

/// How far `inside` moves when somebody scrolls the page to its end.
fn scrolls_by(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    page: &'static str,
    inside: &'static str,
) -> Pixels {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let before = window.find(inside).bounds().top();
        let far = ScrollDelta::Pixels(point(px(0.), px(-5000.)));
        window.scroll(page, far, cx);
        window.render_frame(cx);
        before - window.find(inside).bounds().top()
    })
    .unwrap()
}

/// A run in the background must not touch what belongs to the person in front of this Mac.
#[gpui_kit::test]
fn copying_reaches_the_clipboard_only_for_somebody_in_front(cx: &mut TestAppContext) {
    let server = "http://127.0.0.1:8787".parse().unwrap();
    let copy = |outside: Outside, cx: &mut TestAppContext| {
        cx.update(|cx| (outside.copy)("https://meet.example.com/join/room".into(), cx));
        cx.read_from_clipboard().and_then(|item| item.text())
    };
    assert_eq!(copy(Outside::in_background(), cx), None);
    assert_eq!(
        copy(Outside::of_this_mac(&server), cx).as_deref(),
        Some("https://meet.example.com/join/room")
    );
}
