//! The call: the controls, the pictures, the people in it, and what the host does there.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::RecordingRequest;
use clowdermeet_desktop::call::{
    CallState, Camera, Command, Connection, DeviceKind, EndReason, MediaFailure, Microphone,
    Refusal, VideoFeed,
};
use clowdermeet_desktop::ui::Prefill;
use clowdermeet_desktop::ui::assistant::{self, Ask, Assistant};
use clowdermeet_desktop::ui::captions::Words;
use clowdermeet_desktop::ui::notes::{Notes, Todo};
use clowdermeet_desktop::ui::words::room::removal::{ASK_FROM_NOW_ON_HINT, effect};
use clowdermeet_protocol::{
    EntryDecision, EntryRequestId, ErrorCode, FailureReason, GuestEntry, ParticipantId,
    RecordingAccess, RecordingMode, RecordingState, RemovalRequest, Role, TextService,
    TextServices, UnixMillis,
};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Role as Aria, TestAppContext, px, size};
use tokio::sync::watch;

use super::support::devices::device;
use super::support::fake::transcripts::{service, services};
use super::support::fake::{FakeServer, Question, SERVER_CLOCK, link};
use super::support::mac::Mac;
use super::*;

const NOT_ALLOWED: &str = "機器へのアクセスが許可されていません";

/// Somebody's camera or screen, which has shown nothing yet.
fn video(track: &str, is_screen: bool) -> Option<VideoFeed> {
    Some(VideoFeed {
        track: track.into(),
        is_screen,
        pictures: watch::channel(None).1,
        meter: Default::default(),
    })
}

/// The small pictures beside a large one.
fn is_beside(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    is_shown(cx, window, id) && !is_large(cx, window, id)
}

/// The same ones in the order in which somebody reads them: line by line, from left to right.
fn as_read(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ids: &[&'static str],
) -> Vec<&'static str> {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let mut ids = ids.to_vec();
        ids.sort_by_key(|id| {
            let place = window.find(*id).bounds();
            (
                f32::from(place.top()) as i32,
                f32::from(place.left()) as i32,
            )
        });
        ids
    })
    .unwrap()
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

/// Whoever may see the recordings reads what they find there, and nobody else hears of a list.
#[gpui_kit::test]
fn a_failed_recording_says_what_is_left_of_it(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Invited);
    let (window, _meeting) = open_room(cx, &server);
    for (reason, in_list) in [
        (FailureReason::CouldNotStart, None),
        (
            FailureReason::AudioIncomplete,
            Some("保存できた分は録画一覧から確認できます。"),
        ),
        (
            FailureReason::Interrupted,
            Some("そこまでの音声は録画一覧から確認できます。"),
        ),
        (FailureReason::VideoLost, Some("録画一覧から確認できます。")),
    ] {
        server.set_recording(RecordingState::Failed { reason });
        server.set_recording_access(RecordingAccess::Hosts);
        let short = label(cx, window, "recording-notice").unwrap();
        assert!(!short.contains("一覧") && !is_shown(cx, window, "show-records"));
        server.set_recording_access(RecordingAccess::Everyone);
        let long = label(cx, window, "recording-notice").unwrap();
        assert_eq!(long, format!("{short}{}", in_list.unwrap_or_default()));
        assert_eq!(is_shown(cx, window, "show-records"), in_list.is_some());
    }
}

