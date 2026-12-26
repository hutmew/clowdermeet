//! Draws every view of the app into a file, without a window on the screen, a server or a call.
//!
//!     cargo run -p clowdermeet-desktop --example views -- DIRECTORY [--size WIDTHxHEIGHT] [NAME...]
//!
//! Each view gives `NAME.png` and `NAME.json` with the boxes that were painted, in points. Without
//! names all of them are drawn. The names are those of the design; the views after them show what
//! somebody does on one of these. For a new view add a line to `views`.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::call::pixels::{Copier, Plane, Planes};
use clowdermeet_desktop::call::{
    CallError, CallState, Connection, EndReason, Member, Microphone, Picture, VideoFeed, Voice,
};
use clowdermeet_desktop::ui::account::KeptLogin;
use clowdermeet_desktop::ui::assistant::{self, Assistant};
use clowdermeet_desktop::ui::captions::Words;
use clowdermeet_desktop::ui::lobby::{Pace, Prefill};
use clowdermeet_desktop::ui::notes::{Notes, Todo, Turn};
use clowdermeet_desktop::ui::outside::Outside;
use clowdermeet_desktop::ui::{AppView, frame, theme};
use clowdermeet_protocol::{
    EntryAnswer, ErrorCode, FailureReason, GuestEntry, InvitedPerson, LinkReplaced, LoginToken,
    ParticipantId, RecordingAccess, RecordingMode, RecordingState, Role, UnixMillis,
};
use gpui_kit::prelude::*;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AsyncApp, Bounds, MouseButton, Pixels, Point, Size, Window, WindowBounds,
    WindowOptions, WindowingRequest, point, px, size,
};
use serde_json::json;
use tokio::sync::watch;

#[path = "../tests/support/mod.rs"]
mod support;
use support::fake::{FakeServer, LOGIN, Question, link, meeting, person};

const TITLE: &str = "プロダクトデザイン定例";
const OURSELVES: &str = "参加者A";

/// What a view starts with and what its server says.
struct View {
    name: &'static str,
    prefill: Prefill,
    server: Rc<FakeServer>,
    /// The one to which the link leads.
    call: CallState,
    /// What somebody does in the window before the picture is taken.
    act: fn(&mut Window, &mut App),
    /// What they press after that. Between two of them the page has time to change. The window becomes larger for a
    /// moment if one of them is out of sight.
    then: &'static [&'static str],
    /// How long nothing happens at the end.
    wait: Duration,
}

/// Each is made when its turn comes, so that a recording has always lasted equally long.
fn views() -> impl Iterator<Item = View> {
    let lobby = || View {
        name: "lobby",
        prefill: Prefill {
            link: Some(link("room")),
            name: Some(OURSELVES.into()),
            assistant: Some(nagi()),
            ..Prefill::default()
        },
        server: {
            let server = FakeServer::new(Role::Host);
            server.set_title(TITLE);
            server.never_answers(Question::Join);
            server
        },
        call: CallState {
            recording: Some(RecordingState::Idle),
            ..call()
        },
        act: |_, _| {},
        then: &[],
        wait: Duration::ZERO,
    };
    let with = move |name, change: Change| {
        let mut view = View { name, ..lobby() };
        change(&mut view);
        view
    };
    vec![
        lobby(),
        with("lobby-empty", |view| {
            view.prefill = Prefill::default();
            // With a login the app begins on the dashboard.
            view.server.is_logged_in.set(false);
        }),
        with("lobby-loading", |view| {
            view.server.never_answers(Question::Invite);
        }),
        with("lobby-invalid", |view| {
            view.prefill.link = Some(link("old"));
            view.server.fails(Question::Invite, not_found());
        }),
        with("lobby-guest", |view| {
            view.server.is_logged_in.set(false);
            view.call.recording = Some(recording(RecordingMode::Video, true));
            view.prefill.name = Some("参加者E".into());
        }),
        with("lobby-error", |view| {
            view.prefill.join_when_ready = true;
            view.server.fails(Question::Join, CallError::Other.into());
        }),
        with("lobby-left", |view| {
            view.prefill.ended = Some(EndReason::WeLeft);
        }),
        with("lobby-removed", |view| {
            view.prefill.ended = Some(EndReason::Removed);
        }),
        with("lobby-hover", |view| {
            view.act = |window, cx| window.hover("join", cx);
        }),
        with("lobby-pressed", |view| {
            view.act = |window, cx| {
                let middle = window.find("join").bounds().center();
                window.pointer_move(middle, None, cx);
                window.pointer_down(middle, MouseButton::Left, cx);
            };
        }),
        with("lobby-focus", |view| {
            view.act = |window, cx| {
                window.click("name", cx);
                window.press("tab", cx);
            };
        }),
        with("lobby-typing", |view| {
            view.act = |window, cx| window.click("name", cx);
        }),
        with("lobby-missing", |view| {
            // The name of an account would be filled in by itself.
            view.server.is_logged_in.set(false);
            view.prefill.name = None;
            view.act = |window, cx| window.click("join", cx);
        }),
        with("lobby-toast", |view| {
            view.server.fails(Question::Invite, not_found());
            view.act = |window, cx| {
                window.click("name", cx);
                window.press("enter", cx);
            };
        }),
        with("lobby-joining", |view| {
            view.act = |window, cx| window.click("join", cx);
        }),
    ]
    .into_iter()
    .chain(entry().map(move |(name, change)| {
        let mut view = with(name, |view| {
            without_nagi(view);
            view.server.is_logged_in.set(false);
            view.server.answers_again(Question::Join);
            view.prefill.name = Some("参加者E".into());
            view.call.guest_entry = GuestEntry::Ask;
        });
        change(&mut view);
        view
    }))
    .chain(pages().map(move |(name, change)| {
        let mut view = with(name, |view| {
            view.prefill = Prefill::default();
            view.call.guest_entry = GuestEntry::Ask;
            fill_dashboard(&view.server);
        });
        change(&mut view);
        view
    }))
    .chain(rooms().map(move |(name, change)| {
        let mut view = lobby();
        view.name = name;
        view.prefill.join_when_ready = true;
        view.server.answers_again(Question::Join);
        view.call = call();
        change(&mut view);
        view
    }))
}

