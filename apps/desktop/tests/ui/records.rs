//! The recordings: the list, playing and saving them.

mod texts;

use std::path::Path;
use std::sync::Arc;

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::call::pixels::{Copier, PixelBuffer, Plane, Planes};
use clowdermeet_desktop::call::{Camera, Connection, EndReason, MediaFailure};
use clowdermeet_desktop::playback::PlayState;
use clowdermeet_protocol::{
    ErrorCode, GuestEntry, ParticipantId, RecordedVideo, RecordingAccess, RecordingFile,
    RecordingFileKind, RecordingState, RecordingSummary, Role,
};
use gpui_kit::test::{ElementSnapshot, TestEventExt as _};
use gpui_kit::{MouseButton, ScrollDelta, TestAppContext, point};

use super::support::fake::{FakeServer, Question, recorded};
use super::support::player::{FakePlayer, Heard};
use super::*;

const VIDEO: &str = "play-last-last-video.mp4";
const MIXED: &str = "play-last-last-mixed.wav";
const VOICE: &str = "play-last-last-a.wav";
const SAVE_MIXED: &str = "save-last-last-mixed.wav";
const SIZE_OF_MIXED: &str = "size-last-last-mixed.wav";

const DAY: u64 = 86_400_000;
/// 2026-12-22 at 14:00 in Tokyo.
const START: UnixMillis = UnixMillis(1_797_915_600_000);

const NOT_LISTED: &str = "録画一覧を取得できませんでした。";
const NOT_PLAYED: &str = "ファイルを開けませんでした。もう一度再生してください。";
const NOT_SAVED: &str = "ファイルを保存できませんでした。もう一度お試しください。";

/// Two recordings are there.
fn server(role: Role) -> Rc<FakeServer> {
    let server = FakeServer::new(role);
    server.recordings.replace(vec![
        recorded("first", UnixMillis(START.0 - DAY)),
        recorded("last", START),
    ]);
    server
}

fn refused(code: ErrorCode) -> Failure {
    Failure::Refused(code)
}

/// From the dashboard.
fn open_list(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let (window, mac) = open_home(cx, server);
    click(cx, window, "recordings-room");
    assert!(is_shown(cx, window, "files"));
    (window, mac)
}

fn open_panel(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let (window, mac) = open_call(cx, server);
    click(cx, window, "more");
    click(cx, window, "more-records");
    (window, mac)
}

fn open_ended(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let (window, mac) = open_call(cx, server);
    server.end_call(EndReason::WeLeft);
    assert!(is_shown(cx, window, "ended-page"));
    (window, mac)
}

fn look<R>(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    look: impl FnOnce(&mut Window) -> R,
) -> R {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        look(window)
    })
    .unwrap()
}

fn find(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> ElementSnapshot {
    look(cx, window, |window| window.find(id))
}

/// Which of the elements are there whose ids begin like this, from top to bottom.
fn all(cx: &mut TestAppContext, window: AnyWindowHandle, beginning: &str) -> Vec<String> {
    look(cx, window, |window| {
        let mut found: Vec<_> = window
            .elements()
            .into_iter()
            .filter_map(|one| {
                let id = one.path().last()?.to_string();
                let rest = id.strip_prefix(beginning)?.to_owned();
                Some((one.bounds().top(), rest))
            })
            .collect();
        found.sort_by_key(|(top, _)| (top.as_f32() * 100.) as i64);
        found.into_iter().map(|(_, id)| id).collect()
    })
}

/// What stands beside the line, and how a screen reader says where that is.
fn time(cx: &mut TestAppContext, window: AnyWindowHandle) -> String {
    let line = find(cx, window, "player-line");
    line.value().expect("it says where it is").to_owned()
}

fn plays(mac: &Mac) -> Rc<FakePlayer> {
    mac.players.present().expect("something plays")
}

fn state(player: &FakePlayer) -> PlayState {
    player.playback.borrow().state
}

fn fills_screen(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    look(cx, window, |window| window.is_fullscreen())
}

fn picture() -> PixelBuffer {
    let grey = [80; 16];
    let plane = |stride| Plane {
        bytes: &grey,
        stride,
    };
    let planes = Planes {
        width: 4,
        height: 4,
        y: plane(4),
        u: plane(2),
        v: plane(2),
    };
    Copier::default().copy(&planes).expect("a small picture")
}

fn file(name: &str, kind: RecordingFileKind) -> RecordingFile {
    RecordingFile {
        name: name.into(),
        size_bytes: 9_400_000,
        kind,
    }
}

#[gpui_kit::test]
fn the_recordings_lead_back_to_where_somebody_came_from(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open_list(cx, &server);
    assert!(is_shown(cx, window, "records-page"));
    assert_eq!(label(cx, window, "title").as_deref(), Some("録画一覧"));
    assert_eq!(
        label(cx, window, "meeting-title").as_deref(),
        Some("定例ミーティング")
    );
    click(cx, window, "home");
    assert!(is_shown(cx, window, "home-page"));

    let (window, _mac) = open_ended(cx, &server);
    click(cx, window, "open-records");
    assert_eq!(
        label(cx, window, "meeting-title").as_deref(),
        Some("定例ミーティング")
    );
    assert!(is_shown(cx, window, MIXED));
    click(cx, window, "back-to-end");
    assert!(is_shown(cx, window, "ended-page"));
}

#[gpui_kit::test]
fn the_page_needs_the_meeting_first(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.never_answers(Question::Meeting);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "recordings-room");
    assert!(is_shown(cx, window, "page-loading"));

    server.fails(Question::Meeting, Failure::Unreachable);
    click(cx, window, "brand");
    click(cx, window, "recordings-room");
    assert!(is_shown(cx, window, "page-error"));
    server.answers_again(Question::Meeting);
    click(cx, window, "reload");
    assert!(is_shown(cx, window, "files"));

    // Somebody else is the host now, and does not let everybody see them.
    server.set_role(Role::Host);
    click(cx, window, "home");
    server.set_role(Role::Invited);
    click(cx, window, "recordings-room");
    assert!(is_shown(cx, window, "page-forbidden") && !is_shown(cx, window, "files"));
}