#[gpui_kit::test]
fn a_microphone_that_macos_holds_back_is_explained(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    let set = |microphone| server.call.send_modify(|call| call.microphone = microphone);
    assert_eq!(label(cx, window, "microphone-notice"), None);

    // While macOS asks, there is nothing to press but to mute oneself before it is allowed.
    set(Microphone::Undecided);
    let notice = label(cx, window, "microphone-notice").unwrap();
    assert!(
        notice.contains("許可するまで、あなたの声は届きません"),
        "{notice}"
    );
    assert!(!is_shown(cx, window, "close-microphone") && !is_shown(cx, window, "try-microphone"));
    click(cx, window, "mute");
    assert_eq!(server.next_command(), Some(Command::SetMuted(true)));

    set(Microphone::Refused);
    let notice = label(cx, window, "microphone-notice").unwrap();
    assert!(
        notice.contains("設定でマイクを許可してください"),
        "{notice}"
    );
    // Both ask macOS again.
    for again in ["unmute", "try-microphone"] {
        click(cx, window, again);
        assert_eq!(server.next_command(), Some(Command::TryMicrophone));
        assert!(!is_shown(cx, window, "toast"));
        server.refuses(Refusal::Microphone(MediaFailure::Denied));
        assert_eq!(label(cx, window, "toast").as_deref(), Some(NOT_ALLOWED));
        wait(cx, 10);
        assert!(!is_shown(cx, window, "toast"));
    }
    click(cx, window, "close-microphone");
    assert_eq!(server.next_command(), Some(Command::OnlyListen));
    assert!(!is_shown(cx, window, "microphone-notice"));
    // Whoever tries once more reads it once more.
    click(cx, window, "unmute");
    assert_eq!(server.next_command(), Some(Command::TryMicrophone));
    server.refuses(Refusal::Microphone(MediaFailure::Denied));
    assert!(is_shown(cx, window, "microphone-notice"));

    set(Microphone::On);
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

    // What somebody presses in another window is not for this one.
    let (another, _meeting) = open_room(cx, &FakeServer::new(Role::Guest));
    press(cx, another, "1");
    assert!(is_on(cx, another, "grid"));
    assert_stage(cx, true);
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
    let share = |who: usize, track: Option<&str>| {
        server.call.send_modify(|call| {
            call.members[who].screen = track.and_then(|track| video(track, true));
        });
    };
    share(2, Some("first"));
    // Everybody is beside it, also whoever speaks, whoever shares and we ourselves. It does not matter how the people
    // are arranged, and nobody else can be made large.
    for layout in ["stage", "grid"] {
        click(cx, window, layout);
        assert!(is_large(cx, window, "screen-name-参加者C"));
        assert_eq!(
            label(cx, window, "screen-name-参加者C").as_deref(),
            Some("参加者C の画面")
        );
        for name in ["name-参加者B", "name-参加者C", "name-us"] {
            assert!(is_beside(cx, window, name), "{name}");
        }
        assert!(!is_shown(cx, window, "pin-参加者B") && !is_shown(cx, window, "pin-参加者C"));
    }
    // What somebody shares does not hide them.
    assert!(!is_shown(cx, window, "camera-参加者C"));
    server
        .call
        .send_modify(|call| call.members[2].camera = video("face", false));
    assert!(is_beside(cx, window, "camera-参加者C"));

    // Of two, the one of whoever came first is large.
    share(1, Some("second"));
    assert!(is_large(cx, window, "screen-name-参加者B"));
    assert!(is_beside(cx, window, "screen-name-参加者C"));
    share(1, None);
    assert!(is_large(cx, window, "screen-name-参加者C"));
    share(2, None);
    click(cx, window, "stage");
    assert!(is_large(cx, window, "name-参加者B"));
    assert!(!is_shown(cx, window, "screen-参加者C"));
    assert_eq!(
        label(cx, window, "name-参加者C").as_deref(),
        Some("参加者C　マイクON")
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
        let start = Prefill {
            name: Some("参加者E".into()),
            ..with_link()
        };
        let window = open_app(cx, &server, &Mac::new(cx), start);
        press(cx, window, "enter");
        assert!(is_shown(cx, window, "leave"));
        match back {
            false => {
                let first = walk(cx, window, &["tab", "tab", "tab"]);
                assert_eq!(first, ["brand", "record", "grid"]);
            }
            true => assert_eq!(walk(cx, window, &["shift-tab"]), ["leave"]),
        }
    }
}

#[gpui_kit::test]
fn the_keyboard_goes_on_when_what_had_it_is_gone(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _meeting) = open_room(cx, &server);
    let change = |change: fn(&mut CallState)| server.call.send_modify(change);
    change(|call| call.connection = Connection::Reconnecting);
    assert!(is_shown(cx, window, "connection-notice"));
    click(cx, window, "grid");
    let to_close = walk(cx, window, &["tab", "tab", "tab", "tab"]);
    assert_eq!(
        to_close,
        ["stage", "open-devices", "full-screen", "close-connection"]
    );
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "connection-notice"));
    // There is no control for the connection.
    assert_eq!(walk(cx, window, &["tab"]), ["brand"]);

    // From one notice to the next one, and after the last one to what it was about.
    change(|call| {
        call.microphone = Microphone::Refused;
        call.camera = Camera::Failed(MediaFailure::InUse);
    });
    click(cx, window, "full-screen");
    assert_eq!(walk(cx, window, &["tab"]), ["close-microphone"]);
    press(cx, window, "enter");
    assert!(has_focus(cx, window, "close-camera"));
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "camera-notice"));
    assert!(has_focus(cx, window, "camera-on"));

    // The same when it goes away by itself.
    change(|call| call.microphone = Microphone::On);
    assert!(is_shown(cx, window, "mute"));
    change(|call| call.microphone = Microphone::Refused);
    click(cx, window, "full-screen");
    walk(cx, window, &["tab", "tab"]);
    assert!(has_focus(cx, window, "try-microphone"));
    change(|call| call.microphone = Microphone::On);
    assert!(has_focus(cx, window, "mute"));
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
            "参加者E（あなた）　ホスト　マイクON",
            "参加者B　ゲスト　マイクON"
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
    // Whoever opens it goes on in it. There are no tabs, so its first button is the one that closes it.
    assert!(has_focus(cx, window, "close-panel"));
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "panel"));
    assert!(has_focus(cx, window, "people"));
}