type Change = fn(&mut View);

/// The lobby without the AI participant, for a guest who has to ask unless the view says something else.
fn entry() -> impl Iterator<Item = (&'static str, Change)> {
    let entry: Vec<(&str, Change)> = vec![
        ("lobby-login", |view| {
            view.call.guest_entry = GuestEntry::Open;
        }),
        ("lobby-login-waiting", |view| {
            view.call.guest_entry = GuestEntry::Open;
            view.then = &["login"];
        }),
        ("lobby-login-late", |view| {
            view.call.guest_entry = GuestEntry::Open;
            view.server
                .fails(Question::StartLogin, Failure::LoginTooLate);
            view.then = &["login"];
        }),
        ("lobby-logged-in", |view| {
            view.server.is_logged_in.set(true);
            view.prefill.name = None;
        }),
        ("lobby-logged-in-guest", |view| {
            logged_in_guest(view);
            view.call.guest_entry = GuestEntry::Open;
        }),
        ("lobby-ask", |_| {}),
        ("lobby-ask-logged-in", logged_in_guest),
        ("lobby-waiting", |view| view.then = &["ask"]),
        ("lobby-waiting-late", |view| {
            view.prefill.pace.late = Duration::from_millis(100);
            view.then = &["ask"];
        }),
        ("lobby-waiting-offline", |view| {
            is_answered(view, EntryAnswer::Waiting);
            let away = CallError::Unreachable.into();
            view.server.fails(Question::Check, away);
        }),
        ("lobby-waiting-long", |view| {
            is_answered(view, EntryAnswer::Waiting);
            view.prefill.pace.late = Duration::from_millis(100);
            let away = CallError::Unreachable.into();
            view.server.fails(Question::Check, away);
        }),
        ("lobby-let-in-recorded", |view| {
            let recording_active = true;
            is_answered(view, EntryAnswer::LetIn { recording_active });
        }),
        ("lobby-let-in-no-call", |view| {
            let recording_active = false;
            is_answered(view, EntryAnswer::LetIn { recording_active });
            let away = CallError::Unreachable.into();
            view.server.fails(Question::Call, away);
        }),
        ("lobby-refused", |view| {
            is_answered(view, EntryAnswer::Refused);
        }),
        ("lobby-refused-again", |view| {
            is_answered(view, EntryAnswer::Refused);
            view.prefill.pace.ask_again = Duration::from_millis(100);
        }),
        ("lobby-ended", |view| is_answered(view, EntryAnswer::Ended)),
        ("lobby-full", |view| {
            let full = Failure::Refused(ErrorCode::WaitingFull);
            view.server.fails(Question::Ask, full);
            view.then = &["ask"];
        }),
        ("lobby-closed", |view| {
            view.call.guest_entry = GuestEntry::Closed;
        }),
        ("lobby-closed-logged-in", |view| {
            logged_in_guest(view);
            view.call.guest_entry = GuestEntry::Closed;
        }),
    ];
    entry.into_iter()
}