#[gpui_kit::test]
fn the_newest_recording_comes_first_and_its_video_before_the_voices(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    {
        let mut recordings = server.recordings.borrow_mut();
        recordings[1].files.reverse();
        let first = &mut recordings[0];
        first.video = RecordedVideo::Lost;
        first.interrupted = true;
        first.ended_at.0 += 3_600_000 + 5_000;
        let voice = |id: &str| RecordingFileKind::ParticipantAudio {
            participant_id: ParticipantId(id.into()),
            display_name: "参加者C".into(),
        };
        first.files = vec![
            file("one.mp4", RecordingFileKind::CompositeVideo),
            file("two.mp4", RecordingFileKind::CompositeVideo),
            file("c.wav", voice("c")),
            file("another-c.wav", voice("c2")),
        ];
    }
    let (window, _mac) = open_list(cx, &server);
    assert_eq!(all(cx, window, "recording-"), ["last", "first"]);
    assert_eq!(
        all(cx, window, "file-"),
        [
            "last-last-video.mp4",
            "last-last-mixed.wav",
            "last-last-b.wav",
            "last-last-a.wav",
            "last-last-manifest.json",
            "first-one.mp4",
            "first-two.mp4",
            "first-c.wav",
            "first-another-c.wav",
        ]
    );
    let expected = [
        ("when-last", "12月22日　14:00 ・ 18分0秒"),
        ("video-last", "映像あり"),
        ("name-last-last-video.mp4", "映像（全員）"),
        ("size-last-last-video.mp4", "48.0 MB"),
        ("name-last-last-mixed.wav", "全員の音声（ミックス）"),
        ("name-last-last-a.wav", "参加者Aの音声"),
        ("name-last-last-manifest.json", "録画情報（manifest）"),
        ("size-last-last-manifest.json", "2 KB"),
        (MIXED, "全員の音声（ミックス）を再生"),
        (SAVE_MIXED, "全員の音声（ミックス）を保存"),
        ("when-first", "12月21日　14:00 ・ 1時間18分5秒"),
        ("video-first", "映像に欠けあり"),
        (
            "note",
            "この録画は途中で中断されました。中断するまでの分が保存されています。映像の一部または全部がありません。",
        ),
        ("name-first-one.mp4", "映像（全員）その1"),
        ("name-first-two.mp4", "映像（全員）その2"),
        ("name-first-c.wav", "参加者Cの音声その1"),
        ("name-first-another-c.wav", "参加者Cの音声その2"),
    ];
    for (id, text) in expected {
        assert_eq!(label(cx, window, id).as_deref(), Some(text), "{id}");
    }
    // It is only there to be saved.
    assert!(is_shown(cx, window, "save-last-last-manifest.json"));
    assert!(!is_shown(cx, window, "play-last-last-manifest.json"));
}

#[gpui_kit::test]
fn what_became_of_the_video_is_explained(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.recordings.borrow_mut().remove(0);
    let (window, _mac) = open_list(cx, &server);
    let videos = [
        (RecordedVideo::None, "音声のみ", None),
        (RecordedVideo::Finishing, "映像を処理中", None),
        (RecordedVideo::Complete, "映像あり", None),
        (
            RecordedVideo::WithoutSound,
            "映像あり",
            Some("映像ファイルに音声は入っていません。音声は別のファイルにあります。"),
        ),
        (
            RecordedVideo::Lost,
            "映像に欠けあり",
            Some("映像の一部または全部がありません。"),
        ),
    ];
    for (video, tag, note) in videos {
        server.recordings.borrow_mut()[0].video = video;
        // A video that is ready shows up by itself.
        wait(cx, 5);
        assert_eq!(label(cx, window, "video-last").as_deref(), Some(tag));
        assert_eq!(label(cx, window, "note").as_deref(), note, "{video:?}");
    }
}

#[gpui_kit::test]
fn a_list_that_is_there_stays_when_the_server_goes_away(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.never_answers(Question::Recordings);
    let (window, _mac) = open_list(cx, &server);
    assert_eq!(
        label(cx, window, "files-loading").as_deref(),
        Some("録画を読み込んでいます…")
    );
    server.fails(Question::Recordings, Failure::Unreachable);
    click(cx, window, "home");
    click(cx, window, "recordings-room");
    assert_eq!(
        label(cx, window, "files-problem").as_deref(),
        Some(NOT_LISTED)
    );

    server.answers_again(Question::Recordings);
    click(cx, window, "reload");
    assert_eq!(all(cx, window, "recording-"), ["last", "first"]);
    server.fails(Question::Recordings, Failure::Unreachable);
    wait(cx, 5);
    assert_eq!(label(cx, window, "files-old").as_deref(), Some(NOT_LISTED));
    assert_eq!(all(cx, window, "recording-"), ["last", "first"]);

    server.answers_again(Question::Recordings);
    server.recordings.borrow_mut().clear();
    wait(cx, 5);
    assert!(!is_shown(cx, window, "files-old"));
    assert_eq!(
        label(cx, window, "files-empty").as_deref(),
        Some("完了した録画はまだありません。")
    );
}