/// The same button of the next request, then of the one before, and at last the list of those who are there.
#[gpui_kit::test]
fn whoever_answers_a_request_goes_on_with_the_next(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    for name in ["参加者B", "参加者C", "参加者D"] {
        server.asks_to_come_in(name, None);
    }
    let (window, _mac) = open_call(cx, &server);
    click(cx, window, "people");
    click(cx, window, "refuse-参加者C");
    assert!(has_focus(cx, window, "refuse-参加者D"));
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "request-参加者D"));
    assert!(has_focus(cx, window, "refuse-参加者B"));
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "requests"));
    assert_eq!(walk(cx, window, &["tab"]), ["people-tab"]);
    let refused = server.answered.borrow().clone();
    let refused = refused.iter().map(|one| (&*one.requests[0].0, one.let_in));
    assert_eq!(
        refused.collect::<Vec<_>>(),
        [("参加者C", false), ("参加者D", false), ("参加者B", false)]
    );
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

#[gpui_kit::test]
fn home_and_end_lead_to_the_ends_of_a_menu(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _meeting) = open_room(cx, &server);
    click(cx, window, "more");
    let lines = walk(cx, window, &["down", "up", "up", "up"]);
    let [second, first, last, last_but_one] = &lines[..] else {
        unreachable!("one for each key");
    };
    let different: HashSet<_> = lines.iter().collect();
    assert_eq!(different.len(), 4, "{lines:?}");
    let way = ["home", "end", "end", "up", "home", "home", "down"];
    let expected = [first, last, last, last_but_one, first, first, second];
    let reached = walk(cx, window, &way);
    assert_eq!(reached.iter().collect::<Vec<_>>(), expected);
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
    let in_the_call = |label: &str| label.strip_prefix("通話時間 ").map(ToOwned::to_owned);
    let before = in_the_call(&before).unwrap();
    assert!(["0:00", "0:01"].contains(&&*before), "{before}");
    cx.executor().advance_clock(Duration::from_secs(65));
    let after = label(cx, window, "call-time").unwrap();
    let after = in_the_call(&after).unwrap();
    assert!(["1:05", "1:06"].contains(&&*after), "{after}");
}

fn is_full_screen(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, _| window.is_fullscreen())
        .unwrap()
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
    assert!(is_shown(cx, window, "panel") && has_focus(cx, window, "people-tab"));
    assert_eq!(
        label(cx, window, "request-参加者B").as_deref(),
        Some("参加者B　ゲスト（名前は本人が入力）")
    );
    assert_eq!(
        label(cx, window, "request-参加者D").as_deref(),
        Some("参加者D　ログイン中のアカウント（名前は本人が設定）：参加者C")
    );
    click(cx, window, "let-in-参加者B");
    assert!(!is_shown(cx, window, "request-参加者B"));
    // The button went away with the line, and the keyboard goes on with the next one.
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
    assert!(is_shown(cx, window, "ended-page"));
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
    // What it says can be heard too.
    let said = ["question-text", "remove-ask-hint"].map(|id| label(cx, window, id).unwrap());
    assert_eq!(
        said,
        [effect(GuestEntry::Open), ASK_FROM_NOW_ON_HINT].map(str::to_owned)
    );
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
        "invite-add",
        "invite-email",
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
    assert!(has_focus(cx, window, "people-tab"));
    let first = walk(cx, window, &["tab"; 4]);
    assert_eq!(
        first,
        ["records-tab", "close-panel", "let-in-all", "refuse-all"]
    );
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

