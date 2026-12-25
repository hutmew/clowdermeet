//! Whoever moves between the web and the desktop client has to read the same words for the same thing.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::call::{CallError, EndReason};
use clowdermeet_desktop::ui::recording::{Phase, problem};
use clowdermeet_desktop::ui::room::explain;
use clowdermeet_protocol::{ErrorCode, FailureReason, RecordingMode, RecordingState, UnixMillis};

const WEB: [&str; 2] = [
    include_str!("../../web/src/logic/messages.ts"),
    include_str!("../../web/src/logic/recording.ts"),
];

#[track_caller]
fn assert_same_as_web(text: &str) {
    assert_in_web(text, &format!("\"{text}\""));
}

#[track_caller]
fn assert_in_web(text: &str, source: &str) {
    assert!(
        WEB.iter().any(|file| file.contains(source)),
        "the web client does not say: {text}"
    );
}

#[test]
fn failures() {
    use ErrorCode::*;
    for code in [
        InvalidRequest,
        Unauthorized,
        Forbidden,
        NotFound,
        Conflict,
        Internal,
        Unavailable,
    ] {
        assert_same_as_web(&Failure::Refused(code).to_string());
    }
    assert_same_as_web(&Failure::Unreachable.to_string());
    for error in [
        CallError::Unreachable,
        CallError::Rejected,
        CallError::Other,
    ] {
        assert_same_as_web(&Failure::from(error).to_string());
    }
}

/// A heading on a page of its own in the web client, and a line in the lobby here. For leaving, the
/// design has other words in each of the two.
#[test]
fn ends_of_a_call() {
    use EndReason::*;
    for reason in [JoinedElsewhere, Removed, RoomClosed, ConnectionLost] {
        let (heading, _) = explain(reason).split_once('。').unwrap();
        assert_same_as_web(heading);
    }
}

#[test]
fn recording_marks() {
    use Phase::*;
    for phase in [
        Idle, Starting, Audio, Preparing, Video, Stopping, Failed, Unknown,
    ] {
        let (text, title) = (phase.shown(), phase.name());
        assert_in_web(text, &format!("text: \"{text}\", title: \"{title}\""));
    }
}

#[test]
fn recording_problems() {
    assert_same_as_web(problem(None).unwrap());
    let lost = RecordingState::Recording {
        mode: RecordingMode::Video,
        started_at: UnixMillis(0),
        video_started_at: Some(UnixMillis(5)),
        video_lost: true,
    };
    assert_same_as_web(problem(Some(&lost)).unwrap());
    for reason in [
        FailureReason::CouldNotStart,
        FailureReason::AudioIncomplete,
        FailureReason::Interrupted,
        FailureReason::VideoLost,
    ] {
        let failed = RecordingState::Failed { reason };
        let text = problem(Some(&failed)).unwrap();
        assert_same_as_web(text);
        assert!(!text.contains("録画一覧"), "there is no list here");
    }
}