/// The host has taken the right back, and may give it again.
#[gpui_kit::test]
fn whoever_may_not_see_the_list_gets_asked_for_ever_more_seldom(cx: &mut TestAppContext) {
    let server = server(Role::Invited);
    server.set_recording_access(RecordingAccess::Everyone);
    let (window, _mac) = open_list(cx, &server);
    let asked = || server.times(Question::Recordings);
    assert_eq!(asked(), 1);
    wait(cx, 5);
    wait(cx, 5);
    assert_eq!(asked(), 3);

    server.set_recording_access(RecordingAccess::Hosts);
    wait(cx, 5);
    assert_eq!(asked(), 4);
    assert!(is_shown(cx, window, "page-forbidden") && !is_shown(cx, window, "files"));
    for (times, seconds) in [10, 20, 40, 60, 60].into_iter().enumerate() {
        wait(cx, seconds - 1);
        assert_eq!(asked(), 4 + times, "after {seconds} s");
        wait(cx, 1);
        assert_eq!(asked(), 5 + times, "after {seconds} s");
    }

    server.set_recording_access(RecordingAccess::Everyone);
    wait(cx, 60);
    assert!(is_shown(cx, window, MIXED));
    let before = asked();
    wait(cx, 5);
    assert_eq!(asked(), before + 1);
}

/// The page after the call then has nothing of recordings any more.
#[gpui_kit::test]
fn the_page_from_the_call_goes_back_when_the_right_goes(cx: &mut TestAppContext) {
    let server = server(Role::Invited);
    server.set_recording_access(RecordingAccess::Everyone);
    let (window, _mac) = open_ended(cx, &server);
    click(cx, window, "open-records");
    server.set_recording_access(RecordingAccess::Hosts);
    wait(cx, 5);
    assert!(is_shown(cx, window, "ended-page"));
    assert!(!is_shown(cx, window, "files") && !is_shown(cx, window, "open-records"));
}

/// Their own login has ended somewhere else.
#[gpui_kit::test]
fn a_login_that_has_ended_leads_to_a_new_one(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open_list(cx, &server);
    click(cx, window, MIXED);
    server.is_logged_in.set(false);
    wait(cx, 5);
    assert!(mac.players.present().is_none());
    assert!(is_shown(cx, window, "login-browser") && !is_shown(cx, window, "files"));
    log_in_by_browser(cx, window, &server);
    assert!(is_shown(cx, window, "records-page") && is_shown(cx, window, MIXED));
}

#[gpui_kit::test]
fn a_recording_that_has_just_ended_is_there_at_once(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.recordings.borrow_mut().clear();
    server.set_recording(recording(RecordingMode::Audio, None));
    let (window, _mac) = open_panel(cx, &server);
    assert!(is_shown(cx, window, "files-empty"));
    server.recordings.borrow_mut().push(recorded("last", START));
    server.set_recording(RecordingState::Idle);
    assert!(is_shown(cx, window, MIXED));
}

type Open = fn(&mut TestAppContext, &Rc<FakeServer>) -> (AnyWindowHandle, Mac);

const PLACES: [(&str, Open); 4] = [
    ("dashboard", open_list),
    ("call", open_panel),
    ("after the call", open_ended),
    ("from the page after the call", |cx, server| {
        let (window, mac) = open_ended(cx, server);
        click(cx, window, "open-records");
        (window, mac)
    }),
];

/// The most important rule about recordings: whoever loses the right to them stops hearing and seeing at once.
#[gpui_kit::test]
fn nothing_plays_on_for_somebody_who_has_lost_the_right(cx: &mut TestAppContext) {
    let losses = [
        ErrorCode::Forbidden,
        ErrorCode::Unauthorized,
        ErrorCode::LoginRequired,
    ];
    for (place, open) in PLACES {
        for code in losses {
            for large in [false, true] {
                let case = format!("{place}, {code:?}, large: {large}");
                let server = server(Role::Invited);
                server.set_recording_access(RecordingAccess::Everyone);
                let heard = Arc::new(Heard::default());
                server.sound.replace(Some(heard.clone()));
                let (window, mac) = open(cx, &server);
                // After a call the player begins below the end of a usual window.
                cx.simulate_window_resize(window, size(px(1440.), px(1600.)));
                click(cx, window, VIDEO);
                if large {
                    click(cx, window, "player-full");
                    assert!(is_shown(cx, window, "leave-full"), "{case}");
                    assert!(fills_screen(cx, window), "{case}");
                }
                let player = plays(&mac);
                player.play_until(3.);
                let before = heard.samples();
                assert_eq!(before > 0, place == "call", "{case}");

                server.fails(Question::Recordings, refused(code));
                wait(cx, 5);
                assert!(!player.is_there(), "{case}");
                player.play_until(4.);
                assert_eq!(heard.samples(), before, "{case}");
                for id in ["player", "player-line", "leave-full"] {
                    assert!(!is_shown(cx, window, id), "{case}: {id}");
                }
                assert!(!fills_screen(cx, window), "{case}");
                assert_eq!(mac.players.opened.borrow().len(), 1, "{case}");
            }
        }
    }
}

