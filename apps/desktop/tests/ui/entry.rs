//! The way into a call and out of it: the link, the page before joining, asking to come in, coming back, and the page
//! after the call.

use std::rc::Rc;
use std::time::Duration;

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::LostCall;
use clowdermeet_desktop::call::{
    CallError, Camera, Choices, Command, Connection, DeviceId, DeviceKind, EndReason, MediaFailure,
    Microphone, PreviewState,
};
use clowdermeet_desktop::permission::Permission;
use clowdermeet_desktop::ui::{Prefill, words};
use clowdermeet_protocol::{
    EntryAnswer, ErrorCode, GuestEntry, RecordingAccess, RecordingMode, RecordingState,
    RequestToken, Role, TextService, TextServices,
};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, ClipboardItem, EntityInputHandler as _, Pixels, TestAppContext, px, size,
};

use super::support::devices::device;
use super::support::fake::transcripts::{service, services};
use super::support::fake::{FakeServer, Question, access, link};
use super::support::mac::Mac;
use super::*;

#[gpui_kit::test]
fn a_japanese_name_is_composed_converted_and_committed(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, prejoin) = open_prejoin(cx, &server);
    click(cx, window, "name");
    let name = prejoin.read_with(cx, |prejoin, _| prejoin.name_input().clone());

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
    let (window, prejoin) = open_prejoin(cx, &server);
    click(cx, window, "name");
    let name = prejoin.read_with(cx, |prejoin, _| prejoin.name_input().clone());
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
    let (window, prejoin) = open_prejoin(cx, &server);
    click(cx, window, "name");
    let name = prejoin.read_with(cx, |prejoin, _| prejoin.name_input().clone());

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
    let (window, prejoin) = open_prejoin_with(cx, &server, prefill);
    let name = prejoin.read_with(cx, |prejoin, _| prejoin.name_input().clone());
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
    let (window, prejoin) = open_prejoin(cx, &server);
    click(cx, window, "name");
    let name = prejoin.read_with(cx, |prejoin, _| prejoin.name_input().clone());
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
    let (window, _prejoin) = open_prejoin(cx, &server);
    assert!(!is_shown(cx, window, "recording-warning"));
    server.set_recording(recording(RecordingMode::Audio, None));
    cx.executor().advance_clock(Duration::from_secs(5));
    assert!(is_shown(cx, window, "recording-warning"));
}

const MAY_GO: &str = "録画した音声、発言の文章、参加者の名前、ミーティングの名前は、発言録と要約を作るために、\
                      外部のサービス（ElevenLabs、Anthropic）へ送られることがあります。";

/// The most important rule about the services: nobody comes into a recording without reading where it may go.
#[gpui_kit::test]
fn whoever_joins_a_recording_reads_where_it_may_go(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.set_text_services(Some(services()));
    let (window, _prejoin) = open_prejoin(cx, &server);
    let warning = |cx: &mut TestAppContext| label(cx, window, "recording-warning");
    // As long as nothing is recorded, nothing goes anywhere.
    assert_eq!(warning(cx), None);
    server.set_recording(recording(RecordingMode::Audio, None));
    wait(cx, 5);
    let recorded = Failure::Recorded.to_string();
    assert_eq!(warning(cx), Some(format!("{recorded}{MAY_GO}")));

    let whisper = TextService {
        name: "Whisper".into(),
        outside: false,
    };
    let inside = TextServices {
        speech: whisper,
        summary: None,
    };
    for services in [Some(inside), None] {
        server.set_text_services(services);
        wait(cx, 5);
        assert_eq!(warning(cx).as_ref(), Some(&recorded));
    }
}

