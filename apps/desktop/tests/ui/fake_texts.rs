//! Whether the fake server keeps the rules about transcripts that the table in `crates/protocol/src/lib.rs` has. What a
//! screen does is only worth something if the server would have let it. Who may do what is in `support/rules.rs`, for
//! the real one too.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{Backend, RecordingsOf, Reply, TextsOf};
use clowdermeet_protocol::{
    Correction, CorrectionRequest, ErrorCode, LineId, MAX_CORRECTIONS, MAX_LINE_LENGTH,
    MakeTranscriptRequest, Making, MakingState, RecordingAccess, RecordingId, RecordingTexts, Role,
    SummaryState, TextFailure, TextOrder, TextServices, Transcript, TranscriptState, UnixMillis,
};

use super::support::fake::transcripts::{hole, lines, service, services};
use super::support::fake::{access, recorded, room};
use super::*;

const LAST: &str = "last";
const TOMORROW: Option<UnixMillis> = Some(UnixMillis(1_797_973_200_000));

/// The host, with one recording and a service for each of the two texts.
fn server() -> Rc<FakeServer> {
    let server = FakeServer::new(Role::Host);
    server
        .recordings
        .replace(vec![recorded(LAST, UnixMillis(1_797_915_600_000))]);
    server.set_text_services(Some(services()));
    server
}

fn of(recording: &str) -> TextsOf {
    TextsOf {
        room: room(),
        recording: RecordingId(recording.into()),
        session: Some(access().session),
    }
}

fn now<T>(reply: Reply<T>) -> Result<T, Failure> {
    reply.now_or_never().expect("it answers at once")
}

#[track_caller]
fn is_refused<T: std::fmt::Debug>(reply: Reply<T>, code: ErrorCode) {
    assert_eq!(now(reply).unwrap_err(), Failure::Refused(code));
}

fn order() -> MakeTranscriptRequest {
    MakeTranscriptRequest {
        terms: vec![" カエル ".into(), "".into(), "カエル".into()],
        summary: true,
        replace: false,
        shown: services(),
    }
}

fn again(shown: TextServices) -> TextOrder {
    TextOrder { shown }
}

fn other_speech() -> TextServices {
    TextServices {
        speech: service("別のサービス"),
        ..services()
    }
}

fn read(server: &FakeServer) -> Transcript {
    now(server.transcript(of(LAST))).unwrap()
}

/// As the server tells it in the list.
fn in_the_list(server: &FakeServer) -> RecordingTexts {
    let recordings = RecordingsOf {
        room: room(),
        session: Some(access().session),
    };
    let list = now(server.recordings(recordings)).unwrap();
    list.recordings.into_iter().next().unwrap().texts
}

fn making(whole: bool, state: MakingState) -> Option<Making> {
    Some(Making { whole, state })
}

fn made_beside(texts: &RecordingTexts) -> Option<Making> {
    match texts.transcript {
        TranscriptState::Complete { making, .. } => making,
        other => panic!("nobody can read {other:?}"),
    }
}

#[test]
fn a_transcript_is_ordered_made_and_read() {
    let server = server();
    assert_eq!(in_the_list(&server).transcript, TranscriptState::None);
    assert_eq!(read(&server).recording.texts.version, "");
    is_refused(server.transcript_file(of(LAST), 0), ErrorCode::NotFound);

    let answer = now(server.make_transcript(of(LAST), order())).unwrap();
    assert_eq!(answer.transcript, TranscriptState::Waiting);
    assert_eq!(in_the_list(&server), answer);
    // The meeting keeps the terms, without what is nothing and what is there twice.
    assert_eq!(read(&server).terms, ["カエル"]);
    server.is_writing(LAST, 40);
    let texts = in_the_list(&server);
    assert_eq!(texts.transcript, TranscriptState::Working { percent: 40 });
    assert_eq!(texts.summary, SummaryState::None, "not before the lines");

    server.has_written(LAST);
    let texts = in_the_list(&server);
    let complete = TranscriptState::Complete {
        lines: lines().len() as u32,
        has_holes: false,
        may_fill: false,
        making: None,
    };
    assert_eq!(
        (texts.transcript, texts.summary),
        (complete, SummaryState::Working)
    );
    let version = texts.version;
    server.has_summed_up(LAST);
    let read = read(&server);
    assert_eq!(read.recording.texts, in_the_list(&server));
    assert_ne!(read.recording.texts.version, version);
    assert_eq!(read.lines, lines());
    assert!(read.summary.is_some_and(|summary| !summary.outdated));
    assert_eq!(read.text_services, Some(services()));
    let file = now(server.transcript_file(of(LAST), 540)).unwrap();
    assert!(file.name.ends_with(".txt") && !file.bytes.is_empty());
    for wrong in [-841, 841] {
        let file = server.transcript_file(of(LAST), wrong);
        is_refused(file, ErrorCode::InvalidRequest);
    }
}

