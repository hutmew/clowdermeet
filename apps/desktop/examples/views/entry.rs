//! The page for a link, the page before joining, on the way back into a call, and after it.

use clowdermeet_desktop::call::{Device, DeviceId, MediaFailure, PreviewState};
use clowdermeet_desktop::permission::Permission;
use clowdermeet_desktop::ui::{Pace, words};
use clowdermeet_protocol::EntryAnswer;
use gpui_kit::ScrollDelta;

use super::records::before;
use super::support::devices::device;
use super::support::fake::transcripts::services;
use super::*;

pub fn part() -> Part {
    let mut views: Vec<(&str, Change)> = vec![
        ("link", |view| {
            on_the_page_for_a_link(view);
            view.act(|window, cx| window.input(&link("room"), cx));
            view.act(|window, cx| window.blur(cx));
        }),
        ("link-empty", |view| {
            on_the_page_for_a_link(view);
            view.act(|window, cx| window.blur(cx));
        }),
        ("link-unusable", |view| {
            on_the_page_for_a_link(view);
            view.act(|window, cx| window.input("https://meet.example.com/", cx));
            view.act(|window, cx| window.blur(cx));
        }),
        ("prejoin", |_| {}),
        ("prejoin-camera", |view| {
            let shows = PreviewState::Showing(camera("own"));
            view.devices.camera.replace(shows);
            view.press(&["camera"]);
        }),
        ("prejoin-devices", |view| {
            view.press(&["device-settings"]);
            // In a small window they are below its end.
            view.act(|window, cx| {
                let down = ScrollDelta::Pixels(point(px(0.), px(-400.)));
                window.scroll("prejoin", down, cx);
            });
        }),
        ("prejoin-devices-list", |view| {
            view.press(&["device-settings"]);
            view.focus("device-microphone");
        }),
        ("prejoin-denied", |view| {
            view.devices.permission.send_replace(Permission::Refused);
            view.devices.refuses_camera.set(true);
        }),
        ("prejoin-no-microphone", |view| {
            view.devices.microphones.borrow_mut().clear();
            let failed = PreviewState::Failed(MediaFailure::InUse);
            view.devices.camera.replace(failed);
            view.press(&["camera"]);
        }),
        // Somebody has just tried to switch it on, and macOS has said no before.
        ("prejoin-camera-denied", |view| {
            let failed = PreviewState::Failed(MediaFailure::Denied);
            view.devices.camera.replace(failed);
            view.press(&["camera"]);
        }),
        ("prejoin-loading", |view| {
            view.server.never_answers(Question::Invite);
        }),
        ("prejoin-invalid", |view| {
            view.server.fails(Question::Invite, not_found());
        }),
        ("prejoin-unreachable", |view| {
            view.server.fails(Question::Invite, Failure::Unreachable);
        }),
        ("prejoin-invite-error", |view| {
            let failure = Failure::Refused(ErrorCode::Internal);
            view.server.fails(Question::Invite, failure);
        }),
        ("prejoin-co", |view| {
            view.server.set_role(Role::CoHost);
            view.call.recording = Some(recording(RecordingMode::Video, true));
        }),
        ("prejoin-invited", |view| {
            view.server.set_role(Role::Invited);
        }),
        ("prejoin-guest", |view| {
            as_visitor(view);
            view.call.guest_entry = GuestEntry::Open;
            view.call.recording = Some(recording(RecordingMode::Video, true));
        }),
        ("prejoin-recording-told", |view| {
            as_visitor(view);
            view.call.guest_entry = GuestEntry::Open;
            view.call.recording = Some(recording(RecordingMode::Video, true));
            view.call.text_services = Some(services());
        }),
        ("prejoin-guest-open", |view| {
            as_visitor(view);
            view.call.guest_entry = GuestEntry::Open;
        }),
        ("prejoin-today", |view| {
            view.call.recording = Some(recording(RecordingMode::Video, true));
        }),
        ("prejoin-busy", |view| view.press(&["join"])),
        ("prejoin-error", |view| {
            view.server.answers_again(Question::Join);
            view.server.fails(Question::Join, CallError::Other.into());
            view.press(&["join"]);
        }),
        ("prejoin-hover", |view| view.hover("join")),
        ("prejoin-pressed", |view| view.hold("join")),
        ("prejoin-typing", |view| view.focus("name")),
        ("prejoin-focus", |view| {
            view.focus("name");
            view.act(|window, cx| window.press("tab", cx));
        }),
        ("prejoin-missing", |view| {
            as_visitor(view);
            view.call.guest_entry = GuestEntry::Open;
            view.prefill.name = None;
            view.press(&["join"]);
        }),
        ("prejoin-login", |view| {
            as_visitor(view);
            view.call.guest_entry = GuestEntry::Open;
            view.press(&["login"]);
        }),
        ("prejoin-logged-in", |view| view.prefill.name = None),
        ("prejoin-logged-in-guest", |view| {
            as_stranger(view);
            view.call.guest_entry = GuestEntry::Open;
        }),
        ("prejoin-came-back", |view| {
            view.prefill.problem = Some(words::entry::AWAY_TOO_LONG.into());
        }),
        ("returning", |view| {
            is_in_call(view);
            view.server.never_answers(Question::Rejoin);
            view.end(EndReason::ConnectionLost);
        }),
        ("returning-problem", |view| {
            is_in_call(view);
            view.server.fails(Question::Rejoin, Failure::Unreachable);
            view.end(EndReason::ConnectionLost);
        }),
        ("ended", |view| {
            is_in_call(view);
            has_recordings(view);
            view.end(EndReason::WeLeft);
        }),
        // The way home is there for everybody who is logged in, so this is the one above under the name of the web's.
        ("ended-home", |view| {
            is_in_call(view);
            has_recordings(view);
            view.end(EndReason::WeLeft);
        }),
        ("ended-scrolled", |view| {
            is_in_call(view);
            has_recordings(view);
            view.end(EndReason::WeLeft);
            view.act(|window, cx| {
                let far = ScrollDelta::Pixels(point(px(0.), px(-10_000.)));
                window.scroll("ended-page", far, cx);
            });
        }),
        ("ended-empty", |view| {
            is_in_call(view);
            view.end(EndReason::WeLeft);
        }),
        // It was gone for so long that the place in the call is gone too.
        ("ended-lost", |view| {
            is_in_call(view);
            has_recordings(view);
            let server = view.server.clone();
            view.happens(move || {
                let reconnecting = |call: &mut CallState| {
                    call.connection = Connection::Reconnecting;
                };
                server.call.send_modify(reconnecting);
            });
            let slept = view.slept.clone();
            view.happens(move || slept.set(Duration::from_secs(600)));
            view.end(EndReason::ConnectionLost);
        }),
        ("ended-removed", |view| {
            is_in_call(view);
            has_recordings(view);
            view.end(EndReason::Removed);
        }),
        ("ended-duplicate", |view| {
            is_in_call(view);
            has_recordings(view);
            view.end(EndReason::JoinedElsewhere);
        }),
        ("ended-closed", |view| {
            is_in_call(view);
            has_recordings(view);
            view.end(EndReason::RoomClosed);
        }),
        ("ended-guest", |view| {
            is_in_call(view);
            has_recordings(view);
            as_guest(view);
            view.end(EndReason::WeLeft);
        }),
        // A guest who may see the recordings. The page has no way home for them.
        ("ended-guest-recordings", |view| {
            is_in_call(view);
            has_recordings(view);
            as_guest(view);
            view.call.recording_access = RecordingAccess::Everyone;
            view.end(EndReason::WeLeft);
        }),
    ];
    views.extend(asking());
    Part { start, views }
}