/// Somebody with an account who is not invited.
fn logged_in_guest(view: &mut View) {
    view.server.set_role(Role::Guest);
    view.server.is_logged_in.set(true);
    view.prefill.name = None;
}

/// Asks, and has the answer at once.
fn is_answered(view: &mut View, answer: EntryAnswer) {
    view.server.entry.set(answer);
    view.prefill.pace = Pace {
        check: Duration::from_millis(100),
        ..Pace::default()
    };
    view.then = &["ask"];
}

/// The dashboard and what somebody does from there.
fn pages() -> impl Iterator<Item = (&'static str, Change)> {
    let pages: Vec<(&str, Change)> = vec![
        ("home", |_| {}),
        ("home-empty", |view| {
            view.server.meetings.borrow_mut().clear();
        }),
        ("home-loading", |view| {
            view.server.never_answers(Question::Meetings);
        }),
        ("home-unreachable", |view| {
            view.server.fails(Question::Meetings, unreachable());
        }),
        ("home-stale", |view| {
            view.server
                .fails_after(1, Question::Meetings, unreachable());
            // Until it asks again.
            view.wait = Duration::from_secs(10);
        }),
        ("home-menu", |view| {
            view.server.account.borrow_mut().is_admin = true;
            view.act = |window, cx| tap(&["account"], window, cx);
        }),
        ("home-many", |view| {
            let title = "来年度のホーム画面リニューアルに向けた先行公開の対象と日程を決める臨時の打ち合わせ";
            let mut meetings = view.server.meetings.borrow_mut();
            meetings[0].title = title.into();
            for number in 1..=20 {
                let title = format!("進捗の共有 {number}");
                let id = format!("another-{number}");
                meetings.push(meeting(&id, &title, Role::Host, GuestEntry::Ask));
            }
        }),
        ("home-no-link", |view| {
            view.act = |window, cx| {
                window.click("link", cx);
                window.input("これはリンクではありません", cx);
            };
            view.then = &["join-by-link"];
        }),
        ("create", |view| view.then = &["new-meeting"]),
        ("create-people", |view| {
            view.then = &[
                "new-meeting",
                "add-person",
                "add-account-b",
                "add-person",
                "add-account-c",
                "co-host-account-b",
                "recording-access-everyone",
            ];
        }),
        ("create-people-menu", |view| {
            many_people(view);
            view.then = &["new-meeting", "add-person"];
        }),
        ("create-error", |view| {
            view.server.fails(Question::Create, unreachable());
            view.then = &["new-meeting", "create"];
        }),
        ("create-people-failed", |view| {
            view.server.fails(Question::People, unreachable());
            view.then = &["new-meeting"];
        }),
        ("create-nobody", |view| {
            view.server.people.borrow_mut().clear();
            view.then = &["new-meeting"];
        }),
        ("meeting", |view| view.then = &["settings-room"]),
        ("meeting-created", |view| {
            view.then = &["new-meeting", "create"];
        }),
        ("meeting-co-host", |view| {
            as_co_host(&view.server);
            view.then = &["settings-room"];
        }),
        ("meeting-new-link", |view| {
            view.then = &["settings-room", "new-link"];
        }),
        ("meeting-failed", |view| {
            view.server.fails(Question::Change, unreachable());
            view.then = &["settings-room", "guest-entry-open"];
        }),
        ("meeting-many", |view| {
            many_people(view);
            invite_everybody(&view.server);
            view.then = &["settings-room"];
        }),
    ];
    pages.into_iter()
}

fn unreachable() -> Failure {
    CallError::Unreachable.into()
}

