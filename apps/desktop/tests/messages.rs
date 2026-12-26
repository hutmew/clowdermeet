//! Whoever moves between the web and the desktop client has to read the same words for the same thing.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::call::{CallError, EndReason};
use clowdermeet_desktop::ui::recording::{Phase, problem};
use clowdermeet_desktop::ui::room::explain;
use clowdermeet_desktop::ui::words;
use clowdermeet_protocol::{
    ErrorCode, FailureReason, GuestEntry, RecordingAccess, RecordingMode, RecordingState, Role,
    UnixMillis,
};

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

/// The web client fills in the same names at the same places. They are written here as they stand there.
#[track_caller]
fn assert_same_with_names(text: &str) {
    assert_in_web(text, &format!("`{text}`"));
}

#[test]
fn the_ways_in_and_the_roles() {
    use words::*;
    for (entry, key) in [
        (GuestEntry::Open, "open"),
        (GuestEntry::Ask, "ask"),
        (GuestEntry::Closed, "closed"),
    ] {
        let name = guest_entry_name(entry);
        assert_in_web(name, &format!("{key}: \"{name}\""));
        for text in [guest_entry_hint(entry), removal::effect(entry)] {
            assert_in_web(text, &format!("{key}: \"{text}\""));
        }
    }
    for access in [RecordingAccess::Hosts, RecordingAccess::Everyone] {
        assert_same_as_web(access_name(access));
    }
    let shown = role_changed(Role::CoHost);
    assert_same_with_names(&shown.replace("共同ホスト", "${roleName[role]}"));
    for text in [ACCESS_HINT, LINK_COPIED, NO_LINK, NOT_YOURS] {
        assert_same_as_web(text);
    }
}

#[test]
fn the_dashboard_and_the_meetings() {
    use words::{home, meeting};
    const NAME: &str = "${name}";
    for text in [
        home::LOADING,
        home::FAILED,
        home::STALE,
        home::NONE,
        home::JOIN_TO_ANSWER,
        meeting::ABOUT_CREATING,
        meeting::CREATE_FAILED,
        meeting::CREATED,
        meeting::INVITED_HINT,
        meeting::NOBODY_TO_INVITE,
        meeting::PEOPLE_LOADING,
        meeting::PEOPLE_FAILED,
        &meeting::invited_full(),
        &meeting::co_hosts_full(),
        meeting::SAME_LINK,
        meeting::NEW_LINK,
        meeting::NEW_LINK_TEXT,
        meeting::HOST_ONLY,
        meeting::CHANGE_FAILED,
    ] {
        assert_same_as_web(text);
    }
    assert_same_with_names(&home::in_call(77).replace("77", "${people}"));
    assert_same_with_names(&home::requests(77).replace("77", "${count}"));
    assert_same_with_names(&meeting::first_title(NAME));
    assert_same_with_names(&meeting::link_replaced("${when}", NAME));
}

#[test]
fn asking_to_come_in_and_being_taken_out() {
    use words::{entry, login, removal, requests};
    const NAME: &str = "${name}";
    for text in [
        entry::LOG_IN,
        entry::MUST_ASK,
        entry::WAITING,
        entry::LATE,
        entry::OFFLINE,
        entry::LET_IN,
        entry::REFUSED,
        entry::ENDED,
        entry::FULL,
        entry::CLOSED,
        entry::CLOSED_TEXT,
        entry::LINK_UNUSABLE,
        login::DURING_CALL,
        requests::TYPED,
        requests::LOGGED_IN,
        requests::ANSWER_FAILED,
        removal::ASK_FROM_NOW_ON,
        removal::ASK_FROM_NOW_ON_HINT,
        removal::ALSO_OFF_THE_LIST,
    ] {
        assert_same_as_web(text);
    }
    for text in [
        entry::not_invited(NAME),
        login::logged_in_as(NAME),
        login::not_invited(NAME),
        requests::line(77).replace("77", "${count}"),
        removal::question(NAME),
        removal::done(NAME),
        removal::done_and_asking(NAME),
    ] {
        assert_same_with_names(&text);
    }
}

#[test]
fn failures() {
    use ErrorCode::*;
    for code in [
        InvalidRequest,
        WeakPassword,
        Unauthorized,
        LoginRequired,
        LoginFailed,
        MustAsk,
        EntryClosed,
        Forbidden,
        NotFound,
        Conflict,
        WaitingFull,
        TooManyAttempts,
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
    // Whoever was taken out reads the rest in the same words too.
    let (_, hint) = explain(Removed).split_once('。').unwrap();
    assert_same_as_web(hint);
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