/// 参加者E looks at the page before joining.
fn open_with_name(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> AnyWindowHandle {
    let prefill = Prefill {
        name: Some("参加者E".into()),
        ..with_link()
    };
    open_app(cx, server, &Mac::new(cx), prefill)
}

/// The same stood on the page before, but in a small window nobody has to pass it there.
#[gpui_kit::test]
fn whoever_joins_a_recorded_call_reads_once_more_where_it_may_go(cx: &mut TestAppContext) {
    let reads_and_closes = |cx: &mut TestAppContext, window| {
        assert!(is_shown(cx, window, "leave"));
        assert_eq!(label(cx, window, "told-notice").as_deref(), Some(MAY_GO));
        click(cx, window, "close-told");
        assert!(!is_shown(cx, window, "told-notice"));
    };
    let open = |cx: &mut TestAppContext, begins_before: bool| {
        let server = FakeServer::new(Role::Guest);
        server.set_text_services(Some(services()));
        if begins_before {
            server.set_recording(recording(RecordingMode::Audio, None));
        }
        let window = open_with_name(cx, &server);
        assert_eq!(is_shown(cx, window, "recording-warning"), begins_before);
        (window, server)
    };
    let (window, server) = open(cx, true);
    click(cx, window, "join");
    reads_and_closes(cx, window);
    // They have read of these services only.
    server.set_text_services(Some(TextServices {
        speech: service("Microsoft Azure"),
        summary: None,
    }));
    assert!(is_shown(cx, window, "told-notice"));

    // The page says it after the first press, which did not lead into the call.
    let (window, server) = open(cx, false);
    server.set_recording(recording(RecordingMode::Audio, None));
    click(cx, window, "join");
    let warning = label(cx, window, "recording-warning").unwrap();
    assert!(warning.ends_with(MAY_GO), "{warning}");
    click(cx, window, "join");
    reads_and_closes(cx, window);

    // The page had nothing to say.
    let (window, server) = open(cx, false);
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
    assert!(!is_shown(cx, window, "told-notice"));
    server.set_recording(recording(RecordingMode::Audio, None));
    reads_and_closes(cx, window);
}

/// Also whoever is brought in without pressing anything, and whoever comes back by themselves after closing it.
#[gpui_kit::test]
fn whoever_comes_into_a_recorded_call_by_themselves_reads_it_too(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.set_text_services(Some(services()));
    server.set_recording(recording(RecordingMode::Audio, None));
    let (window, _mac) = open_room(cx, &server);
    assert!(is_shown(cx, window, "told-notice"));

    let window = open_with_name(cx, &server);
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
    click(cx, window, "close-told");
    assert!(!is_shown(cx, window, "told-notice"));
    loses_the_connection(cx, &server);
    wait(cx, 3);
    assert!(is_shown(cx, window, "leave"));
    assert!(is_shown(cx, window, "told-notice"));
}

#[gpui_kit::test]
fn an_unknown_link_cannot_be_joined(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.fails(Question::Invite, Failure::Refused(ErrorCode::NotFound));
    let (window, _prejoin) = open_prejoin(cx, &server);
    link_is_unusable(cx, window);
    // Perhaps the server was wrong.
    server.answers_again(Question::Invite);
    click(cx, window, "check-again");
    assert!(is_shown(cx, window, "join"));
}

fn link_is_unusable(cx: &mut TestAppContext, window: AnyWindowHandle) {
    assert_eq!(
        label(cx, window, "title").as_deref(),
        Some("この招待リンクは使えません")
    );
    assert_eq!(
        label(cx, window, "invite-problem").as_deref(),
        Some(words::entry::LINK_UNUSABLE)
    );
    for id in ["name", "join", "ask"] {
        assert!(!is_shown(cx, window, id), "{id}");
    }
}

/// Nobody knows then whether the link works. The page goes on asking.
#[gpui_kit::test]
fn a_link_that_could_not_be_checked_is_looked_at_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.fails(Question::Invite, Failure::Unreachable);
    let (window, _prejoin) = open_prejoin(cx, &server);
    assert_eq!(
        label(cx, window, "title").as_deref(),
        Some("招待を確認できませんでした")
    );
    assert_eq!(
        label(cx, window, "invite-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::Invite);
    wait(cx, 5);
    assert!(is_shown(cx, window, "join") && has_focus(cx, window, "name"));

    // Whoever fills in the form keeps it while the server is away.
    type_text(cx, window, "参加者E");
    server.fails(Question::Invite, Failure::Unreachable);
    wait(cx, 5);
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

#[gpui_kit::test]
fn a_link_is_looked_at_before_anything_else(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.never_answers(Question::Invite);
    let mac = Mac::with_login(cx);
    let window = open_app(cx, &server, &mac, with_link());
    assert_eq!(
        label(cx, window, "title").as_deref(),
        Some("招待を確認しています")
    );
    assert!(!mac.devices.is_measuring() && mac.devices.previewed.borrow().is_empty());
    click(cx, window, "home");
    assert!(is_shown(cx, window, "home-page"));
}

/// That shows without the server, and is told in the same words.
#[gpui_kit::test]
fn a_link_that_was_broken_off_cannot_be_joined(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let whole = link("room");
    let prefill = Prefill {
        link: whole[..whole.len() - 1].into(),
        name: Some("参加者E".into()),
        join_when_ready: true,
        ..Default::default()
    };
    let window = open_app(cx, &server, &Mac::new(cx), prefill);
    cx.run_until_parked();
    link_is_unusable(cx, window);
    click(cx, window, "check-again");
    link_is_unusable(cx, window);
    assert_eq!(server.times(Question::Invite), 0);
    assert!(server.joined_as.borrow().is_empty());
}

#[gpui_kit::test]
fn whoever_forgets_the_name_is_asked_for_it(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, prejoin) = open_prejoin(cx, &server);
    let name = prejoin.read_with(cx, |prejoin, _| prejoin.name_input().clone());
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
fn the_keyboard_moves_a_low_page(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.fails(Question::Invite, Failure::Unreachable);
    let prefill = Prefill {
        problem: Some(words::entry::AWAY_TOO_LONG.into()),
        ..with_link()
    };
    let (window, _prejoin) = open_prejoin_with(cx, &server, prefill);
    // The smallest window without its title bar.
    cx.simulate_window_resize(window, size(px(640.), px(448.)));
    server.answers_again(Question::Invite);
    click(cx, window, "check-again");
    // The name comes into view, because the keyboard goes there.
    assert!(is_visible(cx, window, "name") && !is_visible(cx, window, "join"));
    type_text(cx, window, "参加者E");
    for id in ["device-settings", "join"] {
        press(cx, window, "tab");
        assert!(has_focus(cx, window, id), "{id}");
        assert!(is_visible(cx, window, id), "{id}");
    }
    press(cx, window, "enter");
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

#[gpui_kit::test]
fn whoever_leaves_can_join_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "leave");
    assert_eq!(server.next_command(), Some(Command::Leave));
    server.end_call(EndReason::WeLeft);
    assert!(!is_shown(cx, window, "leave"));
    assert_eq!(
        label(cx, window, "title").as_deref(),
        Some(words::entry::ended::LEFT)
    );

    // Link and name are still there.
    click(cx, window, "join-again");
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者E", "参加者E"]);
}

/// By itself, and without another press.
#[gpui_kit::test]
fn whoever_lost_the_connection_comes_back_as_the_same_participant(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    for microphone in [Microphone::On, Microphone::Muted] {
        server.call.send_modify(|call| call.microphone = microphone);
        server.fails(Question::Rejoin, Failure::Unreachable);
        loses_the_connection(cx, &server);
        assert!(is_shown(cx, window, "returning-page"));
        assert!(!is_shown(cx, window, "leave"));
        assert_eq!(
            label(cx, window, "page-text"),
            Some(words::entry::returning::trying_again(
                &Failure::Unreachable.to_string()
            ))
        );
        server.answers_again(Question::Rejoin);
        wait(cx, 3);
        assert!(is_shown(cx, window, "leave"));
    }
    // Twice each time. They must not be on air if they were not.
    let microphones: Vec<bool> = server
        .rejoined
        .borrow()
        .iter()
        .map(|lost| lost.choices.microphone)
        .collect();
    assert_eq!(microphones, [true, true, false, false]);
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

/// Also if it did not work: it may work the next time, and then somebody who had muted themselves would be on air.
#[gpui_kit::test]
fn whoever_comes_back_has_on_what_they_wanted_to_have_on(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    let microphones = [
        (Microphone::On, true),
        (Microphone::Muted, false),
        (Microphone::Undecided, true),
        (Microphone::Unsent { muted: false }, true),
        (Microphone::Unsent { muted: true }, false),
        (Microphone::Unavailable { muted: false }, true),
        (Microphone::Unavailable { muted: true }, false),
    ];
    let cameras = [
        (Camera::Off, false),
        (Camera::Opening, true),
        (Camera::On, true),
        (Camera::Refused, false),
    ];
    for (microphone, is_on) in microphones {
        for (camera, is_seen) in cameras {
            server.call.send_modify(|call| {
                call.microphone = microphone;
                call.camera = camera;
            });
            cx.run_until_parked();
            loses_the_connection(cx, &server);
            wait(cx, 3);
            assert!(is_shown(cx, window, "leave"));
            let rejoined = server.rejoined.borrow();
            let choices = &rejoined.last().unwrap().choices;
            assert_eq!(
                (choices.microphone, choices.camera),
                (is_on, is_seen),
                "{microphone:?} {camera:?}"
            );
        }
    }
}

/// The call is gone, and the next one would work.
fn loses_the_connection(cx: &mut TestAppContext, server: &FakeServer) {
    server.end_call(EndReason::ConnectionLost);
    cx.run_until_parked();
    server
        .call
        .send_modify(|call| call.connection = Connection::Online);
}

#[gpui_kit::test]
fn whoever_has_no_place_any_more_joins_anew(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    server.fails(Question::Rejoin, Failure::Refused(ErrorCode::Unauthorized));
    loses_the_connection(cx, &server);
    assert!(is_shown(cx, window, "prejoin"));
    assert_eq!(
        label(cx, window, "came-with"),
        Some(Failure::Refused(ErrorCode::Unauthorized).to_string())
    );
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
    assert_eq!(server.rejoined.borrow().len(), 1);
    assert_eq!(*server.joined_as.borrow(), ["参加者E", "参加者E"]);
}

/// Nobody who has slept for an hour expects to be heard in a meeting. No timer goes on meanwhile.
#[gpui_kit::test]
fn after_a_long_sleep_nobody_is_on_air(cx: &mut TestAppContext) {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Slept {
        InTheCall,
        /// Without a connection, which is there again before the clock is looked at.
        Reconnecting,
        /// Between two tries.
        Returning,
        /// The answer comes when the Mac is awake again.
        AboutToReturn,
        /// The same for somebody who had just pressed the button.
        AboutToJoin,
    }
    use Slept::*;
    for slept in [
        InTheCall,
        Reconnecting,
        Returning,
        AboutToReturn,
        AboutToJoin,
    ] {
        let server = FakeServer::new(Role::Host);
        let mac = Mac::with_login(cx);
        let window = open_app(cx, &server, &mac, with_link());
        let connection = |now| server.call.send_modify(|call| call.connection = now);
        server.is_connected.send_replace(slept != AboutToJoin);
        click(cx, window, "join");
        match slept {
            InTheCall => assert!(is_shown(cx, window, "leave")),
            Reconnecting => {
                connection(Connection::Reconnecting);
                assert!(is_shown(cx, window, "connection-notice"));
            }
            Returning => {
                server.fails(Question::Rejoin, Failure::Unreachable);
                loses_the_connection(cx, &server);
                assert!(is_shown(cx, window, "returning-page"));
                server.answers_again(Question::Rejoin);
            }
            AboutToReturn => {
                server.is_connected.send_replace(false);
                loses_the_connection(cx, &server);
                assert!(is_shown(cx, window, "returning-page") && server.waits_to_come_in());
            }
            AboutToJoin => assert!(server.waits_to_come_in()),
        }
        let tries = server.rejoined.borrow().len();
        mac.sleep(Duration::from_secs(10 * 60));
        match slept {
            InTheCall | Returning => wait(cx, 3),
            Reconnecting => connection(Connection::Online),
            AboutToReturn | AboutToJoin => {
                server.is_connected.send_replace(true);
            }
        }
        assert!(is_shown(cx, window, "prejoin"), "{slept:?}");
        assert_eq!(
            label(cx, window, "came-with").as_deref(),
            Some(words::entry::AWAY_TOO_LONG),
            "{slept:?}"
        );
        assert_eq!(server.rejoined.borrow().len(), tries);
        // Not only the page is another one: the others do not hear anybody either.
        assert!(server.is_left(), "{slept:?}");
        // Whoever is there again joins anew.
        click(cx, window, "join");
        assert!(is_shown(cx, window, "leave"), "{slept:?}");
        assert_eq!(server.rejoined.borrow().len(), tries);
    }
}

/// In the call it counts how long nobody was there, and not how long the call has been going on.
#[gpui_kit::test]
fn a_short_sleep_changes_nothing(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_call(cx, &server);
    for connection in [Connection::Reconnecting, Connection::Online] {
        mac.sleep(Duration::from_secs(4 * 60));
        server.call.send_modify(|call| call.connection = connection);
        cx.run_until_parked();
        assert!(is_shown(cx, window, "leave"), "{connection:?}");
        wait(cx, 1);
    }
    mac.sleep(Duration::from_secs(4 * 60));
    wait(cx, 1);
    assert!(is_shown(cx, window, "leave") && !server.is_left());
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
        choices: Choices::default(),
        stay: None,
    };
    assert_eq!(*server.rejoined.borrow(), [access.clone(), access]);
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

#[gpui_kit::test]
fn another_name_makes_another_participant(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let prefill = Prefill {
        lost: Some(LostCall {
            access: access(),
            choices: Choices::default(),
            stay: None,
        }),
        ..with_link()
    };
    let (window, prejoin) = open_prejoin_with(cx, &server, prefill);
    let name = prejoin.read_with(cx, |prejoin, _| prejoin.name_input().clone());
    click(cx, window, "name");
    with_ime(cx, window, &name, |ime, cx| ime.commit_text("参加者B", cx));
    click(cx, window, "join");
    assert!(server.rejoined.borrow().is_empty());
    assert_eq!(*server.joined_as.borrow(), ["参加者B"]);
}

#[gpui_kit::test]
fn a_call_that_is_over_before_the_room_is_shown_leads_to_the_page_after_it(
    cx: &mut TestAppContext,
) {
    let server = FakeServer::new(Role::Guest);
    server.end_call(EndReason::RoomClosed);
    let (window, _meeting) = open_room(cx, &server);
    assert!(is_shown(cx, window, "ended-page"));
    assert!(!is_shown(cx, window, "leave"));
}

#[gpui_kit::test]
fn logging_in_with_a_link_shows_the_place_in_the_meeting(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    server.is_logged_in.set(false);
    server.set_guest_entry(GuestEntry::Ask);
    let window = open_app(cx, &server, &Mac::new(cx), with_link());
    assert!(is_shown(cx, window, "ask") && !is_shown(cx, window, "join"));
    click(cx, window, "login");
    log_in_by_browser(cx, window, &server);
    // Still here, with the name of the account, and nobody has to be asked.
    assert!(is_shown(cx, window, "logged-in-as"));
    cx.run_until_parked();
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者A"]);
    assert!(server.asked_as.borrow().is_empty());
}

#[gpui_kit::test]
fn a_name_that_somebody_has_typed_stays_when_they_log_in(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.is_logged_in.set(false);
    let window = open_app(cx, &server, &Mac::new(cx), with_link());
    type_text(cx, window, "参加者E");
    click(cx, window, "login");
    log_in_by_browser(cx, window, &server);
    cx.run_until_parked();
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

#[gpui_kit::test]
fn the_name_follows_the_account_until_somebody_types(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let mac = Mac::with_login(cx);
    let shared = cx.update(|cx| shared(&server, &mac, cx));
    let login = shared.login.clone();
    let (window, prejoin) = open(cx, |window, cx| {
        cx.new(|cx| Prejoin::new(with_link(), shared, window, cx))
    });
    let name = prejoin.read_with(cx, |prejoin, _| prejoin.name_input().clone());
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
    server.set_text_services(Some(services()));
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
    let warning = label(cx, window, "recording-warning").unwrap();
    assert!(warning.ends_with(MAY_GO), "{warning}");
    assert_eq!(server.times(Question::Call), 0);
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
    // Here once more, as for everybody who comes into a recording.
    assert!(is_shown(cx, window, "told-notice"));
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

    // Whoever has been in the call comes back to it without a press.
    server.fails(Question::Rejoin, Failure::Unreachable);
    loses_the_connection(cx, &server);
    server.answers_again(Question::Rejoin);
    wait(cx, 3);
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
    cx.run_until_parked();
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
            Role::Guest => Mac::new(cx),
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
    log_in_by_browser(cx, window, &server);
    cx.run_until_parked();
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
    let window = open_app(cx, &server, &Mac::new(cx), prefill);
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
    server.set_guest_entry(GuestEntry::Ask);
    server.fails(Question::Rejoin, Failure::Refused(ErrorCode::MustAsk));
    loses_the_connection(cx, &server);
    // The page says by itself how that stands.
    assert!(!is_shown(cx, window, "came-with"));
    click(cx, window, "ask");
    assert_eq!(*server.asked_as.borrow(), ["参加者E"]);
    assert_eq!(server.rejoined.borrow().len(), 1);
}

#[gpui_kit::test]
fn whoever_was_taken_out_does_not_slip_back_in(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.is_logged_in.set(true);
    let (window, _mac) = open_call(cx, &server);
    server.end_call(EndReason::Removed);
    assert_eq!(
        label(cx, window, "title").as_deref(),
        Some(words::entry::ended::REMOVED)
    );
    click(cx, window, "join-again");
    click(cx, window, "join");
    assert!(server.rejoined.borrow().is_empty());
    assert_eq!(server.joined_as.borrow().len(), 2);
}

/// 参加者E with the link and these devices, in a window without room for the settings.
fn open_with_devices(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    mac: &Mac,
) -> AnyWindowHandle {
    let prefill = Prefill {
        name: Some("参加者E".into()),
        ..with_link()
    };
    let window = open_app(cx, server, mac, prefill);
    assert!(is_shown(cx, window, "join"));
    if is_shown(cx, window, "devices") {
        click(cx, window, "device-settings");
    }
    window
}

/// How much of the meter is lit.
fn metered(cx: &mut TestAppContext, window: AnyWindowHandle) -> f64 {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let level = window.find("level").numeric_value();
        level.expect("a meter has a value")
    })
    .unwrap()
}

#[gpui_kit::test]
fn microphone_camera_and_devices_go_along_into_the_call(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    let window = open_with_devices(cx, &server, &mac);
    assert_eq!(
        label(cx, window, "microphone").as_deref(),
        Some("マイクをオフ")
    );
    assert_eq!(label(cx, window, "camera").as_deref(), Some("カメラをオン"));
    click(cx, window, "microphone");
    click(cx, window, "device-settings");
    click(cx, window, "device-camera");
    click(cx, window, "device-1");
    assert_eq!(
        label(cx, window, "device-camera").as_deref(),
        Some("カメラ：外付けカメラ")
    );
    // Choosing one does not switch it on.
    assert!(mac.devices.previewed.borrow().is_empty());
    click(cx, window, "camera");
    let external = device("外付けカメラ").id;
    assert_eq!(
        *mac.devices.previewed.borrow(),
        std::slice::from_ref(&external)
    );

    click(cx, window, "join");
    // The call could not open the camera yet.
    assert!(mac.devices.is_previewing() && server.joined_as.borrow().is_empty());
    mac.devices.close_cameras();
    assert!(!mac.devices.is_previewing());
    assert!(is_shown(cx, window, "leave"));
    let choices = server.choices.borrow()[0].clone();
    assert!(!choices.microphone && choices.camera);
    assert_eq!(*choices.devices.get(DeviceKind::Camera), external);
    assert_eq!(
        *choices.devices.get(DeviceKind::Microphone),
        DeviceId::OfTheSystem
    );

    // The next meeting begins with these devices, and with what is on by default.
    server.end_call(EndReason::WeLeft);
    cx.run_until_parked();
    click(cx, window, "join-again");
    assert_eq!(label(cx, window, "camera").as_deref(), Some("カメラをオン"));
    click(cx, window, "join");
    let choices = server.choices.borrow()[1].clone();
    assert!(choices.microphone && !choices.camera);
    assert_eq!(*choices.devices.get(DeviceKind::Camera), external);
}

#[gpui_kit::test]
fn whoever_mutes_themselves_while_it_connects_is_not_on_air(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    let window = open_with_devices(cx, &server, &mac);
    click(cx, window, "camera");
    click(cx, window, "join");
    assert_eq!(
        label(cx, window, "join").as_deref(),
        Some("接続しています…")
    );
    click(cx, window, "microphone");
    click(cx, window, "camera");
    // Nothing is opened that the call is about to have.
    assert_eq!(mac.devices.previewed.borrow().len(), 1);
    server.is_connected.send_replace(false);
    mac.devices.close_cameras();
    cx.run_until_parked();
    // The camera of this page is closed only now, so the call begins with what they want now.
    assert!(server.waits_to_come_in());
    let on = |choices: Choices| (choices.microphone, choices.camera);
    assert_eq!(on(server.choices.borrow()[0].clone()), (false, false));
    // From here on they are on the way, and nothing may be on air before the call hears of it.
    for microphone in [true, false] {
        click(cx, window, "microphone");
        assert_eq!(on(server.choices_now()), (microphone, false));
    }
    click(cx, window, "device-settings");
    click(cx, window, "device-microphone");
    click(cx, window, "device-1");
    let external = device("外付けマイク").id;
    assert_eq!(server.choices_now().devices.microphone, external);
    server.is_connected.send_replace(true);
    assert!(is_shown(cx, window, "leave"));
    assert_eq!(on(server.choices_now()), (false, false));
}

#[gpui_kit::test]
fn a_camera_that_does_not_open_says_why(cx: &mut TestAppContext) {
    let reasons = [
        (
            MediaFailure::NotFound,
            "カメラが見つかりません。機器の接続を確認してください。",
        ),
        (
            MediaFailure::InUse,
            "カメラを使えません。ほかのアプリが使用中かもしれません。",
        ),
        (MediaFailure::Other, "カメラを使えませんでした。"),
        (
            MediaFailure::Denied,
            "カメラの使用が許可されていません。システム設定の「プライバシーとセキュリティ」で許可してから、もう一度オンにしてください。",
        ),
    ];
    for (failure, text) in reasons {
        let server = FakeServer::new(Role::Guest);
        let mac = Mac::new(cx);
        let window = open_with_devices(cx, &server, &mac);
        mac.devices.camera.replace(PreviewState::Failed(failure));
        click(cx, window, "camera");
        assert_eq!(
            label(cx, window, "camera-problem").as_deref(),
            Some(text),
            "{failure:?}"
        );
        assert_eq!(label(cx, window, "camera").as_deref(), Some("カメラをオン"));
        let refused = Some("機器へのアクセスが許可されていません");
        let said = label(cx, window, "toast");
        let is_refused = failure == MediaFailure::Denied;
        assert_eq!(said.as_deref(), refused.filter(|_| is_refused));
        // They can join without it.
        mac.devices.close_cameras();
        click(cx, window, "join");
        assert!(is_shown(cx, window, "leave"));
        assert!(!server.choices.borrow()[0].camera);
    }
}

#[gpui_kit::test]
fn without_a_microphone_people_can_listen(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    mac.devices.permission.send_replace(Permission::Refused);
    let window = open_with_devices(cx, &server, &mac);
    assert_eq!(
        label(cx, window, "microphone-problem").as_deref(),
        Some("マイクが許可されていません。聞くだけで参加できます。")
    );
    assert_eq!(
        label(cx, window, "microphone").as_deref(),
        Some("マイクをオン")
    );
    assert!(!is_shown(cx, window, "toast"));
    click(cx, window, "microphone");
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("機器へのアクセスが許可されていません")
    );
    // Somebody has changed it in the settings of macOS.
    mac.devices.permission.send_replace(Permission::Granted);
    assert!(!is_shown(cx, window, "microphone-problem"));
    assert_eq!(
        label(cx, window, "microphone").as_deref(),
        Some("マイクをオフ")
    );

    mac.devices.microphones.borrow_mut().clear();
    wait(cx, 2);
    assert_eq!(
        label(cx, window, "microphone-problem").as_deref(),
        Some("マイクが見つかりません。機器の接続を確認してください。聞くだけで参加できます。")
    );
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
}

#[gpui_kit::test]
fn whoever_has_refused_both_reads_one_sentence(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    mac.devices.permission.send_replace(Permission::Refused);
    mac.devices.refuses_camera.set(true);
    let window = open_with_devices(cx, &server, &mac);
    assert_eq!(
        label(cx, window, "microphone-problem").as_deref(),
        Some("マイクとカメラが許可されていません。聞くだけで参加できます。")
    );
    assert!(!is_shown(cx, window, "camera-problem"));
}

#[gpui_kit::test]
fn the_microphone_is_open_only_while_somebody_looks_at_the_meter(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    let devices = mac.devices.clone();
    let window = open_with_devices(cx, &server, &mac);
    assert!(!devices.is_measuring());
    devices.measured.take();
    click(cx, window, "device-settings");
    assert!(devices.is_measuring());
    devices.level.send_replace(0.5);
    assert_eq!(metered(cx, window), 0.5);

    click(cx, window, "microphone");
    assert!(!devices.is_measuring());
    assert_eq!(metered(cx, window), 0.);
    click(cx, window, "microphone");
    click(cx, window, "device-microphone");
    click(cx, window, "device-1");
    assert_eq!(
        *devices.measured.borrow(),
        [
            DeviceId::OfTheSystem,
            DeviceId::OfTheSystem,
            device("外付けマイク").id
        ]
    );
    assert_eq!(devices.level.receiver_count(), 1);
    assert_eq!(metered(cx, window), 0.5);

    click(cx, window, "device-settings");
    assert!(!devices.is_measuring());
    click(cx, window, "device-settings");
    assert!(devices.is_measuring());
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
    assert!(!devices.is_measuring());
}

#[gpui_kit::test]
fn devices_come_and_go_while_the_list_is_open(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    let window = open_with_devices(cx, &server, &mac);
    click(cx, window, "device-settings");
    click(cx, window, "device-microphone");
    assert!(is_shown(cx, window, "device-1") && !is_shown(cx, window, "device-2"));
    let headphones = device("ヘッドホン");
    let microphones = || mac.devices.microphones.borrow_mut();
    microphones().push(headphones.clone());
    wait(cx, 2);
    click(cx, window, "device-2");
    let name = |cx: &mut TestAppContext| label(cx, window, "device-microphone");
    assert_eq!(name(cx).as_deref(), Some("マイク：ヘッドホン"));

    // Until they are back, the one of the system stands in for them.
    microphones().pop();
    wait(cx, 2);
    assert_eq!(name(cx).as_deref(), Some("マイク：既定のマイク"));
    microphones().push(headphones.clone());
    wait(cx, 2);
    assert_eq!(name(cx).as_deref(), Some("マイク：ヘッドホン"));

    mac.devices.speakers.borrow_mut().clear();
    wait(cx, 2);
    assert_eq!(
        label(cx, window, "device-speaker").as_deref(),
        Some("スピーカー：使える機器がありません")
    );
    click(cx, window, "join");
    let choices = server.choices.borrow()[0].clone();
    assert_eq!(*choices.devices.get(DeviceKind::Microphone), headphones.id);
}

/// Only where they push nothing out of the window.
#[gpui_kit::test]
fn the_settings_of_the_devices_are_open_where_there_is_room(cx: &mut TestAppContext) {
    let open_in = |height: f32, server: &Rc<FakeServer>, cx: &mut TestAppContext| {
        let mac = Mac::new(cx);
        let shared = cx.update(|cx| shared(server, &mac, cx));
        let (window, _app) = open(cx, move |window, cx| {
            cx.new(|cx| AppView::new(shared, Prefill::default(), window, cx))
        });
        cx.simulate_window_resize(window, size(px(1120.), px(height)));
        type_text(cx, window, &link("room"));
        click(cx, window, "join-by-link");
        assert!(is_shown(cx, window, "device-settings"));
        window
    };
    let server = FakeServer::new(Role::Guest);
    // So that the app begins with the page for a link.
    server.offers_login.set(false);
    let window = open_in(1000., &server, cx);
    assert!(is_shown(cx, window, "devices"));
    click(cx, window, "device-settings");
    assert!(!is_shown(cx, window, "devices"));
    wait(cx, 10);
    assert!(!is_shown(cx, window, "devices"));

    let window = open_in(900., &server, cx);
    assert!(!is_shown(cx, window, "devices"));

    server.set_recording(RecordingState::Starting);
    let window = open_in(1000., &server, cx);
    assert!(!is_shown(cx, window, "devices"));

    server.set_recording(RecordingState::Idle);
    server.set_guest_entry(GuestEntry::Ask);
    let window = open_in(1000., &server, cx);
    assert!(!is_shown(cx, window, "devices"));
}

/// The call of the other window has them.
#[gpui_kit::test]
fn nothing_is_opened_beside_a_call(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_call(cx, &server);
    click(cx, window, "brand");
    let second = cx.windows().into_iter().find(|other| *other != window);
    let second = second.expect("it has opened another one");
    click(cx, second, "join-room");
    assert!(is_shown(cx, second, "other-call"));
    if !is_shown(cx, second, "devices") {
        click(cx, second, "device-settings");
    }
    mac.devices.previewed.take();
    click(cx, second, "camera");
    assert!(!mac.devices.is_measuring() && mac.devices.previewed.borrow().is_empty());
    server.end_call(EndReason::WeLeft);
    assert!(!is_shown(cx, second, "other-call"));
    assert!(mac.devices.is_measuring());
    assert_eq!(mac.devices.previewed.borrow().len(), 1);
}

/// However often it takes, as long as the place is kept.
#[gpui_kit::test]
fn whoever_comes_back_tries_until_it_works(cx: &mut TestAppContext) {
    for tries in [1, 3, 95] {
        let server = FakeServer::new(Role::Guest);
        let (window, _app) = open_room(cx, &server);
        server.fails(Question::Rejoin, Failure::Unreachable);
        loses_the_connection(cx, &server);
        for number in 1..tries {
            assert_eq!(server.rejoined.borrow().len(), number);
            wait(cx, 3);
        }
        assert!(is_shown(cx, window, "returning-page"));
        server.answers_again(Question::Rejoin);
        wait(cx, 3);
        assert!(is_shown(cx, window, "leave"), "{tries}");
        assert_eq!(server.rejoined.borrow().len(), tries + 1);
    }
}

#[gpui_kit::test]
fn a_connection_that_breaks_off_at_once_is_no_way_back(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _app) = open_room(cx, &server);
    server.end_call(EndReason::ConnectionLost);
    assert!(is_shown(cx, window, "returning-page"));
    assert_eq!(server.rejoined.borrow().len(), 1);
    assert_eq!(
        label(cx, window, "page-text").as_deref(),
        Some("通話サーバーに接続できません。自動でもう一度試します。")
    );
    server
        .call
        .send_modify(|call| call.connection = Connection::Online);
    wait(cx, 3);
    assert!(is_shown(cx, window, "leave"));

    // The room was closed meanwhile.
    server.end_call(EndReason::RoomClosed);
    assert_eq!(
        label(cx, window, "title").as_deref(),
        Some(words::entry::ended::ROOM_CLOSED)
    );
}