/// The host is about to join, and never gets an answer to that.
fn start() -> View {
    let mut view = View::new(with_link());
    view.call.recording = Some(RecordingState::Idle);
    view.server.never_answers(Question::Join);
    let of_the_system = |name: &str| Device {
        id: DeviceId::OfTheSystem,
        name: name.into(),
    };
    view.devices.microphones.replace(vec![
        of_the_system("システムの既定（内蔵マイク）"),
        device("内蔵マイク"),
        device("ヘッドセット"),
        device("USB マイク"),
    ]);
    view.devices.cameras.replace(vec![
        of_the_system("システムの既定（内蔵カメラ）"),
        device("内蔵カメラ"),
        device("外付けカメラ"),
    ]);
    view.devices.speakers.replace(vec![
        of_the_system("システムの既定（内蔵スピーカー）"),
        device("内蔵スピーカー"),
        device("ヘッドセット"),
    ]);
    view.devices.level.send_replace(19. / 32.);
    view
}

/// Nobody is logged in.
fn on_the_page_for_a_link(view: &mut View) {
    view.server.is_logged_in.set(false);
    view.prefill = Prefill::default();
    view.press(&["by-link"]);
    view.focus("link");
}

fn has_recordings(view: &mut View) {
    view.server.recordings.replace(vec![before(0, |_| {})]);
}