/// The meeting of the call is the first one, and there are some others.
fn fill_dashboard(server: &FakeServer) {
    server.set_guest_entry(GuestEntry::Ask);
    server.asks_to_come_in("参加者E", None);
    fill_settings(server);
    // By the clock of a Mac in Japan: 14:00 on the 9th of March.
    const FIRST: u64 = 1_773_032_400_000;
    const HOUR: u64 = 60 * 60 * 1000;
    let mut meetings = server.meetings.borrow_mut();
    meetings[0].people_inside = 4;
    let mut others = [
        meeting(
            "review",
            "ホーム画面のレビュー",
            Role::CoHost,
            GuestEntry::Ask,
        ),
        meeting("weekly", "週次の進捗確認", Role::Host, GuestEntry::Closed),
        meeting("release", "先行公開の準備", Role::Invited, GuestEntry::Ask),
        meeting(
            "retrospective",
            "四半期の振り返り",
            Role::Invited,
            GuestEntry::Ask,
        ),
    ];
    others[2].recording_access = RecordingAccess::Everyone;
    meetings.extend(others);
    let ago = [0, 27, 72, 170, 24 * 200];
    for (meeting, hours) in meetings.iter_mut().zip(ago) {
        meeting.last_used_at = UnixMillis(FIRST - hours * HOUR);
    }
}

/// 参加者B is a co-host and 参加者C is invited.
fn fill_settings(server: &FakeServer) {
    let mut meetings = server.meetings.borrow_mut();
    let control = meetings[0].control.as_mut().expect("we are the host");
    control.invited = [("b", true), ("c", false)]
        .map(|(letter, co_host)| InvitedPerson {
            person: person(letter),
            co_host,
        })
        .into();
}

fn as_co_host(server: &FakeServer) {
    server.set_role(Role::CoHost);
    fill_settings(server);
    let mut meetings = server.meetings.borrow_mut();
    let control = meetings[0].control.as_mut().expect("we are a co-host");
    control.invited[0].person = person("a");
    control.link_replaced = Some(LinkReplaced {
        by: person("b"),
        at: UnixMillis(1_773_032_400_000),
    });
}

/// More than fit into a list.
fn many_people(view: &mut View) {
    let mut people = view.server.people.borrow_mut();
    people.extend(["e", "f"].map(person));
    people.extend((1..=20).map(|number| person(&format!("f-{number}"))));
}

fn invite_everybody(server: &FakeServer) {
    let people = server.people.borrow().clone();
    let mut meetings = server.meetings.borrow_mut();
    let control = meetings[0].control.as_mut().expect("we are the host");
    control.invited = people
        .into_iter()
        .enumerate()
        .map(|(at, person)| InvitedPerson {
            person,
            co_host: at < 10,
        })
        .collect();
}