/// The timers go on here. In `after_a_long_sleep_nobody_is_on_air` they do not.
#[gpui_kit::test]
fn after_five_minutes_nobody_comes_back_by_themselves(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, mac) = open_call_as_guest(cx, &server);
    server.fails(Question::Rejoin, Failure::Unreachable);
    loses_the_connection(cx, &server);
    wait(cx, 4 * 60);
    assert!(is_shown(cx, window, "returning-page"));
    wait(cx, 60 + 3);
    assert_eq!(
        label(cx, window, "came-with").as_deref(),
        Some(words::entry::AWAY_TOO_LONG)
    );
    let tries = server.rejoined.borrow().len();
    assert!(!mac.devices.is_measuring());
    server.answers_again(Question::Rejoin);
    wait(cx, 60);
    assert!(is_shown(cx, window, "prejoin"));
    assert_eq!(server.rejoined.borrow().len(), tries);
    // It joins anew, and not with the old place.
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者E", "参加者E"]);
}

/// 参加者E in the call, and the Mac that they have.
fn open_call_as_guest(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let mac = Mac::new(cx);
    let prefill = Prefill {
        name: Some("参加者E".into()),
        join_when_ready: true,
        ..with_link()
    };
    let window = open_app(cx, server, &mac, prefill);
    assert!(is_shown(cx, window, "leave"));
    (window, mac)
}