#[gpui_kit::test]
fn every_control_says_what_somebody_wants(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    type Done = fn(&mut CallState);
    let steps: [(&'static str, Command, Done); 8] = [
        ("mute", Command::SetMuted(true), |call| {
            call.microphone = Microphone::Muted;
        }),
        ("unmute", Command::SetMuted(false), |call| {
            call.microphone = Microphone::On;
        }),
        // Whoever has pressed it by mistake can take it back before anybody sees them.
        ("camera-on", Command::SetCamera(true), |call| {
            call.camera = Camera::Opening;
        }),
        ("camera-off", Command::SetCamera(false), |call| {
            call.camera = Camera::Off;
        }),
        ("camera-on", Command::SetCamera(true), |call| {
            call.camera = Camera::On;
        }),
        ("camera-off", Command::SetCamera(false), |call| {
            call.camera = Camera::Off;
        }),
        ("share", Command::Share, |call| call.sharing = true),
        ("stop-sharing", Command::StopSharing, |call| {
            call.sharing = false;
        }),
    ];
    for (button, command, done) in steps {
        click(cx, window, button);
        assert_eq!(server.next_command(), Some(command));
        // It shows what is, and not what somebody wants.
        assert!(is_shown(cx, window, button), "{button}");
        server.call.send_modify(done);
        assert!(!is_shown(cx, window, button), "{button}");
    }
    assert_eq!(server.next_command(), None);
}

#[gpui_kit::test]
fn a_device_is_chosen_beside_its_control(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_call(cx, &server);
    const CHANGED: &str = "機器を変更しました";
    for (kind, name, arrow, other) in [
        (
            DeviceKind::Microphone,
            "マイク",
            "choose-microphone",
            "外付けマイク",
        ),
        (
            DeviceKind::Camera,
            "カメラ",
            "choose-camera",
            "外付けカメラ",
        ),
    ] {
        click(cx, window, arrow);
        assert_eq!(label(cx, window, "menu").as_deref(), Some(name));
        assert!(is_on(cx, window, "device-0") && !is_on(cx, window, "device-1"));
        // The one that is in use. Nothing has to be done, and it is said all the same.
        click(cx, window, "device-0");
        assert!(!is_shown(cx, window, "device-0"));
        assert_eq!(server.next_command(), None);
        assert_eq!(label(cx, window, "toast").as_deref(), Some(CHANGED));
        wait(cx, 10);

        click(cx, window, arrow);
        click(cx, window, "device-1");
        let other = device(other).id;
        let command = Command::Choose(kind, other.clone());
        assert_eq!(server.next_command(), Some(command));
        assert!(!is_shown(cx, window, "toast"));
        server
            .call
            .send_modify(|call| call.devices.set(kind, other));
        assert_eq!(label(cx, window, "toast").as_deref(), Some(CHANGED));
        wait(cx, 10);
        click(cx, window, arrow);
        assert!(!is_on(cx, window, "device-0") && is_on(cx, window, "device-1"));
        press(cx, window, "escape");
        assert!(!is_shown(cx, window, "device-0"));
    }

    // The next call begins with them.
    server.end_call(EndReason::WeLeft);
    cx.run_until_parked();
    click(cx, window, "join-again");
    click(cx, window, "join");
    let choices = server.choices.borrow().last().unwrap().clone();
    for (kind, name) in [
        (DeviceKind::Microphone, "外付けマイク"),
        (DeviceKind::Camera, "外付けカメラ"),
    ] {
        assert_eq!(*choices.devices.get(kind), device(name).id);
    }
}

#[gpui_kit::test]
fn a_device_that_is_plugged_in_appears_in_the_open_menu(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_call(cx, &server);
    click(cx, window, "choose-microphone");
    assert!(is_shown(cx, window, "device-1") && !is_shown(cx, window, "device-2"));
    let headphones = device("ヘッドホン");
    mac.devices
        .microphones
        .borrow_mut()
        .push(headphones.clone());
    wait(cx, 2);
    click(cx, window, "device-2");
    assert_eq!(
        server.next_command(),
        Some(Command::Choose(DeviceKind::Microphone, headphones.id))
    );
    // From one menu to the other, and to everything else.
    click(cx, window, "choose-microphone");
    press(cx, window, "escape");
    click(cx, window, "choose-camera");
    click(cx, window, "device-settings");
    assert!(is_shown(cx, window, "devices-dialog") && !is_shown(cx, window, "device-settings"));
}

#[gpui_kit::test]
fn the_dialog_for_the_devices_says_what_did_not_work(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_call(cx, &server);
    click(cx, window, "open-devices");
    let other = device("外付けスピーカー").id;
    let choose = |cx: &mut TestAppContext| {
        click(cx, window, "device-speaker");
        click(cx, window, "device-1");
        let command = Command::Choose(DeviceKind::Speaker, other.clone());
        assert_eq!(server.next_command(), Some(command));
        assert!(!is_shown(cx, window, "dialog-problem"));
        // The old one goes on until the call has the new one.
        assert_eq!(
            label(cx, window, "device-speaker").as_deref(),
            Some("スピーカー：既定のスピーカー")
        );
    };
    choose(cx);
    server.refuses(Refusal::Device(DeviceKind::Speaker, MediaFailure::InUse));
    let problem = label(cx, window, "dialog-problem").unwrap();
    assert!(problem.contains("スピーカーを使えません"), "{problem}");
    choose(cx);
    server.call.send_modify(|call| {
        call.devices.set(DeviceKind::Speaker, other.clone());
    });
    assert_eq!(
        label(cx, window, "device-speaker").as_deref(),
        Some("スピーカー：外付けスピーカー")
    );
    // One sees it here, and nobody has to say it.
    assert!(!is_shown(cx, window, "toast") && !is_shown(cx, window, "dialog-problem"));
    click(cx, window, "devices-done");
    assert!(!is_shown(cx, window, "devices-dialog"));
    assert!(has_focus(cx, window, "open-devices"));
}

#[gpui_kit::test]
fn the_meter_shows_the_microphone_of_the_call(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_call(cx, &server);
    let set = |microphone| server.call.send_modify(|call| call.microphone = microphone);
    let metered = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find("level").numeric_value().unwrap()
        })
        .unwrap()
    };
    assert!(!server.measures_the_level());
    click(cx, window, "open-devices");
    assert!(server.measures_the_level());
    // No second microphone is open beside the one of the call.
    assert!(!mac.devices.is_measuring());
    for level in [0.5, 1., 0.25] {
        server.set_level(level);
        assert_eq!(metered(cx), f64::from(level));
    }
    for silent in [
        Microphone::Muted,
        Microphone::Refused,
        Microphone::Unsent { muted: false },
    ] {
        set(silent);
        assert_eq!(metered(cx), 0.);
        assert!(!server.measures_the_level());
        set(Microphone::On);
        assert_eq!(metered(cx), 0.25);
    }
    click(cx, window, "devices-done");
    assert!(!server.measures_the_level());
}