#[test]
fn nothing_is_there_for_a_recording_that_is_not() {
    let server = server();
    let wrong = || of("another");
    let missing = ErrorCode::NotFound;
    is_refused(server.transcript(wrong()), missing);
    is_refused(server.make_transcript(wrong(), order()), missing);
    is_refused(server.retry_transcript(wrong(), again(services())), missing);
    is_refused(server.make_summary(wrong(), again(services())), missing);
    is_refused(server.stop_transcript(wrong()), missing);
    is_refused(server.delete_transcript(wrong()), missing);
    is_refused(server.stop_summary(wrong()), missing);
    is_refused(server.delete_summary(wrong()), missing);
}

/// Otherwise the audio would go to somebody whom the person has not read about.
#[test]
fn nothing_is_sent_to_a_service_that_was_not_shown() {
    let server = server();
    let shown = |shown| MakeTranscriptRequest { shown, ..order() };
    let another = TextServices {
        summary: Some(service("別のサービス")),
        ..services()
    };
    let inside = {
        let mut inside = services();
        inside.speech.outside = false;
        inside
    };
    for other in [other_speech(), another.clone(), inside] {
        let making = server.make_transcript(of(LAST), shown(other));
        is_refused(making, ErrorCode::Conflict);
    }
    assert_eq!(in_the_list(&server).transcript, TranscriptState::None);
    // Without a summary its service gets nothing, so it does not count.
    let without = MakeTranscriptRequest {
        summary: false,
        ..shown(another.clone())
    };
    now(server.make_transcript(of(LAST), without)).unwrap();
    server.has_written(LAST);
    assert_eq!(in_the_list(&server).summary, SummaryState::None);
    for other in [other_speech(), another] {
        let making = server.make_summary(of(LAST), again(other.clone()));
        is_refused(making, ErrorCode::Conflict);
        let trying = server.retry_transcript(of(LAST), again(other));
        is_refused(trying, ErrorCode::Conflict);
    }

    // A server without a service makes nothing, whatever was shown.
    server.set_text_services(None);
    let making = server.make_transcript(of(LAST), order());
    is_refused(making, ErrorCode::Conflict);
    let only_speech = TextServices {
        summary: None,
        ..services()
    };
    server.set_text_services(Some(only_speech.clone()));
    let replacing = MakeTranscriptRequest {
        replace: true,
        ..shown(only_speech.clone())
    };
    let making = server.make_transcript(of(LAST), replacing);
    is_refused(making, ErrorCode::Conflict);
    let making = server.make_summary(of(LAST), again(only_speech));
    is_refused(making, ErrorCode::Conflict);
}

#[test]
fn terms_that_no_service_takes_are_refused() {
    let server = server();
    let order = MakeTranscriptRequest {
        terms: vec!["<図鑑>".into()],
        ..order()
    };
    let making = server.make_transcript(of(LAST), order);
    is_refused(making, ErrorCode::InvalidRequest);
    assert!(read(&server).terms.is_empty());
}