/// The page before joining says each of them, or shows it.
#[gpui_kit::test]
fn a_final_answer_ends_coming_back(cx: &mut TestAppContext) {
    for code in [
        ErrorCode::Unauthorized,
        ErrorCode::Forbidden,
        ErrorCode::NotFound,
        ErrorCode::MustAsk,
        ErrorCode::EntryClosed,
    ] {
        let server = FakeServer::new(Role::Guest);
        let (window, _app) = open_room(cx, &server);
        let entry = match code {
            ErrorCode::MustAsk => GuestEntry::Ask,
            ErrorCode::EntryClosed => GuestEntry::Closed,
            _ => GuestEntry::Open,
        };
        server.set_guest_entry(entry);
        let failure = Failure::Refused(code);
        server.fails(Question::Rejoin, failure.clone());
        loses_the_connection(cx, &server);
        assert!(is_shown(cx, window, "prejoin"), "{code:?}");
        let said = label(cx, window, "came-with");
        match entry {
            GuestEntry::Open => assert_eq!(said, Some(failure.to_string())),
            GuestEntry::Ask => {
                assert!(said.is_none() && is_shown(cx, window, "ask"));
            }
            GuestEntry::Closed => assert_eq!(
                label(cx, window, "entry-state").as_deref(),
                Some(words::entry::CLOSED)
            ),
        }
        wait(cx, 10);
        assert_eq!(server.rejoined.borrow().len(), 1, "{code:?}");
    }
}