/// The views of the room. Those whose names begin with `real` are what people see today, while the
/// product has no AI participant.
fn rooms() -> impl Iterator<Item = (&'static str, Change)> {
    let rooms: Vec<(&str, Change)> = vec![
        ("desktop", |_| {}),
        ("desktop-guest", as_guest),
        ("desktop-people", |view| {
            view.act = |window, cx| tap(&["people"], window, cx);
        }),
        ("desktop-stage", |view| view.act = to_stage),
        ("desktop-wait", |view| {
            view.call.members.truncate(1);
            view.call.recording = Some(RecordingState::Idle);
            view.nagi().voice = assistant::Voice::Listening;
        }),
        ("desktop-off", |view| {
            for member in &mut view.call.members {
                member.video = None;
            }
            view.nagi().voice = assistant::Voice::Listening;
        }),
        ("desktop-idle", |view| {
            view.call.recording = Some(RecordingState::Idle);
        }),
        ("desktop-audio", |view| {
            view.call.recording = Some(recording(RecordingMode::Audio, false));
        }),
        ("desktop-reconnect", |view| {
            view.call.connection = Connection::Reconnecting;
        }),
        ("desktop-denied", |view| {
            view.call.microphone = Microphone::Refused;
            view.call.members[0].voice = Voice::Muted;
        }),
        ("desktop-record-menu", |view| {
            view.act = |window, cx| tap(&["recording"], window, cx);
        }),
        ("desktop-more-menu", |view| {
            view.act = |window, cx| tap(&["more"], window, cx);
        }),
        ("desktop-talk", speaking),
        ("desktop-stopped", |view| {
            view.nagi().voice = assistant::Voice::Stopped;
        }),
        ("desktop-stage-talk", |view| {
            speaking(view);
            view.act = to_stage;
        }),
        ("desktop-stage-notes", |view| {
            view.act = |window, cx| tap(&["stage", "notes"], window, cx);
        }),
        ("desktop-stage-pinned", |view| {
            view.act = |window, cx| tap(&["pin-参加者B"], window, cx);
        }),
        ("desktop-transcript", |view| {
            view.act = |window, cx| tap(&["transcript-tab"], window, cx);
        }),
        ("desktop-question", |view| {
            view.nagi().notes.answer = Some((
                "今の決定事項は？".into(),
                "今の決定事項は、検索バーを上部に固定し、最近使った項目を3件に絞ることです。先行公開の範囲はまだ決まっていません。".into(),
            ));
        }),
        ("desktop-closed", |view| {
            view.act = |window, cx| tap(&["close-panel"], window, cx);
        }),
        ("desktop-tile-hover", |view| {
            view.act = |window, cx| window.hover("name-参加者B", cx);
        }),
        ("desktop-muted", |view| {
            view.call.microphone = Microphone::Muted;
            view.call.members[0].voice = Voice::Muted;
        }),
        ("desktop-layout-menu", |view| {
            view.act = |window, cx| tap(&["more", "more-layout"], window, cx);
        }),
        ("desktop-audio-menu", |view| {
            view.call.recording = Some(recording(RecordingMode::Audio, false));
            view.act = |window, cx| tap(&["recording"], window, cx);
        }),
        ("desktop-idle-menu", |view| {
            view.call.recording = Some(RecordingState::Idle);
            view.act = |window, cx| tap(&["record"], window, cx);
        }),
        ("desktop-failed", |view| {
            let reason = FailureReason::Interrupted;
            view.call.recording = Some(RecordingState::Failed { reason });
        }),
        ("desktop-unknown", |view| view.call.recording = None),
        ("desktop-preparing", |view| {
            view.call.recording = Some(recording(RecordingMode::Video, false));
        }),
        ("desktop-starting", |view| {
            view.call.recording = Some(RecordingState::Starting);
        }),
        ("desktop-stopping", |view| {
            view.call.recording = Some(RecordingState::Stopping);
        }),
        ("real", without_nagi),
        ("real-people", |view| {
            without_nagi(view);
            view.act = |window, cx| tap(&["people"], window, cx);
        }),
        ("real-stage", |view| {
            without_nagi(view);
            view.act = to_stage;
        }),
        ("real-stage-people", |view| {
            without_nagi(view);
            view.act = |window, cx| tap(&["stage", "people"], window, cx);
        }),
        ("real-wait", |view| {
            without_nagi(view);
            view.call.members.truncate(1);
            view.call.recording = Some(RecordingState::Idle);
        }),
        ("real-guest", |view| {
            as_guest(view);
            without_nagi(view);
        }),
        ("real-reconnect", |view| {
            without_nagi(view);
            view.call.connection = Connection::Reconnecting;
        }),
        // From here on the design has no picture.
        ("real-many", many),
        ("real-many-stage", |view| {
            many(view);
            view.act = |window, cx| tap(&["stage", "people"], window, cx);
        }),
        ("real-screen", |view| {
            shares_screen(view);
            view.act = to_stage;
        }),
        ("real-screen-grid", shares_screen),
        ("real-long", |view| {
            without_nagi(view);
            let title = "来年度のホーム画面リニューアルに向けた先行公開の対象と日程を決める臨時の打ち合わせ";
            view.server.set_title(title);
            for member in &mut view.call.members {
                member.name = format!(
                    "{}（プロダクトデザイン部 第一グループ 東京オフィス）",
                    member.name
                );
            }
            view.act = |window, cx| tap(&["people"], window, cx);
        }),
        ("real-problems", |view| {
            without_nagi(view);
            view.call.microphone = Microphone::Unsent { muted: false };
            let mut lost = recording(RecordingMode::Video, true);
            if let RecordingState::Recording { video_lost, .. } = &mut lost {
                *video_lost = true;
            }
            view.call.recording = Some(lost);
        }),
        ("real-more-menu", |view| {
            without_nagi(view);
            view.act = |window, cx| tap(&["more"], window, cx);
        }),
        ("real-request", |view| {
            without_nagi(view);
            view.call.guest_entry = GuestEntry::Ask;
            view.server.asks_to_come_in("参加者E", None);
        }),
        ("real-requests", |view| {
            without_nagi(view);
            view.call.guest_entry = GuestEntry::Ask;
            view.server.asks_to_come_in("参加者E", None);
            view.server.asks_to_come_in("参加者F", Some("参加者F"));
            view.then = &["show-requests"];
        }),
        ("real-requests-failed", |view| {
            without_nagi(view);
            view.call.guest_entry = GuestEntry::Ask;
            let name =
                "とても長い名前の参加者Eがプロダクトデザイン部の第一グループから参加したいそうです";
            view.server.asks_to_come_in(name, None);
            view.server.fails(Question::Answer, unreachable());
            view.then = &[
                "people",
                "refuse-とても長い名前の参加者Eがプロダクトデザイン部の第一グループから参加したいそうです",
            ];
        }),
        ("real-settings", |view| {
            without_nagi(view);
            view.call.guest_entry = GuestEntry::Ask;
            fill_settings(&view.server);
            view.then = &["people", "meeting-settings"];
        }),
        ("real-settings-co", |view| {
            without_nagi(view);
            view.call.guest_entry = GuestEntry::Ask;
            as_co_host(&view.server);
            view.call.members[0].role = Role::CoHost;
            view.call.members[2].role = Role::Host;
            view.then = &["people", "meeting-settings"];
        }),
        ("real-settings-new-link", |view| {
            without_nagi(view);
            view.then = &["people", "meeting-settings", "new-link"];
        }),
        ("real-remove-open", |view| {
            without_nagi(view);
            view.then = &["people", "remove-参加者D"];
        }),
        ("real-remove-invited", |view| {
            without_nagi(view);
            view.call.guest_entry = GuestEntry::Ask;
            view.call.members[3].role = Role::Invited;
            view.then = &["people", "remove-参加者D"];
        }),
        ("real-login", |view| {
            as_guest(view);
            without_nagi(view);
            view.then = &["more", "more-login"];
        }),
        ("real-login-stranger", |view| {
            as_guest(view);
            without_nagi(view);
            view.server.set_role(Role::Guest);
            view.server.is_logged_in.set(true);
            view.then = &["more", "more-login"];
        }),
    ];
    rooms.into_iter()
}