/// During a call it does not take an answer of the server about the list.
#[gpui_kit::test]
fn the_call_itself_says_when_the_right_is_gone(cx: &mut TestAppContext) {
    let server = server(Role::Invited);
    server.set_recording_access(RecordingAccess::Everyone);
    let (window, mac) = open_panel(cx, &server);
    click(cx, window, VIDEO);
    click(cx, window, "player-full");
    server.never_answers(Question::Recordings);
    server.set_recording_access(RecordingAccess::Hosts);
    assert!(!is_shown(cx, window, "leave-full") && !is_shown(cx, window, "player"));
    assert!(mac.players.present().is_none());
    assert!(!fills_screen(cx, window));
}

#[gpui_kit::test]
fn a_server_that_does_not_answer_changes_nothing_about_what_plays(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open_list(cx, &server);
    click(cx, window, MIXED);
    let player = plays(&mac);
    for failure in [Failure::Unreachable, refused(ErrorCode::Internal)] {
        server.fails(Question::Recordings, failure);
        wait(cx, 5);
        assert!(is_shown(cx, window, "files-old") && is_shown(cx, window, "player"));
        assert!(player.is_there() && state(&player) == PlayState::Playing);
    }
    server.never_answers(Question::Recordings);
    wait(cx, 60);
    assert!(player.is_there() && state(&player) == PlayState::Playing);
}

#[gpui_kit::test]
fn a_file_plays_on_when_a_new_list_comes(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open_list(cx, &server);
    click(cx, window, MIXED);
    let player = plays(&mac);
    player.play_until(65.);
    let newer = recorded("newer", UnixMillis(START.0 + DAY));
    server.recordings.borrow_mut().push(newer);
    wait(cx, 5);
    assert_eq!(all(cx, window, "recording-"), ["newer", "last", "first"]);
    assert_eq!(time(cx, window), "1:05 / 18:00");
    assert!(player.is_there() && mac.players.opened.borrow().len() == 1);
    assert!(has_focus(cx, window, MIXED));

    // Somebody has deleted the files on the server.
    let is_other = |one: &RecordingSummary| one.id.0 != "last";
    server.recordings.borrow_mut().retain(is_other);
    wait(cx, 5);
    assert!(!player.is_there() && !is_shown(cx, window, "player"));
}

#[gpui_kit::test]
fn a_file_is_played_with_the_buttons(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open_list(cx, &server);
    assert!(!is_shown(cx, window, "player"));
    click(cx, window, MIXED);
    let player = plays(&mac);
    assert_eq!(player.of.name, "last-mixed.wav");
    assert!(!player.mute);
    assert_eq!(label(cx, window, MIXED).as_deref(), Some("一時停止"));
    let toggle = |cx: &mut TestAppContext| label(cx, window, "player-toggle");
    assert_eq!(toggle(cx).as_deref(), Some("再生を一時停止"));
    // There is nothing to see.
    assert!(!is_shown(cx, window, "player-picture") && !is_shown(cx, window, "player-full"));
    player.play_until(65.9);
    assert_eq!(time(cx, window), "1:05 / 18:00");

    // Both buttons do the same.
    click(cx, window, MIXED);
    assert_eq!(state(&player), PlayState::Paused);
    assert_eq!(toggle(cx).as_deref(), Some("再生を再開"));
    assert_eq!(
        label(cx, window, MIXED).as_deref(),
        Some("全員の音声（ミックス）を再生")
    );
    click(cx, window, "player-toggle");
    assert_eq!(state(&player), PlayState::Playing);
    click(cx, window, "player-toggle");
    assert_eq!(state(&player), PlayState::Paused);

    // A file that is on its way can be stopped as well.
    player.set_state(PlayState::Opening);
    assert_eq!(toggle(cx).as_deref(), Some("再生を一時停止"));

    player.play_until(1080.);
    player.set_state(PlayState::Ended);
    assert_eq!(time(cx, window), "18:00 / 18:00");
    assert_eq!(toggle(cx).as_deref(), Some("再生を再開"));
    click(cx, window, MIXED);
    assert_eq!(state(&player), PlayState::Playing);
    assert_eq!(time(cx, window), "0:00 / 18:00");
    assert_eq!(mac.players.opened.borrow().len(), 1);
}