/// Each costs money, and one that is there may have been corrected by hand.
#[test]
fn there_is_one_at_a_time_and_it_replaces_nothing_by_mistake() {
    let server = server();
    let replacing = || MakeTranscriptRequest {
        replace: true,
        ..order()
    };
    let conflict = ErrorCode::Conflict;
    now(server.make_transcript(of(LAST), order())).unwrap();
    is_refused(server.make_transcript(of(LAST), order()), conflict);
    is_refused(server.make_transcript(of(LAST), replacing()), conflict);
    is_refused(server.make_summary(of(LAST), again(services())), conflict);
    server.has_written(LAST);
    is_refused(server.make_transcript(of(LAST), order()), conflict);
    let running = server.make_summary(of(LAST), again(services()));
    is_refused(running, conflict);
    server.has_summed_up(LAST);

    // The new one stands beside the one that is there, which nobody can change meanwhile.
    let before = read(&server);
    let texts = now(server.make_transcript(of(LAST), replacing())).unwrap();
    assert_eq!(made_beside(&texts), making(true, MakingState::Waiting));
    assert_eq!(read(&server).lines, before.lines);
    is_refused(server.make_transcript(of(LAST), replacing()), conflict);
    is_refused(server.make_summary(of(LAST), again(services())), conflict);
    let correcting = server.correct_lines(of(LAST), corrections([(0, "カエル")]));
    is_refused(correcting, conflict);
    server.has_written(LAST);
    assert_eq!(made_beside(&in_the_list(&server)), None);
    assert!(
        read(&server).summary.is_none(),
        "it was made of the old one"
    );
}

#[test]
fn what_is_being_made_can_be_ended() {
    let server = server();
    // It is no mistake if somebody else was quicker.
    now(server.stop_transcript(of(LAST))).unwrap();
    now(server.stop_summary(of(LAST))).unwrap();
    now(server.make_transcript(of(LAST), order())).unwrap();
    now(server.stop_transcript(of(LAST))).unwrap();
    assert_eq!(in_the_list(&server).transcript, TranscriptState::None);

    server.has_transcript(LAST);
    let before = read(&server);
    let replacing = MakeTranscriptRequest {
        replace: true,
        ..order()
    };
    now(server.make_transcript(of(LAST), replacing.clone())).unwrap();
    now(server.stop_transcript(of(LAST))).unwrap();
    assert_eq!(made_beside(&in_the_list(&server)), None);
    assert_eq!(read(&server).lines, before.lines);
    now(server.make_summary(of(LAST), again(services()))).unwrap();
    assert_eq!(in_the_list(&server).summary, SummaryState::Working);
    now(server.stop_summary(of(LAST))).unwrap();
    assert_eq!(read(&server).summary, before.summary, "the older one stays");
    now(server.delete_summary(of(LAST))).unwrap();
    assert_eq!(in_the_list(&server).summary, SummaryState::None);

    now(server.make_transcript(of(LAST), replacing)).unwrap();
    for _ in 0..2 {
        now(server.delete_transcript(of(LAST))).unwrap();
        let texts = in_the_list(&server);
        assert_eq!(texts.transcript, TranscriptState::None);
        assert_eq!(texts.version, "");
    }
    // The meeting still has its terms.
    assert_eq!(read(&server).terms, ["カエル"]);
}

#[test]
fn what_has_failed_goes_on_with_the_same_service() {
    let server = server();
    let retry = |shown| server.retry_transcript(of(LAST), again(shown));
    is_refused(retry(services()), ErrorCode::Conflict);
    now(server.make_transcript(of(LAST), order())).unwrap();
    is_refused(retry(services()), ErrorCode::Conflict);
    server.cannot_write(LAST, TextFailure::DailyLimit, TOMORROW);
    let failed = |reason, again_at| TranscriptState::Failed { reason, again_at };
    let state = || in_the_list(&server).transcript;
    assert_eq!(state(), failed(TextFailure::DailyLimit, TOMORROW));

    // The reason that counts is the one of today.
    server.set_text_services(Some(other_speech()));
    assert_eq!(state(), failed(TextFailure::ServiceChanged, None));
    is_refused(retry(other_speech()), ErrorCode::Conflict);
    server.set_text_services(None);
    assert_eq!(state(), failed(TextFailure::NoService, None));
    is_refused(retry(services()), ErrorCode::Conflict);
    server.set_text_services(Some(services()));
    assert_eq!(state(), failed(TextFailure::DailyLimit, TOMORROW));
    server.cannot_write(LAST, TextFailure::ServiceChanged, None);
    assert_eq!(state(), failed(TextFailure::ServiceUnavailable, None));
    assert_eq!(
        now(retry(services())).unwrap().transcript,
        TranscriptState::Waiting
    );

    // Another one can take its place, if somebody has said so.
    server.cannot_write(LAST, TextFailure::Internal, None);
    let making = server.make_transcript(of(LAST), order());
    is_refused(making, ErrorCode::Conflict);
    let replacing = MakeTranscriptRequest {
        replace: true,
        ..order()
    };
    let texts = now(server.make_transcript(of(LAST), replacing)).unwrap();
    assert_eq!(texts.transcript, TranscriptState::Waiting);
}

