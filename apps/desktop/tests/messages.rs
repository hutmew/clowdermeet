//! Whoever moves between the web and the desktop client has to read the same words for the same thing.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::call::{CallError, EndReason};
use clowdermeet_desktop::ui::recording::{Notice, notice};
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

#[test]
fn ends_of_a_call() {
    use EndReason::*;
    for reason in [JoinedElsewhere, Removed, RoomClosed, ConnectionLost] {
        assert_same_as_web(&explain(reason).unwrap());
    }
}

#[test]
fn recording_notices() {
    let shown = |state: Option<&RecordingState>| notice(state, UnixMillis(0)).unwrap();
    assert_same_as_web(shown(None).text());
    assert_same_as_web(shown(Some(&RecordingState::Starting)).text());
    assert_same_as_web(shown(Some(&RecordingState::Stopping)).text());
    for reason in [
        FailureReason::CouldNotStart,
        FailureReason::AudioIncomplete,
        FailureReason::Interrupted,
        FailureReason::VideoLost,
    ] {
        let failed = RecordingState::Failed { reason };
        let notice = shown(Some(&failed));
        // The web client may go on with where the files are.
        assert_in_web(notice.text(), &format!("\"{}", notice.text()));
        assert!(!notice.text().contains("録画一覧"), "there is no list here");
    }
    for (mode, video_started_at) in [
        (RecordingMode::Audio, None),
        (RecordingMode::Video, None),
        (RecordingMode::Video, Some(UnixMillis(5))),
    ] {
        let recording = |video_lost| {
            let state = RecordingState::Recording {
                mode,
                started_at: UnixMillis(0),
                video_started_at,
                video_lost,
            };
            let Notice::On { text, .. } = shown(Some(&state)) else {
                panic!("people are being recorded");
            };
            text
        };
        assert_same_as_web(&recording(false));
        // The web client puts this together from the same two parts.
        let lost = recording(true);
        assert_same_as_web(lost.strip_prefix(&recording(false)).unwrap());
    }
}