#[gpui_kit::test]
fn the_line_leads_to_any_place(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open_list(cx, &server);
    click(cx, window, MIXED);
    let player = plays(&mac);
    player.play_until(65.);

    let line = find(cx, window, "player-line");
    assert_eq!(
        (line.role(), line.label()),
        (Some(Aria::Slider), Some("再生位置"))
    );

    // From the button in the row over the one for saving to the player.
    for expected in [SAVE_MIXED, "player-toggle", "player-line"] {
        press(cx, window, "tab");
        assert!(has_focus(cx, window, expected), "{expected}");
    }
    let keys = [
        ("right", "1:06"),
        ("right", "1:07"),
        ("left", "1:06"),
        ("up", "1:07"),
        ("down", "1:06"),
        ("pageup", "2:54"),
        ("pagedown", "1:06"),
        ("end", "18:00"),
        ("right", "18:00"),
        ("home", "0:00"),
        ("left", "0:00"),
    ];
    for (key, place) in keys {
        press(cx, window, key);
        assert_eq!(time(cx, window), format!("{place} / 18:00"), "{key}");
    }
    assert_eq!(state(&player), PlayState::Playing);
    let places: Vec<_> = player.places.take().iter().map(|at| *at as u64).collect();
    assert_eq!(places, [66, 67, 66, 67, 66, 174, 66, 1080, 0]);

    // With the mouse, which may leave the line on the way.
    let line = find(cx, window, "player-line").bounds();
    let at = |x, y| point(x, line.center().y + px(y));
    cx.update_window(window, |_, window, cx| {
        window.pointer_move(line.center(), None, cx);
        window.pointer_down(line.center(), MouseButton::Left, cx);
    })
    .unwrap();
    assert_eq!(time(cx, window), "9:00 / 18:00");
    let drag = |to, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.pointer_move(to, Some(MouseButton::Left), cx);
        })
        .unwrap();
        time(cx, window)
    };
    let quarter = line.left() + px(7.5) + (line.size.width - px(15.)) * 0.25;
    assert_eq!(drag(at(quarter, 200.), cx), "4:30 / 18:00");
    assert_eq!(drag(at(px(0.), 0.), cx), "0:00 / 18:00");
    assert_eq!(drag(at(px(1400.), 0.), cx), "18:00 / 18:00");
    cx.update_window(window, |_, window, cx| {
        window.pointer_up(at(px(1400.), 0.), MouseButton::Left, cx);
        window.pointer_move(line.center(), None, cx);
    })
    .unwrap();
    assert_eq!(time(cx, window), "18:00 / 18:00");
}

/// A file tells its length only after a while, and it may be a bit shorter or longer than the recording was.
#[gpui_kit::test]
fn until_the_file_tells_its_length_that_of_the_recording_counts(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open_list(cx, &server);
    click(cx, window, MIXED);
    let player = plays(&mac);
    player.playback.send_modify(|now| now.length = None);
    assert_eq!(time(cx, window), "0:00 / 18:00");
    player.playback.send_modify(|now| now.length = Some(1078.6));
    assert_eq!(time(cx, window), "0:00 / 17:58");
    // It ends together with the line.
    player.play_until(1078.6);
    let line = find(cx, window, "player-line");
    assert_eq!(line.value(), Some("17:58 / 17:58"));
    assert_eq!(line.numeric_value(), Some(1078.));
}

#[gpui_kit::test]
fn one_file_plays_at_a_time(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open_panel(cx, &server);
    click(cx, window, MIXED);
    let first = plays(&mac);
    click(cx, window, VOICE);
    let second = plays(&mac);
    assert!(!first.is_there() && second.is_there());
    assert_eq!(all(cx, window, "player-line").len(), 1);
    assert_eq!(second.of.name, "last-a.wav");

    // In the other window too.
    click(cx, window, "brand");
    let beside = cx.windows().into_iter().find(|other| *other != window);
    let beside = beside.expect("the dashboard is beside the call");
    click(cx, beside, "recordings-room");
    click(cx, beside, MIXED);
    assert!(!second.is_there() && plays(&mac).is_there());
    assert!(is_shown(cx, beside, "player") && !is_shown(cx, window, "player"));
    let third = plays(&mac);
    click(cx, window, MIXED);
    assert!(!third.is_there() && !is_shown(cx, beside, "player"));
}

#[gpui_kit::test]
fn a_file_that_breaks_off_says_so(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open_list(cx, &server);
    click(cx, window, VIDEO);
    click(cx, window, "player-full");
    let player = plays(&mac);
    player.set_state(PlayState::Failed);
    assert_eq!(label(cx, window, "not-played").as_deref(), Some(NOT_PLAYED));
    assert!(!player.is_there() && !is_shown(cx, window, "leave-full"));
    assert!(!fills_screen(cx, window));
    // The keyboard is where it was before.
    assert!(has_focus(cx, window, VIDEO));

    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "not-played") && is_shown(cx, window, "player"));
    assert!(plays(&mac).is_there());
}

/// A picture takes a while to come after somebody has gone to another place. That may be while nothing plays.
#[gpui_kit::test]
fn a_picture_is_taken_also_while_nothing_plays(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open_list(cx, &server);
    click(cx, window, VIDEO);
    let player = plays(&mac);
    player.picture.replace(Some(picture()));
    look(cx, window, |_| ());
    assert!(player.picture.borrow().is_none());

    click(cx, window, "player-toggle");
    assert_eq!(state(&player), PlayState::Paused);
    player.picture.replace(Some(picture()));
    wait(cx, 1);
    assert!(player.picture.borrow().is_none());
}