/// The notices as they stand below each other, each with its buttons.
fn notices(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<(String, Vec<String>)> {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let elements = window.elements();
        let name = |id: Option<&gpui_kit::ElementId>| id.unwrap().to_string();
        let mut notices: Vec<_> = elements
            .iter()
            .filter(|element| matches!(element.role(), Some(Aria::Alert | Aria::Status)))
            .filter(|element| name(element.path().last()) != "toast")
            .map(|notice| {
                let buttons = elements.iter().filter(|element| {
                    let path = element.path();
                    element.role() == Some(Aria::Button)
                        && path.contains(notice.path().last().unwrap())
                });
                let buttons = buttons.map(|button| name(button.path().last()));
                let top = f32::from(notice.bounds().top()) as i32;
                (top, name(notice.path().last()), buttons.collect())
            })
            .collect();
        notices.sort_by_key(|(top, ..)| *top);
        let notices = notices.into_iter();
        notices.map(|(_, id, buttons)| (id, buttons)).collect()
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_notices_stand_in_order_with_their_buttons(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    server.let_in_another("参加者C");
    let (window, _mac) = open_call(cx, &server);
    assert_eq!(notices(cx, window), []);
    server.refuses(Refusal::Screen(MediaFailure::Denied));
    server.asks_to_come_in("参加者B", None);
    wait(cx, 3);
    server.call.send_modify(|call| {
        call.recording = Some(RecordingState::Failed {
            reason: FailureReason::Interrupted,
        });
        call.camera = Camera::Failed(MediaFailure::Other);
        call.microphone = Microphone::Refused;
        call.connection = Connection::Reconnecting;
    });
    let all: [(&str, &[&str]); 6] = [
        ("connection-notice", &["close-connection"]),
        ("microphone-notice", &["close-microphone", "try-microphone"]),
        ("camera-notice", &["close-camera", "try-camera"]),
        ("recording-notice", &["show-records"]),
        ("requests-notice", &["show-requests", "close-requests"]),
        ("request-notice", &["close-request"]),
    ];
    let shown = notices(cx, window);
    let shown: Vec<(&str, Vec<&str>)> = shown
        .iter()
        .map(|(id, buttons)| (&**id, buttons.iter().map(|id| &**id).collect()))
        .collect();
    assert_eq!(shown, all.map(|(id, buttons)| (id, buttons.to_vec())));

    click(cx, window, "try-camera");
    assert_eq!(server.next_command(), Some(Command::SetCamera(true)));
    // Somebody tries something else, so what did not work before is of no interest any more.
    assert!(!is_shown(cx, window, "request-notice"));
    for close in ["close-connection", "close-camera", "close-requests"] {
        click(cx, window, close);
        assert!(!is_shown(cx, window, close), "{close}");
    }
    click(cx, window, "show-records");
    assert!(is_on(cx, window, "records-tab"));

    // Nothing is wrong with what is only to be known, so it stands below what is.
    server.call.send_modify(|call| {
        call.recording = Some(recording(RecordingMode::Audio, None));
        call.text_services = Some(services());
    });
    server.refuses(Refusal::Screen(MediaFailure::Denied));
    let shown = notices(cx, window);
    let shown: Vec<_> = shown.iter().map(|(id, _)| &**id).collect();
    let of = |id: &str| shown.iter().position(|one| *one == id).unwrap();
    assert!(of("request-notice") < of("told-notice"), "{shown:?}");
}

/// The most important rule about the services: nobody is recorded for one of them without reading its name.
#[gpui_kit::test]
fn whoever_is_recorded_reads_where_it_may_go(cx: &mut TestAppContext) {
    const TOLD: &str = "told-notice";
    let both = "録画した音声、発言の文章、参加者の名前、ミーティングの名前は、発言録と要約を作るために、\
                外部のサービス（ElevenLabs、Anthropic）へ送られることがあります。";
    let only_speech = "録画した音声、参加者の名前、ミーティングの名前は、発言録を作るために、\
                       外部のサービス（ElevenLabs）へ送られることがあります。";
    let only_summary = "発言の文章、参加者の名前、ミーティングの名前は、要約を作るために、\
                        外部のサービス（Anthropic）へ送られることがあります。";
    let is_inside = |name: &str| TextService {
        name: name.into(),
        outside: false,
    };
    let (speech, summary) = (services().speech, services().summary);
    let whisper = is_inside("Whisper");
    let cases = [
        (speech.clone(), summary.clone(), Some(both)),
        (speech.clone(), None, Some(only_speech)),
        (speech, Some(is_inside("Qwen")), Some(only_speech)),
        (whisper.clone(), summary, Some(only_summary)),
        (whisper.clone(), Some(is_inside("Qwen")), None),
        (whisper, None, None),
    ];
    for role in [Role::Host, Role::CoHost, Role::Invited, Role::Guest] {
        let server = FakeServer::new(role);
        let window = match role {
            Role::Guest => open_room(cx, &server).0,
            _ => open_call(cx, &server).0,
        };
        for (speech, summary, sentence) in cases.clone() {
            server.set_recording(RecordingState::Idle);
            server.set_text_services(Some(TextServices { speech, summary }));
            assert!(!is_shown(cx, window, TOLD), "nothing is recorded");
            // From the first moment to the last.
            for state in [
                RecordingState::Starting,
                recording(RecordingMode::Audio, None),
                recording(RecordingMode::Video, Some(UnixMillis(5))),
                RecordingState::Stopping,
            ] {
                server.set_recording(state);
                assert_eq!(label(cx, window, TOLD).as_deref(), sentence, "{role:?}");
            }
        }
        server.set_text_services(None);
        assert!(!is_shown(cx, window, TOLD), "{role:?}");
    }
}

#[gpui_kit::test]
fn whoever_has_read_where_it_may_go_reads_it_again_of_the_next(cx: &mut TestAppContext) {
    const TOLD: &str = "told-notice";
    let server = FakeServer::new(Role::Guest);
    server.set_text_services(Some(services()));
    let (window, _mac) = open_room(cx, &server);
    let is_recorded = || server.set_recording(recording(RecordingMode::Audio, None));
    is_recorded();
    let of_told = notices(cx, window).into_iter().find(|(id, _)| id == TOLD);
    assert_eq!(of_told, Some((TOLD.into(), vec!["close-told".into()])));
    click(cx, window, "close-told");
    assert!(!is_shown(cx, window, TOLD));
    // Whatever else happens to this recording, and also if we cannot read for a while how it stands.
    server.set_recording(recording(RecordingMode::Video, Some(UnixMillis(5))));
    assert!(!is_shown(cx, window, TOLD));
    server.call.send_modify(|call| call.recording = None);
    is_recorded();
    assert!(!is_shown(cx, window, TOLD));

    // It says something new with another service.
    server.set_text_services(Some(TextServices {
        speech: service("Microsoft Azure"),
        summary: None,
    }));
    let sentence = label(cx, window, TOLD).unwrap();
    assert!(sentence.contains("（Microsoft Azure）"), "{sentence}");
    click(cx, window, "close-told");
    assert!(!is_shown(cx, window, TOLD));

    server.set_recording(RecordingState::Idle);
    assert!(!is_shown(cx, window, TOLD));
    is_recorded();
    assert!(is_shown(cx, window, TOLD));
}

#[gpui_kit::test]
fn every_trouble_with_a_device_is_explained(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("参加者B");
    let (window, _meeting) = open_room(cx, &server);
    let microphone = |failure| (Microphone::On, Some(failure), Camera::Off);
    let camera = |camera| (Microphone::On, None, camera);
    let both: &[&str] = &["close-camera", "try-camera"];
    for ((microphone, microphone_failure, camera), text, buttons) in [
        (
            microphone(MediaFailure::NotFound),
            "マイクが見つからないため、あなたの声は誰にも届いていません。",
            &["try-microphone"][..],
        ),
        (
            microphone(MediaFailure::InUse),
            "マイクを使えないため、あなたの声は誰にも届いていません。",
            &[],
        ),
        (
            microphone(MediaFailure::Other),
            "マイクの音声を送信できていないため、あなたの声は誰にも届いていません。",
            &[],
        ),
        (
            camera(Camera::Refused),
            "設定でカメラを許可してください。",
            both,
        ),
        (
            camera(Camera::Failed(MediaFailure::NotFound)),
            "カメラが見つかりません",
            both,
        ),
        (
            camera(Camera::Failed(MediaFailure::InUse)),
            "カメラを使えません",
            both,
        ),
    ] {
        server.call.send_modify(|call| {
            call.microphone = microphone;
            call.microphone_failure = microphone_failure;
            call.camera = camera;
        });
        let shown = notices(cx, window);
        assert_eq!(shown.len(), 1, "{shown:?}");
        assert_eq!(shown[0].1, buttons, "{text}");
        let id = match camera {
            Camera::Off => "microphone-notice",
            _ => "camera-notice",
        };
        let notice = label(cx, window, id).unwrap();
        assert!(notice.contains(text), "{notice}");
        // Whoever is not heard does not look as if they were, and can still mute themselves.
        assert!(is_shown(cx, window, "mute") && is_shown(cx, window, "camera-on"));
    }
}

#[gpui_kit::test]
fn sharing_the_screen_is_said_and_makes_room_for_it(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    let share = |on| server.call.send_modify(|call| call.sharing = on);
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    click(cx, window, "people");
    share(true);
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("画面を共有しています")
    );
    assert!(is_shown(cx, window, "panel"));
    // In the menu bar of macOS, for example.
    share(false);
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("画面共有を停止しました")
    );
    // Here the list would lie over the picture.
    cx.simulate_window_resize(window, size(px(700.), px(600.)));
    click(cx, window, "people");
    share(true);
    assert!(!is_shown(cx, window, "panel"));

    // Whoever closes the window of macOS without choosing has changed their mind.
    share(false);
    for (failure, text) in [
        (MediaFailure::Denied, "画面共有は開始されませんでした。"),
        (MediaFailure::Other, "画面共有を使えませんでした。"),
    ] {
        server.refuses(Refusal::Screen(failure));
        assert_eq!(label(cx, window, "request-notice").as_deref(), Some(text));
        click(cx, window, "share");
        assert!(!is_shown(cx, window, "request-notice"));
    }
}