impl View {
    fn nagi(&mut self) -> &mut Assistant {
        self.prefill.assistant.as_mut().expect("it is in the room")
    }
}

fn not_found() -> Failure {
    Failure::Refused(ErrorCode::NotFound)
}

fn without_nagi(view: &mut View) {
    view.prefill.assistant = None;
}

fn many(view: &mut View) {
    without_nagi(view);
    let members = &mut view.call.members;
    let more = (1..=8).map(|number| format!("参加者F-{number}"));
    let names = ["参加者E", "参加者F"].map(str::to_owned);
    for (at, name) in names.into_iter().chain(more).enumerate() {
        members.push(Member {
            id: ParticipantId(name.clone()),
            video: (at < 5).then(|| camera(&name)),
            name,
            role: Role::Guest,
            is_self: false,
            voice: Voice::Quiet,
        });
    }
}

fn shares_screen(view: &mut View) {
    without_nagi(view);
    let shared = view.call.members[2].video.as_mut();
    shared.expect("they have a camera").is_screen = true;
}

fn as_guest(view: &mut View) {
    view.server.is_logged_in.set(false);
    let members = &mut view.call.members;
    members[0].name = "参加者E".into();
    members[1].role = Role::Host;
}

/// The AI participant has the floor, so nobody else is speaking.
fn speaking(view: &mut View) {
    view.call.members[1].voice = Voice::Quiet;
    view.nagi().voice = assistant::Voice::Speaking {
        text: "反応を見て、翌週に対象を広げましょう。".into(),
    };
    view.nagi().transcript.push(turn(
        "ナギ",
        "14:23",
        "まずは、既存ユーザーの10%に公開しませんか。反応を見て、翌週に対象を広げましょう。",
        "",
    ));
}

fn to_stage(window: &mut Window, cx: &mut App) {
    tap(&["stage"], window, cx);
}