#[gpui_kit::test]
fn a_video_can_fill_the_screen(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open_list(cx, &server);
    click(cx, window, VIDEO);
    let player = plays(&mac);
    click(cx, window, "player-full");
    assert_eq!(
        label(cx, window, "leave-full").as_deref(),
        Some("全画面表示を終了")
    );
    assert!(fills_screen(cx, window));
    let whole = look(cx, window, |window| window.viewport_size());
    assert_eq!(find(cx, window, "player-picture").bounds().size, whole);

    // The same controls are there, and the keyboard cannot leave them.
    let round = ["player-toggle", "player-line", "leave-full"];
    for expected in round.into_iter().chain(round) {
        press(cx, window, "tab");
        assert!(has_focus(cx, window, expected), "{expected}");
    }
    click(cx, window, "player-toggle");
    assert_eq!(state(&player), PlayState::Paused);
    click(cx, window, "leave-full");
    assert!(!is_shown(cx, window, "leave-full") && !fills_screen(cx, window));
    assert!(is_shown(cx, window, "player-full") && has_focus(cx, window, "player-full"));

    // By keyboard alone.
    press(cx, window, "enter");
    assert!(fills_screen(cx, window) && has_focus(cx, window, "leave-full"));
    press(cx, window, "escape");
    assert!(!fills_screen(cx, window) && has_focus(cx, window, "player-full"));
    assert!(player.is_there() && mac.players.opened.borrow().len() == 1);

    // A window that has filled the screen before does so afterwards.
    let toggle = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.toggle_fullscreen())
            .unwrap();
    };
    toggle(cx);
    click(cx, window, "player-full");
    assert!(fills_screen(cx, window));
    press(cx, window, "escape");
    assert!(fills_screen(cx, window) && !is_shown(cx, window, "leave-full"));

    // macOS has its own ways out.
    click(cx, window, "player-full");
    toggle(cx);
    assert!(!is_shown(cx, window, "leave-full") && !fills_screen(cx, window));
}

#[gpui_kit::test]
fn in_full_screen_the_controls_go_away_until_somebody_moves(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open_list(cx, &server);
    click(cx, window, VIDEO);
    click(cx, window, "player-full");
    // What they stand on is the only thing there of its size.
    let see = |cx: &mut TestAppContext| {
        look(cx, window, |window| {
            let line = window.find("player-line").bounds().center();
            let whole = window.viewport_size();
            let scale = window.scale_factor();
            let quads = window.painted_quads().into_iter();
            let mut quads = quads.map(|quad| (quad.bounds.map(|side| px(side.0 / scale)), quad));
            quads.any(|(bounds, quad)| {
                bounds.contains(&line)
                    && bounds.size.width > whole.width / 2.
                    && bounds.size.height < px(100.)
                    && bounds.size.height > px(40.)
                    && !quad.background.is_transparent()
            })
        })
    };
    let move_to = |x, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.pointer_move(point(px(x), px(100.)), None, cx);
        })
        .unwrap();
    };
    assert!(see(cx));
    wait(cx, 2);
    move_to(200., cx);
    wait(cx, 2);
    assert!(see(cx));
    wait(cx, 1);
    assert!(!see(cx));
    // A pointer that lies still tells nothing.
    move_to(200., cx);
    assert!(!see(cx));
    move_to(210., cx);
    assert!(see(cx));
    wait(cx, 3);
    assert!(!see(cx));
    press(cx, window, "tab");
    assert!(see(cx));
}

/// As with `--devices synthetic` and `--background`. Nobody is in a call.
#[gpui_kit::test]
fn a_recording_is_mute_where_nothing_may_be_heard(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let mut mac = Mac::with_login(cx);
    mac.outside.aloud = false;
    let window = open_app(cx, &server, &mac, Prefill::default());
    click(cx, window, "recordings-room");
    click(cx, window, MIXED);
    assert!(plays(&mac).mute);
}

/// Keys of the call do nothing while a video fills the window, and the call goes on.
#[gpui_kit::test]
fn a_video_fills_the_screen_during_a_call(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let heard = Arc::new(Heard::default());
    server.sound.replace(Some(heard.clone()));
    let (window, mac) = open_panel(cx, &server);
    click(cx, window, VIDEO);
    let player = plays(&mac);
    assert!(player.mute);
    player.play_until(1.);
    assert!(heard.samples() > 0);
    click(cx, window, "player-full");
    press(cx, window, "m");
    assert_eq!(server.next_command(), None);
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "leave-full") && player.is_there());
    assert!(is_shown(cx, window, "leave") && is_on(cx, window, "records-tab"));
}

/// The call goes on behind it, so somebody may be waiting, or nobody may hear us any more.
#[gpui_kit::test]
fn what_is_urgent_stands_above_a_video_that_fills_the_screen(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    let (window, mac) = open_panel(cx, &server);
    click(cx, window, VIDEO);
    server.asks_to_come_in("参加者B", None);
    wait(cx, 3);
    server.call.send_modify(|call| {
        call.connection = Connection::Reconnecting;
        call.camera = Camera::Failed(MediaFailure::InUse);
    });
    let urgent = ["connection-notice", "requests-notice"];
    let places =
        |cx: &mut TestAppContext| urgent.map(|id| find(cx, window, id).bounds().top().as_f32());
    let before = places(cx);
    click(cx, window, "player-full");
    // Each is there once, at the top of the window and no longer below the bar of the call.
    for notice in urgent {
        assert_eq!(all(cx, window, notice).len(), 1, "{notice}");
        assert!(is_visible(cx, window, notice), "{notice}");
    }
    let now = places(cx);
    assert!(
        now[0] < before[0] && now[0] < now[1] && now[1] < 200.,
        "{now:?}"
    );

    // The keyboard gets there, and does not get to what is behind the video.
    let round = [
        "player-toggle",
        "player-line",
        "leave-full",
        "close-connection",
        "show-requests",
        "close-requests",
    ];
    for _ in round {
        press(cx, window, "tab");
        let reached = |id: &&str| has_focus(cx, window, Box::leak(id.to_string().into_boxed_str()));
        assert!(round.iter().any(reached));
    }
    assert!(!is_visible(cx, window, "try-camera") || !has_focus(cx, window, "try-camera"));
    click(cx, window, "close-connection");
    assert!(!is_shown(cx, window, "connection-notice"));
    assert!(has_focus(cx, window, "show-requests"));
    click(cx, window, "close-requests");
    assert!(!is_shown(cx, window, "requests-notice") && has_focus(cx, window, "leave-full"));
    let player = plays(&mac);
    assert!(player.is_there() && fills_screen(cx, window));

    // Who has just asked is in the panel, and there is no player in that.
    server.asks_to_come_in("参加者C", None);
    wait(cx, 3);
    click(cx, window, "show-requests");
    assert!(!fills_screen(cx, window) && !player.is_there());
    assert!(is_shown(cx, window, "request-参加者C") && has_focus(cx, window, "people-tab"));
    assert!(is_shown(cx, window, "camera-notice"));
}