/// They join as somebody new, as on the web.
#[gpui_kit::test]
fn whoever_gives_up_coming_back_joins_anew(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _app) = open_room(cx, &server);
    server.fails(Question::Rejoin, Failure::Unreachable);
    loses_the_connection(cx, &server);
    click(cx, window, "give-up");
    assert!(is_shown(cx, window, "prejoin") && !is_shown(cx, window, "came-with"));
    let tries = server.rejoined.borrow().len();
    server.answers_again(Question::Rejoin);
    wait(cx, 10);
    assert!(is_shown(cx, window, "prejoin"));
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
    assert_eq!(server.rejoined.borrow().len(), tries);
    assert_eq!(*server.joined_as.borrow(), ["参加者E", "参加者E"]);
}

/// They were in the call, so they are told of it there.
#[gpui_kit::test]
fn a_recording_does_not_stop_anybody_from_coming_back(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _app) = open_room(cx, &server);
    server.fails(Question::Rejoin, Failure::Unreachable);
    loses_the_connection(cx, &server);
    server.set_recording(recording(RecordingMode::Audio, None));
    server.answers_again(Question::Rejoin);
    wait(cx, 3);
    assert!(is_shown(cx, window, "leave"));
}

#[gpui_kit::test]
fn each_end_has_its_page(cx: &mut TestAppContext) {
    use words::entry::ended::*;
    let ends = [
        (EndReason::WeLeft, LEFT, None, true),
        (EndReason::JoinedElsewhere, JOINED_ELSEWHERE, None, true),
        (EndReason::Removed, REMOVED, Some(REMOVED_HINT), false),
        (EndReason::RoomClosed, ROOM_CLOSED, None, true),
    ];
    for (reason, title, hint, has_files) in ends {
        let server = FakeServer::new(Role::Host);
        let (window, _mac) = open_call(cx, &server);
        server.end_call(reason);
        assert_eq!(label(cx, window, "title").as_deref(), Some(title));
        assert_eq!(
            label(cx, window, "ended-title").as_deref(),
            Some("定例ミーティング")
        );
        assert_eq!(label(cx, window, "page-text").as_deref(), hint);
        assert!(is_shown(cx, window, "join-again") && is_shown(cx, window, "home"));
        for id in ["files", "open-records"] {
            assert_eq!(is_shown(cx, window, id), has_files, "{reason:?} {id}");
        }
        if has_files {
            click(cx, window, "open-records");
            assert!(is_shown(cx, window, "records-page"));
        }
    }
}