#[gpui_kit::test]
fn the_recordings_are_there_for_whoever_may_see_them(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Invited);
    let (window, _mac) = open_call(cx, &server);
    let is_offered = |cx: &mut TestAppContext| {
        click(cx, window, "more");
        let in_menu = is_shown(cx, window, "more-records");
        press(cx, window, "escape");
        click(cx, window, "people");
        let as_tab = is_shown(cx, window, "records-tab");
        assert_eq!(is_shown(cx, window, "people-heading"), !as_tab);
        click(cx, window, "close-panel");
        assert_eq!(in_menu, as_tab);
        as_tab
    };
    assert!(!is_offered(cx));
    server.set_role(Role::CoHost);
    assert!(is_offered(cx));
    server.set_role(Role::Invited);
    server.set_recording_access(RecordingAccess::Everyone);
    assert!(is_offered(cx));

    // The keyboard goes along, so that Tab leads into the list.
    click(cx, window, "more");
    click(cx, window, "more-records");
    assert!(is_on(cx, window, "records-tab") && !is_shown(cx, window, "people-list"));
    assert!(has_focus(cx, window, "records-tab"));
    // Both layouts have it open.
    click(cx, window, "stage");
    click(cx, window, "people");
    click(cx, window, "records-tab");

    // Without the right it closes, and does not open again by itself.
    server.set_recording_access(RecordingAccess::Hosts);
    assert!(!is_shown(cx, window, "panel"));
    assert!(has_focus(cx, window, "people"));
    server.set_recording_access(RecordingAccess::Everyone);
    for layout in ["stage", "grid"] {
        click(cx, window, layout);
        assert!(!is_shown(cx, window, "panel"), "{layout}");
    }
}