/// The keyboard would be nowhere otherwise.
#[gpui_kit::test]
fn when_the_list_goes_the_keyboard_stays_on_the_page(cx: &mut TestAppContext) {
    let server = server(Role::Invited);
    server.set_recording_access(RecordingAccess::Everyone);
    let (window, _mac) = open_ended(cx, &server);
    click(cx, window, MIXED);
    assert!(has_focus(cx, window, MIXED));
    server.fails(Question::Recordings, refused(ErrorCode::Forbidden));
    wait(cx, 5);
    assert!(!is_shown(cx, window, "files") && !is_shown(cx, window, "open-records"));
    assert_eq!(walk(cx, window, &["tab", "tab"]), ["brand", "join-again"]);
}

/// The sound of a player goes one way for its whole life, and that is the wrong one after such a change.
#[gpui_kit::test]
fn what_plays_beside_a_call_pauses_when_that_begins_or_ends(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let heard = Arc::new(Heard::default());
    server.sound.replace(Some(heard.clone()));
    let (window, mac) = open_call(cx, &server);
    click(cx, window, "brand");
    let beside = cx.windows().into_iter().find(|other| *other != window);
    let beside = beside.expect("the dashboard is beside the call");
    click(cx, beside, "recordings-room");
    click(cx, beside, MIXED);
    let first = plays(&mac);
    assert!(first.mute);
    first.play_until(65.);

    server.end_call(EndReason::WeLeft);
    assert!(is_shown(cx, window, "ended-page"));
    assert_eq!(state(&first), PlayState::Paused);
    assert_eq!(time(cx, beside), "1:05 / 18:00");
    click(cx, beside, "player-toggle");
    let second = plays(&mac);
    assert!(!first.is_there() && !second.mute);
    assert_eq!(*second.places.borrow(), [65.]);
    assert_eq!(state(&second), PlayState::Playing);
    assert_eq!(time(cx, beside), "1:05 / 18:00");

    // Somebody goes back into the call.
    server.call.send_modify(|call| {
        call.connection = Connection::Online;
    });
    click(cx, window, "join-again");
    click(cx, window, "join");
    assert!(is_shown(cx, window, "leave"));
    assert_eq!(state(&second), PlayState::Paused);
    click(cx, beside, MIXED);
    assert!(plays(&mac).mute && !second.is_there());
}

#[gpui_kit::test]
fn the_last_of_many_recordings_can_be_played(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let many = (0..50).map(|day| recorded(&format!("r{day}"), UnixMillis(START.0 - day * DAY)));
    server.recordings.replace(many.collect());
    let (window, mac) = open_list(cx, &server);
    assert_eq!(all(cx, window, "recording-").len(), 50);
    cx.update_window(window, |_, window, cx| {
        let far = ScrollDelta::Pixels(point(px(0.), px(-100_000.)));
        window.scroll("records-page", far, cx);
    })
    .unwrap();
    click(cx, window, "play-r49-r49-b.wav");
    assert_eq!(plays(&mac).of.name, "r49-b.wav");
    assert!(is_visible(cx, window, "player-line"));
}

/// The folder in which a test saves something. It goes away with the test.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = format!("clowdermeet-records-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn file(&self) -> std::path::PathBuf {
        self.0.join("saved.wav")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The files are written on another thread, whose end no clock of a test knows.