/// For a guest who has to ask.
fn asking() -> Vec<(&'static str, Change)> {
    vec![
        ("prejoin-ask", as_visitor),
        ("prejoin-ask-logged-in", as_stranger),
        ("prejoin-waiting", |view| {
            as_visitor(view);
            view.press(&["ask"]);
        }),
        ("prejoin-waiting-late", |view| {
            as_visitor(view);
            view.prefill.pace.late = Duration::from_millis(100);
            view.press(&["ask"]);
        }),
        ("prejoin-waiting-offline", |view| {
            is_answered(view, EntryAnswer::Waiting);
            view.server.fails(Question::Check, Failure::Unreachable);
        }),
        ("prejoin-waiting-long", |view| {
            is_answered(view, EntryAnswer::Waiting);
            view.prefill.pace.late = Duration::from_millis(100);
            view.server.fails(Question::Check, Failure::Unreachable);
        }),
        ("prejoin-let-in-recorded", |view| {
            let recording_active = true;
            is_answered(view, EntryAnswer::LetIn { recording_active });
        }),
        ("prejoin-let-in-no-call", |view| {
            let recording_active = false;
            is_answered(view, EntryAnswer::LetIn { recording_active });
            view.server.fails(Question::Call, Failure::Unreachable);
        }),
        ("prejoin-refused", |view| {
            is_answered(view, EntryAnswer::Refused);
        }),
        ("prejoin-refused-again", |view| {
            is_answered(view, EntryAnswer::Refused);
            view.prefill.pace.ask_again = Duration::from_millis(100);
        }),
        ("prejoin-ended", |view| {
            is_answered(view, EntryAnswer::Ended)
        }),
        ("prejoin-full", |view| {
            as_visitor(view);
            let full = Failure::Refused(ErrorCode::WaitingFull);
            view.server.fails(Question::Ask, full);
            view.press(&["ask"]);
        }),
        ("prejoin-closed", |view| {
            as_visitor(view);
            view.call.guest_entry = GuestEntry::Closed;
        }),
        ("prejoin-closed-logged-in", |view| {
            as_stranger(view);
            view.call.guest_entry = GuestEntry::Closed;
        }),
    ]
}

/// Somebody without an account.
fn as_visitor(view: &mut View) {
    view.server.is_logged_in.set(false);
    view.server.answers_again(Question::Join);
    view.prefill.name = Some("参加者E".into());
    view.call.guest_entry = GuestEntry::Ask;
}

/// Somebody with an account who is not invited.
fn as_stranger(view: &mut View) {
    as_visitor(view);
    view.server.set_role(Role::Guest);
    view.server.is_logged_in.set(true);
    view.prefill.name = None;
}

/// Asks, and has the answer at once.
fn is_answered(view: &mut View, answer: EntryAnswer) {
    as_visitor(view);
    view.server.entry.set(answer);
    view.prefill.pace = Pace {
        check: Duration::from_millis(100),
        ..Pace::default()
    };
    view.press(&["ask"]);
}

fn is_in_call(view: &mut View) {
    view.server.answers_again(Question::Join);
    view.prefill.join_when_ready = true;
}