/// They hear of the recordings only if the host wants everybody to see them.
#[gpui_kit::test]
fn guests_see_the_recordings_after_the_call_only_if_they_may(cx: &mut TestAppContext) {
    for (access, may) in [
        (RecordingAccess::Hosts, false),
        (RecordingAccess::Everyone, true),
    ] {
        let server = FakeServer::new(Role::Guest);
        server.set_recording_access(access);
        let (window, _app) = open_room(cx, &server);
        server.end_call(EndReason::WeLeft);
        assert!(is_shown(cx, window, "ended-page") && !is_shown(cx, window, "home"));
        for id in ["files", "open-records"] {
            assert_eq!(is_shown(cx, window, id), may, "{access:?} {id}");
        }
    }
}

/// Such a thing would be no link, and it would make the page slow.
#[gpui_kit::test]
fn no_link_is_endless(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.offers_login.set(false);
    let window = open_app(cx, &server, &Mac::new(cx), Prefill::default());
    let long = link("room") + &"0".repeat(600);
    cx.write_to_clipboard(ClipboardItem::new_string(long.clone()));
    click(cx, window, "link");
    press(cx, window, "cmd-v");
    assert!(is_shown(cx, window, "link-problem"));
    press(cx, window, "cmd-a");
    press(cx, window, "cmd-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(&long[..500]));
}