fn wait_until(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str, text: &str) {
    cx.executor().allow_parking();
    for _ in 0..500 {
        if label(cx, window, id).as_deref() == Some(text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{id} says {:?}", label(cx, window, id));
}

/// A file of 2,000 bytes, so that not much has to be written.
fn with_small_file(server: &FakeServer) -> Vec<u8> {
    let content: Vec<u8> = (0..2000).map(|at| (at % 251) as u8).collect();
    server.recordings.borrow_mut()[1].files[1].size_bytes = 2000;
    let mut contents = server.contents.borrow_mut();
    contents.insert("last-mixed.wav".into(), content.clone());
    content
}

fn is_whole(path: &Path, content: &[u8]) -> bool {
    std::fs::read(path).is_ok_and(|saved| saved == content)
}

#[gpui_kit::test]
fn a_file_is_saved_while_its_row_says_how_much_is_there(cx: &mut TestAppContext) {
    let folder = Folder::new("progress");
    let server = server(Role::Host);
    let content = with_small_file(&server);
    let (window, mac) = open_list(cx, &server);

    // Nobody has chosen a place.
    click(cx, window, SAVE_MIXED);
    assert_eq!(*mac.suggested.borrow(), ["last-mixed.wav"]);
    assert_eq!(label(cx, window, SIZE_OF_MIXED).as_deref(), Some("2 KB"));

    mac.place.replace(Some(folder.file()));
    server.stands_still_after.set(Some(860));
    click(cx, window, SAVE_MIXED);
    wait_until(cx, window, SIZE_OF_MIXED, "保存しています… 43%");
    assert_eq!(
        label(cx, window, SAVE_MIXED).as_deref(),
        Some("全員の音声（ミックス）の保存をやめる")
    );
    // The same button stops it, and the keyboard is still on it.
    press(cx, window, "enter");
    assert_eq!(label(cx, window, SIZE_OF_MIXED).as_deref(), Some("2 KB"));
    assert_eq!(
        label(cx, window, SAVE_MIXED).as_deref(),
        Some("全員の音声（ミックス）を保存")
    );
    assert!(has_focus(cx, window, SAVE_MIXED) && !folder.file().exists());

    server.stands_still_after.set(None);
    press(cx, window, "enter");
    wait_until(cx, window, SIZE_OF_MIXED, "保存しました");
    assert!(is_whole(&folder.file(), &content));
    assert_eq!(label(cx, window, "toast").as_deref(), Some("保存しました"));
}

/// Old words make room for new ones, wherever these come from.
#[gpui_kit::test]
fn a_window_says_one_thing_at_a_time(cx: &mut TestAppContext) {
    let folder = Folder::new("words");
    let server = server(Role::Host);
    with_small_file(&server);
    let (window, mac) = open_panel(cx, &server);
    mac.place.replace(Some(folder.file()));
    click(cx, window, SAVE_MIXED);
    wait_until(cx, window, "toast", "保存しました");
    server.call.send_modify(|call| call.sharing = true);
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("画面を共有しています")
    );
    assert_eq!(all(cx, window, "toast").len(), 1);
    server.end_call(EndReason::WeLeft);
    assert!(is_shown(cx, window, "ended-page") && !is_shown(cx, window, "toast"));
}

#[gpui_kit::test]
fn a_file_that_cannot_be_saved_says_so_below_its_row(cx: &mut TestAppContext) {
    let folder = Folder::new("failure");
    let server = server(Role::Host);
    let content = with_small_file(&server);
    let (window, mac) = open_list(cx, &server);
    mac.place.replace(Some(folder.file()));
    server.breaks_off_after.set(Some(860));
    click(cx, window, SAVE_MIXED);
    wait_until(cx, window, "not-saved", NOT_SAVED);
    assert_eq!(label(cx, window, SIZE_OF_MIXED).as_deref(), Some("2 KB"));
    assert!(!folder.file().exists());

    server.breaks_off_after.set(None);
    click(cx, window, SAVE_MIXED);
    wait_until(cx, window, SIZE_OF_MIXED, "保存しました");
    assert!(!is_shown(cx, window, "not-saved"));
    assert!(is_whole(&folder.file(), &content));
}

/// Leaving the list does not stop it, and the words come wherever somebody is by then.
#[gpui_kit::test]
fn a_file_is_saved_on_when_somebody_leaves_the_list(cx: &mut TestAppContext) {
    let folder = Folder::new("elsewhere");
    let server = server(Role::Host);
    let content = with_small_file(&server);
    let (window, mac) = open_panel(cx, &server);
    mac.place.replace(Some(folder.file()));
    server.stands_still_after.set(Some(860));
    click(cx, window, SAVE_MIXED);
    wait_until(cx, window, SIZE_OF_MIXED, "保存しています… 43%");
    server.end_call(EndReason::WeLeft);
    // The page after the call lists the same file.
    wait_until(cx, window, SIZE_OF_MIXED, "保存しています… 43%");
    click(cx, window, "home");
    assert!(is_shown(cx, window, "home-page") && !is_shown(cx, window, "toast"));

    let rest = content[860..].to_vec();
    let pieces = server.standing_still.take().remove(0);
    pieces
        .try_send(Ok(rest))
        .expect("somebody still waits for it");
    wait_until(cx, window, "toast", "保存しました");
    assert!(is_whole(&folder.file(), &content));
    click(cx, window, "recordings-room");
    assert_eq!(
        label(cx, window, SIZE_OF_MIXED).as_deref(),
        Some("保存しました")
    );
}

#[gpui_kit::test]
fn a_long_name_stays_on_its_line(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open_list(cx, &server);
    let names = ["name-last-last-a.wav", "name-last-last-b.wav"];
    let height = find(cx, window, names[0]).bounds().size.height;

    let long = "長すぎる名前".repeat(20);
    if let RecordingFileKind::ParticipantAudio { display_name, .. } =
        &mut server.recordings.borrow_mut()[1].files[2].kind
    {
        *display_name = long.clone();
    }
    wait(cx, 5);
    let name = find(cx, window, names[0]);
    assert_eq!(name.label(), Some(&*format!("{long}の音声")));
    assert_eq!(name.bounds().size.height, height);
    // The buttons beside it are still there to press.
    assert!(is_visible(cx, window, VOICE) && is_visible(cx, window, "save-last-last-a.wav"));
    let other = find(cx, window, names[1]).bounds();
    assert_eq!(name.bounds().size, other.size);
}