#[test]
fn missing_parts_come_from_the_service_that_has_written_the_rest() {
    let server = server();
    server.has_transcript(LAST);
    server.change_texts(LAST, |texts| {
        let written = texts.written.as_mut().unwrap();
        written.holes = vec![hole("a", 725, 748)];
    });
    let may_fill = || match in_the_list(&server).transcript {
        TranscriptState::Complete {
            has_holes: true,
            may_fill,
            ..
        } => may_fill,
        other => panic!("{other:?}"),
    };
    assert!(may_fill());
    server.set_text_services(Some(other_speech()));
    assert!(!may_fill());
    let retry = |shown| server.retry_transcript(of(LAST), again(shown));
    is_refused(retry(other_speech()), ErrorCode::Conflict);
    server.set_text_services(Some(services()));
    let texts = now(retry(services())).unwrap();
    assert_eq!(made_beside(&texts), making(false, MakingState::Waiting));
    // The lines that are there stay, so they can be corrected.
    now(server.correct_lines(of(LAST), corrections([(0, "カエル")]))).unwrap();
    now(server.stop_transcript(of(LAST))).unwrap();
    assert_eq!(read(&server).holes.len(), 1, "they are still missing");
    now(retry(services())).unwrap();
    server.has_written(LAST);
    let read = read(&server);
    assert!(read.holes.is_empty() && read.lines[0].text == "カエル");
    assert!(read.summary.unwrap().outdated);
    is_refused(retry(services()), ErrorCode::Conflict);
}

/// New words for the lines at these places.
fn corrections<const COUNT: usize>(changes: [(usize, &str); COUNT]) -> CorrectionRequest {
    let lines = lines();
    let changes = changes.map(|(at, text)| Correction {
        id: lines[at].id,
        was: lines[at].text.clone(),
        text: text.into(),
    });
    CorrectionRequest {
        lines: changes.into(),
    }
}

#[test]
fn nobody_overwrites_what_somebody_else_has_corrected() {
    let server = server();
    let correct = |request| server.correct_lines(of(LAST), request);
    is_refused(correct(corrections([(0, "カエル")])), ErrorCode::Conflict);
    server.has_transcript(LAST);
    let version = in_the_list(&server).version;
    let first = now(correct(corrections([(0, " カエルの\n声 "), (1, "")]))).unwrap();
    let [line] = &first.lines[..] else {
        panic!("{first:?}");
    };
    assert_eq!((line.text.as_str(), line.corrected), ("カエルの 声", true));
    assert!(first.late.is_empty());
    let texts = in_the_list(&server);
    assert_ne!(texts.version, version);
    let now_there = read(&server);
    assert_eq!(now_there.lines.len(), lines().len() - 1);
    assert!(now_there.summary.unwrap().outdated);

    // The other person still sees the lines from before.
    let ids = lines().iter().map(|line| line.id).collect::<Vec<_>>();
    let second = corrections([(0, "帰るの声"), (1, "はい"), (2, "そうです")]);
    let second = now(correct(second)).unwrap();
    assert_eq!(second.late, ids[..2]);
    let texts: Vec<_> = second.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts, ["カエルの 声", "そうです"]);

    // Without a change it is still the same.
    let version = in_the_list(&server).version;
    let same = lines()[3].text.clone();
    let third = now(correct(corrections([(3, &same)]))).unwrap();
    assert!(third.late.is_empty() && !third.lines[0].corrected);
    assert_eq!(in_the_list(&server).version, version);
}