#[gpui_kit::test]
fn the_host_chooses_who_may_see_the_recordings(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_call(cx, &server);
    click(cx, window, "people");
    assert!(is_shown(cx, window, "copy-invite"));
    click(cx, window, "records-tab");
    assert!(!is_shown(cx, window, "copy-invite"));
    let is_for_everyone = |cx: &mut TestAppContext| {
        let everyone = is_on(cx, window, "recording-access-everyone");
        assert_eq!(is_on(cx, window, "recording-access-hosts"), !everyone);
        everyone
    };
    assert!(!is_for_everyone(cx));
    server.fails(Question::Change, Failure::Unreachable);
    click(cx, window, "recording-access-everyone");
    assert!(!is_for_everyone(cx));
    assert!(is_shown(cx, window, "request-notice"));

    // It shows what was chosen before the room says so.
    server.never_answers(Question::Change);
    click(cx, window, "recording-access-everyone");
    assert!(!is_shown(cx, window, "request-notice"));
    assert!(is_for_everyone(cx));
    assert_eq!(
        server.call.borrow().recording_access,
        RecordingAccess::Hosts
    );
    server.set_recording_access(RecordingAccess::Everyone);
    assert!(is_for_everyone(cx));

    // A co-host reads it.
    server.set_role(Role::CoHost);
    assert!(!is_shown(cx, window, "recording-access-everyone"));
    let reads = label(cx, window, "access-of-the-host").unwrap();
    assert!(
        reads.contains("参加者全員") && reads.contains("ホストだけ"),
        "{reads}"
    );
}

/// Whoever chooses that everybody may see the recordings reads there that the texts go with them.
#[gpui_kit::test]
fn the_access_in_the_call_covers_the_texts_where_there_are_some(cx: &mut TestAppContext) {
    const RECORDINGS: &str =
        "参加した人は、このミーティングのすべての録画を見たり保存したりできます。";
    const TEXTS: &str = "発言録と要約があれば、それも読めます。";
    for has_texts in [false, true] {
        let server = FakeServer::new(Role::Host);
        server.set_recording_access(RecordingAccess::Everyone);
        server.set_text_services(has_texts.then(services));
        let (window, _mac) = open_call(cx, &server);
        // As long as nobody has asked for them, nothing is asked about them.
        assert_eq!(server.times(Question::LoginOptions), 0);
        click(cx, window, "people");
        click(cx, window, "records-tab");
        let expected = match has_texts {
            true => format!("{RECORDINGS}{TEXTS}"),
            false => RECORDINGS.to_owned(),
        };
        let hint = label(cx, window, "recording-access-hint");
        assert_eq!(hint, Some(expected));
    }
}