/// Clicks on one after the other and takes the pointer away.
fn tap(ids: &[&'static str], window: &mut Window, cx: &mut App) {
    for id in ids {
        window.render_frame(cx);
        window.click(*id, cx);
        window.pointer_move(point(px(1.), px(1.)), None, cx);
    }
    window.blur(cx);
}

/// For 18 minutes and 42 seconds.
fn recording(mode: RecordingMode, has_video: bool) -> RecordingState {
    let started_at = UnixMillis::from(SystemTime::now() - Duration::from_millis(1_120_900));
    RecordingState::Recording {
        mode,
        started_at,
        video_started_at: has_video.then_some(started_at),
        video_lost: false,
    }
}

/// The AI participant of the design, as if it had listened for a while.
fn nagi() -> Assistant {
    let task = |text: &'static str, who: &'static str| Todo {
        text: text.into(),
        who: who.into(),
        is_done: false,
    };
    Assistant {
        name: "ナギ".into(),
        plan: "音声で参加します。挙手したら、発言を許可できます。".into(),
        voice: assistant::Voice::Hand {
            about: "先行公開の対象について提案があります。".into(),
        },
        notes: Notes {
            summary: "ホーム画面の新しいデザインが決まりました。今は、先行公開の対象とスケジュールを話し合っています。".into(),
            written: "たった今".into(),
            decisions: vec![
                "検索バーをホーム画面の上部に固定する".into(),
                "最近使った項目を3件まで表示する".into(),
            ],
            tasks: vec![
                task("最終デザインを金曜までに共有", "参加者C"),
                task("先行公開の手順をまとめる", "参加者B"),
            ],
            answer: None,
        },
        transcript: vec![
            turn("参加者B", "14:18", "検索は毎日使うので、スクロールしても見える場所がいいですね。", ""),
            turn("参加者C", "14:19", "では、検索バーは画面上部に固定しましょう。", "検索バーは画面上部に固定"),
            turn("参加者D", "14:20", "最近使った項目は、3件あれば十分だと思います。", ""),
            turn("参加者A", "14:21", "それで進めましょう。最終デザインはいつ頃共有できそうですか？", ""),
            turn("参加者C", "14:22", "金曜までに共有します。先行公開はどのくらいの人数で始めますか？", ""),
        ],
        words: Some(Words {
            name: "参加者C".into(),
            text: "先行公開はどのくらいの人数で始めますか？".into(),
            is_assistant: false,
        }),
        on_ask: Rc::new(|_, _, _| {}),
    }
}

fn turn(who: &'static str, time: &'static str, text: &'static str, marked: &str) -> Turn {
    let marked = text
        .find(marked)
        .filter(|_| !marked.is_empty())
        .map(|start| start..start + marked.len());
    Turn {
        who: who.into(),
        is_assistant: who == "ナギ",
        time: time.into(),
        text: text.into(),
        marked,
        is_cut_off: false,
    }
}

/// A camera that shows nothing but grey.
fn camera(track: &str) -> VideoFeed {
    const WIDTH: usize = 64;
    const HEIGHT: usize = 36;
    let bright = [80; WIDTH * HEIGHT];
    let colors = [128; WIDTH * HEIGHT / 4];
    let color = || Plane {
        bytes: &colors,
        stride: WIDTH / 2,
    };
    let planes = Planes {
        width: WIDTH,
        height: HEIGHT,
        y: Plane {
            bytes: &bright,
            stride: WIDTH,
        },
        u: color(),
        v: color(),
    };
    let picture = Picture {
        pixels: Copier::default().copy(&planes).expect("a small picture"),
        number: 1,
    };
    VideoFeed {
        track: track.into(),
        is_screen: false,
        pictures: watch::channel(Some(picture)).1,
        meter: Arc::default(),
    }
}

/// The call that the views of the room start from.
fn call() -> CallState {
    let member = |name: &str, role, voice| Member {
        id: ParticipantId(name.into()),
        name: name.into(),
        role,
        is_self: name == OURSELVES,
        voice,
        video: (name != OURSELVES).then(|| camera(name)),
    };
    CallState {
        connection: Connection::Online,
        microphone: Microphone::On,
        members: vec![
            member(OURSELVES, Role::Host, Voice::Quiet),
            member("参加者C", Role::Guest, Voice::Speaking),
            member("参加者B", Role::CoHost, Voice::Quiet),
            member("参加者D", Role::Guest, Voice::Muted),
        ],
        recording: Some(recording(RecordingMode::Video, true)),
        guest_entry: GuestEntry::Open,
    }
}

/// The window that the design is drawn for.
const DESIGN: Size<Pixels> = size(px(1440.), px(900.));

fn main() {
    let mut arguments = std::env::args().skip(1);
    let directory = arguments.next().expect("a directory for the pictures");
    let mut wanted: Vec<String> = arguments.collect();
    let mut page = DESIGN;
    if let Some(at) = wanted.iter().position(|argument| argument == "--size") {
        let given = wanted.drain(at..at + 2).nth(1).expect("a size");
        let (width, height) = given.split_once('x').expect("WIDTHxHEIGHT");
        let points = |text: &str| px(text.parse().expect("a number of points"));
        page = size(points(width), points(height));
    }
    std::fs::create_dir_all(&directory).expect("the directory can be made");

    let application = gpui_kit::application().with_windowing(WindowingRequest::Headless);
    application.run(move |cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        cx.set_reduce_motion(true);
        cx.spawn(async move |cx| {
            for view in views() {
                if wanted.is_empty() || wanted.iter().any(|name| name == view.name) {
                    let name = view.name;
                    draw(view, page, Path::new(&directory), cx).await;
                    println!("{name}");
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

async fn draw(view: View, page: Size<Pixels>, directory: &Path, cx: &mut AsyncApp) {
    let roomy = page.max(&DESIGN);
    let View {
        name,
        prefill,
        server,
        call,
        act,
        then,
        wait,
    } = view;
    let guest_entry = call.guest_entry;
    server.call.send_replace(call);
    // The meeting and its link follow the call, so that a view has to set it in one place only.
    server.set_guest_entry(guest_entry);
    let outside = Outside::in_background();
    if server.is_logged_in.get() {
        let login = KeptLogin {
            token: LoginToken(LOGIN.into()),
            name: OURSELVES.into(),
        };
        let written = cx.update(|cx| outside.logins.write(&login, cx));
        written.await.expect("it is only kept in memory");
    }
    let opening = cx.update(|cx| {
        let bounds = Bounds::centered(None, page, cx);
        let hidden = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Leaves the whole window to the page.
            titlebar: Some(frame::titlebar("")),
            show: false,
            focus: false,
            ..WindowOptions::default()
        };
        gpui_kit::open_window(hidden, cx, |window, cx| {
            cx.new(|cx| AppView::new(server, outside, prefill, window, cx))
        })
    });
    let (window, _view) = opening.await.expect("the window opens");
    window
        // AppKit gives a new window a point more than it was asked for.
        .update(cx, |_, window, _| window.resize(page))
        .expect("the window is open");
    // A hidden window draws nothing by itself, and the lobby waits before it asks about a link.
    settle(window, cx).await;
    window
        .update(cx, |_, window, cx| {
            // The design shows nothing with the keyboard in it.
            window.blur(cx);
            window.render_frame(cx);
            act(window, cx);
        })
        .expect("the window is still open");
    settle(window, cx).await;
    for id in then {
        // Some things go away when the window becomes small, so it only becomes larger if it has to.
        let is_in_sight = window
            .update(cx, |_, window, _| {
                let sight = Bounds::from_corners(Point::default(), page.into());
                let one = window.try_find(*id);
                one.is_some_and(|one| one.visible() && sight.contains(&one.bounds().center()))
            })
            .expect("the window is still open");
        if !is_in_sight {
            resize(window, roomy, cx).await;
        }
        window
            .update(cx, |_, window, cx| tap(&[id], window, cx))
            .expect("the window is still open");
        settle(window, cx).await;
        resize(window, page, cx).await;
    }
    cx.background_executor().timer(wait).await;
    settle(window, cx).await;
    window
        .update(cx, |_, window, _| {
            assert_eq!(window.viewport_size(), page);
            save(window, &directory.join(name));
            window.remove_window();
        })
        .expect("the window is still open");
}

async fn resize(window: AnyWindowHandle, to: Size<Pixels>, cx: &mut AsyncApp) {
    let is_new = window
        .update(cx, |_, window, _| {
            let is_new = window.viewport_size() != to;
            window.resize(to);
            is_new
        })
        .expect("the window is still open");
    if is_new {
        settle(window, cx).await;
    }
}

async fn settle(window: AnyWindowHandle, cx: &mut AsyncApp) {
    for _ in 0..5 {
        cx.background_executor()
            .timer(Duration::from_millis(150))
            .await;
        window
            .update(cx, |_, window, cx| window.render_frame(cx))
            .expect("the window is still open");
    }
}

fn save(window: &Window, path: &Path) {
    let picture = window.render_to_image().expect("a picture of our window");
    picture
        .save(path.with_extension("png"))
        .expect("the picture is saved");
    let scale = window.scale_factor();
    let points = |length: f32| (length / scale * 100.).round() / 100.;
    let boxes: Vec<_> = window
        .painted_quads()
        .into_iter()
        .map(|quad| {
            let Bounds { origin, size } = quad.bounds;
            let sides = [origin.x, origin.y, size.width, size.height];
            json!({
                "box": sides.map(|side| points(side.0)).to_vec(),
                "border": points(quad.border_widths.top.0),
                "radius": points(quad.corner_radii.top_left.0),
            })
        })
        .collect();
    let json = serde_json::to_string(&boxes).expect("plain values");
    std::fs::write(path.with_extension("json"), json).expect("the boxes are saved");
}