#[test]
fn a_correction_has_its_limits() {
    let server = server();
    server.has_transcript(LAST);
    let long = "あ".repeat(MAX_LINE_LENGTH + 1);
    let many = |count: usize| CorrectionRequest {
        lines: (0..count)
            .map(|id| Correction {
                id: LineId(id as u32 + 1000),
                was: String::new(),
                text: "カエル".into(),
            })
            .collect(),
    };
    for wrong in [
        many(0),
        many(MAX_CORRECTIONS + 1),
        corrections([(0, "一度"), (0, "二度")]),
        corrections([(0, &long)]),
    ] {
        let correcting = server.correct_lines(of(LAST), wrong);
        is_refused(correcting, ErrorCode::InvalidRequest);
    }
    let late = now(server.correct_lines(of(LAST), many(MAX_CORRECTIONS))).unwrap();
    assert_eq!(late.late.len(), MAX_CORRECTIONS);
}

/// What does not work, and what costs money, is only for those who can do something about it.
#[test]
fn others_see_what_there_is_and_not_what_has_failed() {
    let server = server();
    server.set_role(Role::Invited);
    is_refused(server.transcript(of(LAST)), ErrorCode::Forbidden);
    server.set_recording_access(RecordingAccess::Everyone);
    let texts = || in_the_list(&server);
    server.set_role(Role::Host);
    now(server.make_transcript(of(LAST), order())).unwrap();
    server.set_role(Role::Invited);
    assert_eq!(texts().transcript, TranscriptState::Waiting);
    assert!(read(&server).terms.is_empty());
    server.cannot_write(LAST, TextFailure::ServiceLimit, None);
    assert_eq!(texts().transcript, TranscriptState::None);

    server.has_transcript(LAST);
    server.change_texts(LAST, |texts| {
        let written = texts.written.as_mut().unwrap();
        written.holes = vec![hole("a", 725, 748)];
    });
    let replacing = MakeTranscriptRequest {
        replace: true,
        ..order()
    };
    server.set_role(Role::CoHost);
    now(server.make_transcript(of(LAST), replacing)).unwrap();
    assert!(made_beside(&texts()).is_some());
    server.set_role(Role::Invited);
    let expected = TranscriptState::Complete {
        lines: lines().len() as u32,
        has_holes: true,
        may_fill: false,
        making: None,
    };
    assert_eq!(texts().transcript, expected);
    assert_eq!(read(&server).lines, lines());

    // Of a summary they see the older one, if there is any.
    server.set_role(Role::Host);
    now(server.stop_transcript(of(LAST))).unwrap();
    now(server.make_summary(of(LAST), again(services()))).unwrap();
    assert_eq!(texts().summary, SummaryState::Working);
    server.set_role(Role::Invited);
    assert_eq!(texts().summary, SummaryState::Complete);
    server.set_role(Role::Host);
    server.cannot_sum_up(LAST, TextFailure::Declined, None);
    let failed = SummaryState::Failed {
        reason: TextFailure::Declined,
        again_at: None,
    };
    assert_eq!(texts().summary, failed);
    server.set_role(Role::Invited);
    assert_eq!(texts().summary, SummaryState::Complete);
    server.change_texts(LAST, |texts| texts.summary = None);
    assert_eq!(texts().summary, SummaryState::None);
}

/// Whether to ask people first. On this server itself nothing goes anywhere.
#[test]
fn who_was_told_counts_for_the_services_of_today() {
    let server = server();
    let told = || {
        let texts = in_the_list(&server);
        (texts.told_speech, texts.told_summary)
    };
    assert_eq!(told(), (true, true));
    server.change_texts(LAST, |texts| {
        (texts.told_speech, texts.told_summary) = (false, false);
    });
    assert_eq!(told(), (false, false));
    let mut inside = services();
    inside.speech.outside = false;
    server.set_text_services(Some(inside));
    assert_eq!(told(), (true, false));
    server.set_text_services(None);
    assert_eq!(told(), (false, false));
}