#[gpui_kit::test]
fn whoever_is_alone_sees_what_the_others_will_see(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _meeting) = open_room(cx, &server);
    let change = |change: fn(&mut CallState)| server.call.send_modify(change);
    for layout in ["grid", "stage"] {
        click(cx, window, layout);
        assert!(is_shown(cx, window, "waiting"));
        change(|call| call.members[0].camera = video("face", false));
        assert!(is_shown(cx, window, "camera-us") && !is_shown(cx, window, "waiting"));
        change(|call| call.members[0].screen = video("screen", true));
        assert!(is_shown(cx, window, "screen-us") && !is_shown(cx, window, "camera-us"));
        assert!(!is_shown(cx, window, "others") && !is_shown(cx, window, "pin-us"));
        change(|call| {
            call.members[0].camera = None;
            call.members[0].screen = None;
        });
    }
}

#[gpui_kit::test]
fn the_grid_has_everybody_and_ourselves_at_the_end(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    let mut names = vec!["name-us"];
    for (name, id) in [
        ("参加者A", "name-参加者A"),
        ("参加者B", "name-参加者B"),
        ("参加者C", "name-参加者C"),
        ("参加者D", "name-参加者D"),
        ("参加者F", "name-参加者F"),
    ] {
        server.let_in_another(name);
        names.insert(names.len() - 1, id);
        assert_eq!(as_read(cx, window, &names), names);
        assert!(!is_shown(cx, window, "others"));
    }
}

#[gpui_kit::test]
fn many_pictures_beside_a_screen_can_be_reached_with_the_keyboard(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    for name in ["参加者A", "参加者B", "参加者C", "参加者D", "参加者F"] {
        for number in 1..=3 {
            server.let_in_another(&format!("{name}-{number}"));
        }
    }
    let (window, _meeting) = open_room(cx, &server);
    cx.simulate_window_resize(window, size(px(1000.), px(700.)));
    server
        .call
        .send_modify(|call| call.members[1].screen = video("screen", true));
    for (layout, on, back) in [("grid", "right", "left"), ("stage", "down", "up")] {
        click(cx, window, layout);
        assert_eq!(label(cx, window, "others").as_deref(), Some("参加者の映像"));
        assert!(is_visible(cx, window, "name-参加者A-1") && !is_visible(cx, window, "name-us"));
        click(cx, window, "full-screen");
        press(cx, window, "tab");
        assert!(has_focus(cx, window, "others"));
        for _ in 0..40 {
            press(cx, window, on);
        }
        assert!(!is_visible(cx, window, "name-参加者A-1") && is_visible(cx, window, "name-us"));
        for _ in 0..40 {
            press(cx, window, back);
        }
        assert!(is_visible(cx, window, "name-参加者A-1"));
    }
}

#[gpui_kit::test]
fn the_bars_say_how_good_the_connection_is(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    const WEAK: &str = "接続が不安定です";
    for (signal, text) in [
        (4, "接続良好"),
        (3, "接続良好"),
        (2, WEAK),
        (1, WEAK),
        (0, "接続が切れています"),
    ] {
        server.call.send_modify(|call| call.signal = signal);
        assert_eq!(label(cx, window, "signal").as_deref(), Some(text));
    }
    server.call.send_modify(|call| {
        call.signal = 4;
        call.connection = Connection::Reconnecting;
    });
    assert_eq!(
        label(cx, window, "signal").as_deref(),
        Some("接続が切れています")
    );
}

#[gpui_kit::test]
fn a_camera_is_seen_in_the_list_of_people_too(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.let_in_another("参加者B");
    let (window, _meeting) = open_room(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    click(cx, window, "people");
    let show = |on: bool| {
        server.call.send_modify(|call| {
            for (who, track) in [(0, "ours"), (1, "theirs")] {
                call.members[who].camera = video(track, false).filter(|_| on);
            }
        });
    };
    for on in [true, false] {
        show(on);
        for picture in [
            "face-参加者B",
            "face-us",
            "camera-参加者B",
            "camera-us",
            "own-camera-us",
        ] {
            assert_eq!(is_shown(cx, window, picture), on, "{picture}");
        }
    }
}

/// There is no room for the small buttons, and the devices are chosen in the dialog.
#[gpui_kit::test]
fn in_a_small_window_the_devices_are_in_the_dialog(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _meeting) = open_room(cx, &server);
    cx.simulate_window_resize(window, size(px(656.), px(480.)));
    let wide = ["choose-microphone", "choose-camera", "open-devices"];
    for id in wide {
        assert!(is_visible(cx, window, id), "{id}");
    }
    cx.simulate_window_resize(window, size(px(655.), px(480.)));
    for id in wide {
        assert!(!is_shown(cx, window, id), "{id}");
    }
    for control in ["mute", "camera-on", "share", "people", "more", "leave"] {
        assert!(is_visible(cx, window, control), "{control}");
    }
    click(cx, window, "more");
    click(cx, window, "more-devices");
    assert!(is_visible(cx, window, "devices-done"));
    click(cx, window, "devices-done");
    assert!(has_focus(cx, window, "more"));
}
