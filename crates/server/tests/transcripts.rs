//! Transcripts and summaries, with fake services: who is told what, who sees what, what nobody may order, and what the
//! worker does with everything that a service can answer.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

use clowdermeet_protocol::*;
use clowdermeet_server::Config;
use clowdermeet_server::transcripts::asking::ServiceFailure;
use clowdermeet_server::transcripts::speech::{Sound, Word, Written};
use clowdermeet_server::transcripts::summary::{Answered, Draft, SummaryFailure, Talk, Units};
use reqwest::{Method, StatusCode, header};
use serde_json::{Value, json};

mod support;
use support::fakes::*;

const UNAUTHORIZED: StatusCode = StatusCode::UNAUTHORIZED;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;
const NOT_FOUND: StatusCode = StatusCode::NOT_FOUND;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const INVALID: StatusCode = StatusCode::BAD_REQUEST;
const TOO_OFTEN: StatusCode = StatusCode::TOO_MANY_REQUESTS;

/// A server that makes both.
async fn server_with_texts() -> Server {
    server_with(|config| config.texts = Some(text_settings("elevenlabs", true))).await
}

fn outside(name: &str) -> TextService {
    TextService {
        name: name.to_owned(),
        outside: true,
    }
}

fn both() -> TextServices {
    TextServices {
        speech: outside("ElevenLabs"),
        summary: Some(outside("Anthropic")),
    }
}

/// An address below a recording of this room.
fn of(room: &RoomId, recording: &RecordingId, rest: &str) -> String {
    format!("/api/rooms/{room}/recordings/{recording}/{rest}")
}

fn order(shown: &TextServices) -> Value {
    json!({"terms": [], "summary": true, "replace": false, "shown": shown})
}

/// Every route about one recording, with a body that fits.
fn every_route(room: &RoomId, recording: &RecordingId) -> Vec<(Method, String, Option<Value>)> {
    let shown = json!({ "shown": both() });
    let lines = json!({"lines": [{"id": 1, "text": "a", "was": "b"}]});
    let of = |rest| of(room, recording, rest);
    vec![
        (Method::GET, of("transcript"), None),
        (Method::POST, of("transcript"), Some(order(&both()))),
        (Method::POST, of("transcript/retry"), Some(shown.clone())),
        (Method::DELETE, of("transcript/making"), None),
        (Method::DELETE, of("transcript"), None),
        (Method::PUT, of("transcript/lines"), Some(lines)),
        (Method::POST, of("summary"), Some(shown)),
        (Method::DELETE, of("summary/making"), None),
        (Method::DELETE, of("summary"), None),
    ]
}

/// The one recording of the room, as this person sees it.
async fn texts(server: &Server, who: &InCall) -> RecordingTexts {
    let recordings = server.recordings(who).await;
    assert_eq!(recordings.len(), 1);
    recordings.into_iter().next().unwrap().texts
}

fn told(texts: &RecordingTexts) -> (bool, bool) {
    (texts.told_speech, texts.told_summary)
}

// Who is told.

#[tokio::test]
async fn people_are_told_of_the_services_before_they_come_in_and_in_the_call() {
    let server = server_with_texts().await;
    let room = server.room().await;
    let invite = format!("/api/invites/{}", room.invite.0);
    let in_link = async |server: &Server| {
        let info: InviteInfo = server.ask(Method::GET, &invite, (), None).await;
        info.text_services
    };
    let in_list = async |server: &Server| {
        let path = room.path("recordings");
        let list: RecordingList = server.ask(Method::GET, &path, &room.host, None).await;
        list.text_services
    };
    // Also whoever has to ask first, or cannot come in at all.
    for guest_entry in ["open", "ask", "closed"] {
        server.set_guest_entry(&room, guest_entry).await;
        assert_eq!(in_link(&server).await, Some(both()), "{guest_entry}");
    }
    server.set_guest_entry(&room, "open").await;
    assert_eq!(in_list(&server).await, Some(both()));
    assert_eq!(server.metadata().text_services, Some(both()));

    // The first word of a recording has it, because from then on there is something that could be sent.
    server.media.told.lock().unwrap().clear();
    server.put(&room.host, "audio").await;
    let first = server.media.told.lock().unwrap()[0].clone();
    assert_eq!(first.recording, RecordingState::Starting);
    assert_eq!(first.text_services, Some(both()));
    server.delete(&room.host).await;

    // Whoever stays in the call over a restart hears of the services of today.
    let azure = |config: &mut Config| config.texts = Some(text_settings("azure", false));
    let none = |config: &mut Config| config.texts = None;
    let only_speech = TextServices {
        speech: outside("Microsoft Azure"),
        summary: None,
    };
    let server = server.restart_with(azure).await;
    server.wait_until_told_after(0).await;
    assert_eq!(server.metadata().text_services, Some(only_speech.clone()));
    assert_eq!(in_link(&server).await, Some(only_speech.clone()));
    assert_eq!(in_list(&server).await, Some(only_speech));
    let server = server.restart_with(none).await;
    server.wait_until_told_after(0).await;
    assert_eq!(server.metadata().text_services, None);
    assert_eq!(
        (in_link(&server).await, in_list(&server).await),
        (None, None)
    );
}

#[tokio::test]
async fn everybody_was_told_about_the_services_that_stood_there_during_the_recording() {
    let server = server_with_texts().await;
    let room = server.room().await;
    let recording = server
        .record_voices(&room, &[&room.host, &room.guest])
        .await;
    assert_eq!(told(&texts(&server, &room.host).await), (true, true));
    let row = "select concat_ws(' ', told_speech, told_summary) from recordings";
    let row: String = sqlx::query_scalar(row)
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(row, "elevenlabs anthropic");

    let with = |service: &'static str, with_summary| {
        move |config: &mut Config| config.texts = Some(text_settings(service, with_summary))
    };
    // Nobody was told about another one, whatever it is.
    let server = server.restart_with(with("azure", true)).await;
    assert_eq!(told(&texts(&server, &room.host).await), (false, true));
    let mut server = server.restart_with(|config| config.texts = None).await;
    assert_eq!(told(&texts(&server, &room.host).await), (false, false));
    for another in ["openai", "google"] {
        let another = settings_of("elevenlabs", Some(another));
        let change = |config: &mut Config| config.texts = Some(another);
        server = server.restart_with(change).await;
        assert_eq!(told(&texts(&server, &room.host).await), (true, false));
    }
    let server = server.restart_with(with("elevenlabs", false)).await;
    assert_eq!(told(&texts(&server, &room.host).await), (true, false));

    // A summary service that comes later was in nobody's sentence.
    server.sql("delete from recordings").await;
    server.record_voices(&room, &[&room.host]).await;
    assert_eq!(told(&texts(&server, &room.host).await), (true, false));
    let server = server.restart_with(with("elevenlabs", true)).await;
    assert_eq!(told(&texts(&server, &room.host).await), (true, false));

    // Nor was any from before the operator has set one.
    let server = server.restart_with(|config| config.texts = None).await;
    server.sql("delete from recordings").await;
    server.record_voices(&room, &[&room.host]).await;
    let server = server.restart_with(with("elevenlabs", true)).await;
    assert_eq!(told(&texts(&server, &room.host).await), (false, false));
    assert_ne!(server.recordings(&room.host).await[0].id, recording);
}

/// An app or a page from before does not say to whom the voice of its people may go.
#[tokio::test]
async fn nobody_counts_as_told_whose_client_did_not_say_it() {
    let server = server_with_texts().await;
    let room = server.room().await;
    let join = format!("/api/invites/{}/join", room.invite.0);
    let from_before = async || {
        let body = json!({"display_name": "Someone", "request": null});
        let joined: JoinResponse = server.ask(Method::POST, &join, (), Some(body)).await;
        server.media.connect(&joined);
        InCall {
            account: None,
            joined,
        }
    };
    let old = from_before().await;
    // They were there, and nothing of them is in it.
    server
        .record_voices(&room, &[&room.host, &room.guest])
        .await;
    assert_eq!(told(&texts(&server, &room.host).await), (true, true));
    for voices in [&[&old][..], &[&room.host, &old]] {
        server.sql("delete from recordings").await;
        server.record_voices(&room, voices).await;
        assert_eq!(told(&texts(&server, &room.host).await), (false, false));
    }

    // Whoever loads the page again has the new one.
    server.sql("delete from recordings").await;
    let (status, value) = server.rejoin(&old, &room.id).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    server.record_voices(&room, &[&room.host, &old]).await;
    assert_eq!(told(&texts(&server, &room.host).await), (true, true));
    // And whoever comes back with an old one has that. Its request has no body, or one that says nothing about this.
    let rejoin = room.path("rejoin");
    for body in [None, Some(json!({}))] {
        server.sql("delete from recordings").await;
        server.rejoin(&room.guest, &room.id).await;
        let _: JoinResponse = server
            .ask(Method::POST, &rejoin, room.guest.session(), body)
            .await;
        server.record_voices(&room, &[&room.guest]).await;
        assert_eq!(told(&texts(&server, &room.host).await), (false, false));
    }
}

/// What they had said until then was recorded without the sentence.
#[tokio::test]
async fn a_page_that_is_loaded_again_during_the_recording_does_not_make_up_for_it() {
    let server = server_with_texts().await;
    let room = server.room().await;
    let old = room.path("rejoin");
    let _: JoinResponse = server
        .ask(Method::POST, &old, room.guest.session(), None)
        .await;
    for (who, expected) in [(&room.guest, (false, false)), (&room.host, (true, true))] {
        server.sql("delete from recordings").await;
        let voices = vec![Voice::of(who, 1)];
        *server.audio.voices.lock().unwrap() = voices;
        server.put(&room.host, "audio").await;
        let (status, _) = server.rejoin(who, &room.id).await;
        assert_eq!(status, StatusCode::OK);
        server.delete(&room.host).await;
        assert_eq!(told(&texts(&server, &room.host).await), expected);
    }
}

#[tokio::test]
async fn nobody_counts_as_told_if_nobody_knows_whose_voice_it_is() {
    let server = server_with_texts().await;
    let room = server.room().await;
    // The fake recorder has the voice of somebody then who never came in.
    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    assert_eq!(told(&texts(&server, &room.host).await), (false, false));

    // Without the manifest at its end there is no list of voices.
    server.sql("delete from recordings").await;
    *server.audio.voices.lock().unwrap() = vec![Voice::of(&room.host, 1)];
    server.put(&room.host, "audio").await;
    server.audio.fail_stop.store(true, SeqCst);
    let folders = std::fs::read_dir(server.dir.path()).unwrap();
    for folder in folders {
        let _ = std::fs::remove_file(folder.unwrap().path().join("manifest.json"));
    }
    server.delete(&room.host).await;
    assert_eq!(told(&texts(&server, &room.host).await), (false, false));
}

/// The rows of participants go after seven days, and the video of a long show may be saved later than that.
#[tokio::test]
async fn whether_people_were_told_is_decided_once_when_the_recording_is_over() {
    let server = server_with_texts().await;
    let room = server.room().await;
    server.record_voices(&room, &[&room.host]).await;
    server.sql("delete from participants").await;
    let summary = server.recordings(&room.host).await.remove(0);
    let saved = server.store.save_recording(&room.id, &summary).await;
    saved.unwrap();
    assert_eq!(told(&texts(&server, &room.host).await), (true, true));
}

#[tokio::test]
async fn logging_in_says_whether_there_are_transcripts() {
    let offers = async |server: &Server| {
        let options: LoginOptions = server.ask(Method::GET, "/api/login", (), None).await;
        options.texts
    };
    let server = server_with_texts().await;
    assert!(offers(&server).await);
    let room = server.room().await;
    let recording = server.record_voices(&room, &[&room.host]).await;
    // Some from before can be there after the operator has taken the service away.
    let server = server.restart_with(|config| config.texts = None).await;
    assert!(!offers(&server).await);
    write(&server, &recording, "'failed', 'no_service', false").await;
    assert!(!offers(&server).await, "there is nothing to read");
    write(&server, &recording, "'done', null, true").await;
    assert!(offers(&server).await);
}

// Who sees what.

/// Puts a transcript of this recording into the database, with a line of the host in it. `state` is its state, its
/// failure, and whether it can be read.
async fn write(server: &Server, recording: &RecordingId, state: &str) {
    server.sql("delete from transcripts").await;
    let add = format!(
        "insert into transcripts
             (id, recording_id, state, failure, readable, speech, terms, asked_ms, revision, lines, next_line)
         values ('t1', '{recording}', {state}, 'elevenlabs', '[]', 400, 7, 2, 3)"
    );
    server.sql(&add).await;
    server
        .sql(
            "insert into transcript_speakers (transcript_id, participant_id, display_name, file)
             values ('t1', 'p1', '参加者A', 'participant-1.wav')",
        )
        .await;
    server
        .sql(
            "insert into transcript_lines (transcript_id, id, participant_id, start_ms, end_ms, text) values
                 ('t1', 1, 'p1', 0, 1000, 'こんばんは。'), ('t1', 2, 'p1', 2000, 3000, 'はい。')",
        )
        .await;
}

async fn add_parcel(server: &Server, transcript: &str, number: i32, state: &str) {
    let add = format!(
        "insert into transcript_parcels (transcript_id, number, participant_id, pieces, length_ms, state)
         values ('{transcript}', {number}, 'p1', '[]', 100, '{state}')"
    );
    server.sql(&add).await;
}

#[tokio::test]
async fn others_hear_nothing_of_what_has_failed_or_is_made_anew() {
    use TextFailure::{DailyLimit, ServiceChanged, ServiceLimit};
    let server = server_with_texts().await;
    let room = server.room().await;
    server.allow(&room.host, RecordingAccess::Everyone).await;
    let recording = server.record_voices(&room, &[&room.host]).await;
    // As the host, a co-host, somebody invited and a guest see it.
    let seen = async |server: &Server| {
        let host = texts(server, &room.host).await;
        assert_eq!(texts(server, &room.co_host).await, host);
        let guest = texts(server, &room.guest).await;
        assert_eq!(texts(server, &room.invited).await, guest);
        (host, guest)
    };
    let (host, guest) = seen(&server).await;
    assert_eq!((host.transcript, guest.transcript), Default::default());

    // The first one.
    write(&server, &recording, "'waiting', null, false").await;
    let (host, guest) = seen(&server).await;
    assert_eq!(host.transcript, TranscriptState::Waiting);
    assert_eq!(guest.transcript, TranscriptState::Waiting);
    write(&server, &recording, "'working', null, false").await;
    for (number, state) in ["written", "open", "refused", "open"].iter().enumerate() {
        add_parcel(&server, "t1", number as i32, state).await;
    }
    let (host, guest) = seen(&server).await;
    let working = TranscriptState::Working { percent: 50 };
    assert_eq!((host.transcript, guest.transcript), (working, working));
    write(&server, &recording, "'failed', 'daily_limit', false").await;
    server
        .sql("update transcripts set again_at = to_timestamp(86400)")
        .await;
    let (host, guest) = seen(&server).await;
    let failed = TranscriptState::Failed {
        reason: DailyLimit,
        again_at: Some(UnixMillis(86_400_000)),
    };
    assert_eq!(host.transcript, failed);
    assert_eq!(guest.transcript, TranscriptState::None);
    assert_eq!((&*host.version, &*guest.version), ("", ""));

    // One that can be read, with a hole, a new one beside it, and a summary that has failed.
    write(&server, &recording, "'done', null, true").await;
    add_parcel(&server, "t1", 1, "written").await;
    let complete = |has_holes, may_fill, making| TranscriptState::Complete {
        lines: 2,
        has_holes,
        may_fill,
        making,
    };
    let (host, guest) = seen(&server).await;
    let whole = complete(false, false, None);
    assert_eq!((host.transcript, guest.transcript), (whole, whole));
    assert_eq!((&*host.version, &*guest.version), ("t1-7-", "t1-7-"));
    add_parcel(&server, "t1", 2, "unreadable").await;
    let (host, guest) = seen(&server).await;
    assert_eq!(host.transcript, complete(true, true, None));
    assert_eq!(guest.transcript, complete(true, false, None));
    let anew = format!(
        "insert into transcripts (id, recording_id, replaces, state, failure, speech, terms)
         values ('t2', '{recording}', 't1', 'failed', 'service_limit', 'elevenlabs', '[]')"
    );
    server.sql(&anew).await;
    server
        .sql(
            "insert into summaries (transcript_id, state, failure, asked, service)
             values ('t1', 'failed', 'service_limit', 'a', 'anthropic')",
        )
        .await;
    let (host, guest) = seen(&server).await;
    let again_at = None;
    let reason = ServiceLimit;
    let making = Making {
        whole: true,
        state: MakingState::Failed { reason, again_at },
    };
    assert_eq!(host.transcript, complete(true, true, Some(making)));
    assert_eq!(host.summary, SummaryState::Failed { reason, again_at });
    assert_eq!(guest.transcript, complete(true, false, None));
    assert_eq!(guest.summary, SummaryState::None);
    server
        .sql("update summaries set content = '{}', made_at = to_timestamp(2)")
        .await;
    let (host, guest) = seen(&server).await;
    assert_eq!(host.summary, SummaryState::Failed { reason, again_at });
    assert_eq!(guest.summary, SummaryState::Complete);
    assert_eq!(
        (&*host.version, &*guest.version),
        ("t1-7-2000", "t1-7-2000")
    );
    // While another one is made, the others go on reading. That a first one is being made they do hear.
    server
        .sql("update summaries set state = 'waiting', failure = null")
        .await;
    let (host, guest) = seen(&server).await;
    assert_eq!(host.summary, SummaryState::Working);
    assert_eq!(guest.summary, SummaryState::Complete);
    server
        .sql("update summaries set content = null, made_at = null")
        .await;
    let (host, guest) = seen(&server).await;
    assert_eq!(host.summary, SummaryState::Working);
    assert_eq!(guest.summary, SummaryState::Working);
    // Otherwise the next start would go on with it.
    server.sql("delete from summaries").await;

    // The reason is the one of today.
    let azure = |config: &mut Config| config.texts = Some(text_settings("azure", true));
    let server = server.restart_with(azure).await;
    let (host, _) = seen(&server).await;
    let reason = ServiceChanged;
    let making = Making {
        whole: true,
        state: MakingState::Failed { reason, again_at },
    };
    assert_eq!(host.transcript, complete(true, false, Some(making)));
}

/// Whoever may do something in one meeting could look into another one with an id from it.
#[tokio::test]
async fn a_recording_of_another_meeting_or_one_that_is_not_over_is_not_there() {
    let server = server_with_texts().await;
    let (room, other) = tokio::join!(server.room(), server.room());
    let elsewhere = server.record_voices(&other, &[&other.host]).await;
    server.put(&room.host, "audio").await;
    let running: String = sqlx::query_scalar("select id from recordings where ended_at is null")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    let running = RecordingId(running);
    let made_up = RecordingId("0123abcd".into());
    for recording in [&elsewhere, &running, &made_up] {
        for (method, path, body) in every_route(&room.id, recording) {
            let answer = server.call(method.clone(), &path, &room.host, body).await;
            assert_eq!(answer.0, NOT_FOUND, "{method} {path}: {}", answer.1);
        }
    }
    let file = |recording| format!("/api/recordings/{recording}/transcript.txt");
    for recording in [&running, &made_up] {
        let answer = server
            .call(Method::GET, &file(recording), &room.host, None)
            .await;
        assert_eq!(answer.0, NOT_FOUND, "{}", answer.1);
    }
    let answer = server
        .call(Method::GET, &file(&elsewhere), &room.host, None)
        .await;
    assert_eq!(answer.0, FORBIDDEN, "{}", answer.1);
}

/// The browser asks for the file on its own, and a guest has no login that it could send along.
#[tokio::test]
async fn a_guest_saves_the_file_with_the_cookie_for_files() {
    let server = server_with_texts().await;
    let room = server.room().await;
    server.allow(&room.host, RecordingAccess::Everyone).await;
    let recording = server.record_voices(&room, &[&room.host]).await;
    let path = format!("/api/recordings/{recording}/transcript.txt");
    let get = async |cookie: String| {
        let request = server.request(Method::GET, &path, ());
        let request = request.header(header::COOKIE, cookie);
        request.send().await.unwrap().status()
    };
    let cookie = format!(
        "clowdermeet-files-{}={}",
        room.id, room.guest.session_token.0
    );
    assert_eq!(get(cookie.clone()).await, NOT_FOUND, "there is none yet");
    write(&server, &recording, "'done', null, true").await;
    assert_eq!(get(cookie.clone()).await, StatusCode::OK);
    assert_eq!(
        get("clowdermeet-files-other=0123".into()).await,
        UNAUTHORIZED
    );
    server.allow(&room.host, RecordingAccess::Hosts).await;
    assert_eq!(get(cookie).await, FORBIDDEN);
}

// What nobody may order.

/// The dialog of somebody who had it open while the operator has taken another service has the old name in it.
#[tokio::test]
async fn nothing_is_ordered_under_a_name_that_is_not_the_one_of_today() {
    let server = server_with_texts().await;
    let room = server.room().await;
    let recording = server.record_voices(&room, &[&room.host]).await;
    let of = |rest| of(&room.id, &recording, rest);
    let ask = async |server: &Server, rest, body| {
        let path = of(rest);
        server
            .call(Method::POST, &path, &room.host, Some(body))
            .await
    };
    let only_speech = TextServices {
        summary: None,
        ..both()
    };
    let other_speech = TextServices {
        speech: outside("Microsoft Azure"),
        ..both()
    };
    let inside = TextServices {
        speech: TextService {
            outside: false,
            ..outside("ElevenLabs")
        },
        ..both()
    };
    let orders = ["transcript/retry", "summary"];
    for shown in [&only_speech, &other_speech, &inside] {
        for rest in orders {
            let answer = ask(&server, rest, json!({ "shown": shown })).await;
            assert_eq!(answer.0, CONFLICT, "{rest} {shown:?}: {}", answer.1);
        }
        let answer = ask(&server, "transcript", order(shown)).await;
        assert_eq!(answer.0, CONFLICT, "{shown:?}: {}", answer.1);
    }
    let answer = ask(&server, "transcript", order(&both())).await;
    assert_eq!(answer.0, StatusCode::ACCEPTED, "{}", answer.1);
    server.sql("delete from transcripts").await;
    // Whoever wants no summary did not have to see who makes them.
    let without = |shown: &TextServices| {
        let mut body = order(shown);
        body["summary"] = json!(false);
        body
    };
    let answer = ask(&server, "transcript", without(&only_speech)).await;
    assert_eq!(answer.0, StatusCode::ACCEPTED, "{}", answer.1);
    assert_eq!(
        ask(&server, "transcript", without(&other_speech)).await.0,
        CONFLICT
    );

    let no_summaries =
        |config: &mut Config| config.texts = Some(text_settings("elevenlabs", false));
    let server = server.restart_with(no_summaries).await;
    let answer = ask(&server, "summary", json!({ "shown": only_speech })).await;
    assert_eq!(answer.0, CONFLICT, "{}", answer.1);
    let answer = ask(&server, "transcript", order(&only_speech)).await;
    assert_eq!(answer.0, CONFLICT, "{}", answer.1);
    // Without a service there is no name that would be right.
    let server = server.restart_with(|config| config.texts = None).await;
    for rest in orders {
        let answer = ask(&server, rest, json!({ "shown": both() })).await;
        assert_eq!(answer.0, CONFLICT, "{rest}: {}", answer.1);
    }
    assert_eq!(
        ask(&server, "transcript", without(&both())).await.0,
        CONFLICT
    );
}

/// Every account can make a meeting, record and order, and the operator pays for it.
#[tokio::test]
async fn an_account_orders_thirty_times_an_hour_for_all_three_together() {
    for has_mail in [true, false] {
        let server = server_with(|config| {
            config.texts = Some(text_settings("elevenlabs", true));
            config.mail = config.mail.take().filter(|_| has_mail);
        });
        let server = server.await;
        let room = server.room().await;
        let recording = server.record_voices(&room, &[&room.host]).await;
        let shown = json!({ "shown": both() });
        let orders = [
            ("transcript", order(&both())),
            ("transcript/retry", shown.clone()),
            ("summary", shown),
        ];
        let ask = async |who: &InCall, number: usize| {
            let (rest, body) = orders[number % 3].clone();
            let path = of(&room.id, &recording, rest);
            server.call(Method::POST, &path, who, Some(body)).await
        };
        for number in 0..30 {
            let answer = ask(&room.host, number).await;
            assert_ne!(answer.0, TOO_OFTEN, "{number}: {}", answer.1);
        }
        for number in 0..3 {
            let (status, value) = ask(&room.host, number).await;
            assert_eq!(status, TOO_OFTEN, "{value}");
            assert_eq!(value["code"], "too_often");
            assert!(value["wait_seconds"].as_u64().unwrap() > 3500, "{value}");
            // Others have their own count, and those who may not order use none up.
            assert_ne!(ask(&room.co_host, number).await.0, TOO_OFTEN);
            assert_eq!(ask(&room.guest, number).await.0, FORBIDDEN);
        }
        // What costs nothing goes on.
        let path = of(&room.id, &recording, "transcript/making");
        let answer = server.call(Method::DELETE, &path, &room.host, None).await;
        assert_ne!(answer.0, TOO_OFTEN, "{}", answer.1);
    }
}

#[tokio::test]
async fn an_order_that_does_not_fit_is_refused_and_does_not_count() {
    let server = server_with_texts().await;
    let room = server.room().await;
    let recording = server.record_voices(&room, &[&room.host]).await;
    let with_terms = |terms: Vec<String>| {
        let mut body = order(&both());
        body["terms"] = json!(terms);
        body
    };
    let line = |id: u32, text: &str| json!({"id": id, "text": text, "was": "a"});
    let lines = |lines: Vec<Value>| json!({ "lines": lines });
    let many = |count: u32| lines((1..=count).map(|id| line(id, "b")).collect());
    let (post, put) = (Method::POST, Method::PUT);
    let wrong = [
        (&post, "transcript", json!({})),
        (&post, "transcript", with_terms(vec!["<b>".into()])),
        (&post, "transcript", with_terms(vec!["あ".repeat(51)])),
        (&post, "transcript", with_terms(vec!["a b c d e f".into()])),
        (
            &post,
            "transcript",
            with_terms((0..81).map(|n| n.to_string()).collect()),
        ),
        (&post, "transcript/retry", json!({})),
        (&post, "summary", json!({"shown": null})),
        (&put, "transcript/lines", lines(vec![])),
        (&put, "transcript/lines", many(201)),
        (
            &put,
            "transcript/lines",
            lines(vec![line(1, "b"), line(1, "c")]),
        ),
        (
            &put,
            "transcript/lines",
            lines(vec![line(1, &"あ".repeat(501))]),
        ),
        (
            &put,
            "transcript/lines",
            lines(vec![line(0, "b"), json!({})]),
        ),
    ];
    for _ in 0..4 {
        for (method, rest, body) in &wrong {
            let path = of(&room.id, &recording, rest);
            let answer = server.call((*method).clone(), &path, &room.host, Some(body.clone()));
            let answer = answer.await;
            assert_eq!(answer.0, INVALID, "{rest} {body}: {}", answer.1);
            // Nobody learns more than that they may not.
            let answer = server.call((*method).clone(), &path, &room.guest, Some(body.clone()));
            assert_eq!(answer.await.0, FORBIDDEN);
        }
    }
    for (rest, body) in [
        (
            "transcript",
            with_terms(vec!["あ".repeat(50), " b  c ".into()]),
        ),
        ("transcript/lines", many(200)),
        ("transcript/lines", lines(vec![line(1, &"あ".repeat(500))])),
        ("transcript/lines", lines(vec![line(1, "")])),
    ] {
        let method = if rest == "transcript" { &post } else { &put };
        let path = of(&room.id, &recording, rest);
        let answer = server.call(method.clone(), &path, &room.host, Some(body));
        let answer = answer.await;
        assert!(
            ![INVALID, TOO_OFTEN].contains(&answer.0),
            "{rest}: {}",
            answer.1
        );
    }
    let file = format!("/api/recordings/{recording}/transcript.txt?utc_offset=");
    for (offset, is_wrong) in [
        ("-841", true),
        ("841", true),
        ("9:00", true),
        ("-840", false),
        ("840", false),
        ("540", false),
    ] {
        let path = format!("{file}{offset}");
        let answer = server.call(Method::GET, &path, &room.host, None).await;
        assert_eq!(answer.0 == INVALID, is_wrong, "{offset}: {}", answer.1);
        let answer = server.call(Method::GET, &path, &room.guest, None).await;
        assert_eq!(answer.0, FORBIDDEN);
    }
}

/// The limits need only the day of today, and whoever pays wants to look at the last months.
#[tokio::test]
async fn how_much_was_sent_is_forgotten_after_ninety_days() {
    let server = server_with_texts().await;
    let add = "insert into service_use (day, speech_ms)
        select (now() at time zone 'utc')::date - ago, ago from unnest(array[0, 1, 90, 91, 400]) as ago";
    server.sql(add).await;
    server.store.remove_expired().await.unwrap();
    let left = "select string_agg(speech_ms::text, ' ' order by speech_ms) from service_use";
    let left: String = sqlx::query_scalar(left)
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(left, "0 1 90");
}

// From here on the services answer.

/// Somebody who says something in these seconds. The fake service knows them by how loud they are.
fn voice(number: usize, seconds: &[(usize, usize)]) -> Voice {
    let length = seconds.iter().map(|(_, end)| *end).max().unwrap_or(1);
    let speaks =
        |n: usize| (seconds.iter()).any(|(first, end)| (*first..*end).contains(&(n / 48_000)));
    let wave = |n: usize| (n as f32 * 200. * std::f32::consts::TAU / 48_000.).sin();
    let sample = |n: usize| match speaks(n) {
        true => (wave(n) * number as f32 * 2_000.) as i16,
        false => 0,
    };
    Voice {
        participant_id: ParticipantId(format!("p{number}")),
        display_name: name(number),
        samples: (0..length * 48_000).map(sample).collect(),
    }
}

/// 参加者A, 参加者B and so on.
fn name(number: usize) -> String {
    let letters = ["A", "B", "C", "D", "E", "F"];
    format!("参加者{}", letters[(number - 1) % letters.len()])
}

/// So many people who speak at the same time, each with one parcel.
fn voices(count: usize) -> Vec<Voice> {
    (1..=count).map(|number| voice(number, &[(1, 2)])).collect()
}
/// From 300 ms before the voice to the end of the file.
const PARCEL_MS: i64 = 1_300;

fn who_is(sound: &Sound) -> usize {
    let (samples, _) = sound.0.as_chunks::<2>();
    let loudest = samples
        .iter()
        .map(|sample| i16::from_le_bytes(*sample))
        .max();
    (loudest.unwrap() as f32 / 2_000.).round() as usize
}

/// One word over the whole parcel.
fn says(text: String, number: usize, sound: &Sound) -> Result<Written, ServiceFailure> {
    let word = Word {
        text,
        start_ms: 0,
        end_ms: (sound.0.len() / 32) as u32,
    };
    Ok(Written {
        words: vec![word],
        kept: Some(format!("kept-{number}")),
    })
}

/// 声1 for the first person.
fn hears(number: usize, sound: &Sound) -> Result<Written, ServiceFailure> {
    says(format!("声{}", who_is(sound)), number, sound)
}

fn refused() -> ServiceFailure {
    ServiceFailure::Refused("401".into())
}

fn limit() -> ServiceFailure {
    ServiceFailure::Limit("402".into())
}

fn busy() -> ServiceFailure {
    ServiceFailure::Busy {
        said: "429".into(),
        after: None,
    }
}

fn later() -> ServiceFailure {
    ServiceFailure::Later {
        said: "503".into(),
        after: None,
        timed_out: false,
    }
}

fn enough(is_free: bool) -> ServiceFailure {
    let said = if is_free { "429" } else { "503" }.into();
    ServiceFailure::Enough { said, is_free }
}

fn never() -> ServiceFailure {
    ServiceFailure::Never("422".into())
}

/// A recording that is over, and what the host does with it.
struct Show {
    server: Server,
    room: Room,
    id: RecordingId,
}

impl Show {
    async fn with(voices: Vec<Voice>) -> Self {
        Self::on(server_with_texts().await, voices).await
    }

    async fn on(server: Server, voices: Vec<Voice>) -> Self {
        let room = server.room().await;
        server.speech.answers(hears);
        let id = record(&server, &room, voices).await;
        Self { server, room, id }
    }

    /// The same recording after the server was started again.
    async fn restart_with(self, change: impl FnOnce(&mut Config)) -> Self {
        let server = self.server.restart_with(change).await;
        server.speech.answers(hears);
        Self { server, ..self }
    }

    async fn call(&self, method: Method, rest: &str, body: Option<Value>) -> (StatusCode, Value) {
        let path = of(&self.room.id, &self.id, rest);
        self.server.call(method, &path, &self.room.host, body).await
    }

    /// Something that has to work.
    async fn done(&self, method: Method, rest: &str, body: Option<Value>) -> Value {
        let (status, value) = self.call(method.clone(), rest, body).await;
        assert!(status.is_success(), "{method} {rest}: {status} {value}");
        value
    }

    /// The services that a client has on its screen. Without any it is an old one.
    async fn shown(&self) -> TextServices {
        let path = self.room.path("recordings");
        let list = self.server.ask(Method::GET, &path, &self.room.host, None);
        let RecordingList { text_services, .. } = list.await;
        text_services.unwrap_or_else(both)
    }

    async fn make(&self, summary: bool, replace: bool) -> (StatusCode, Value) {
        let body = json!({"terms": [], "summary": summary, "replace": replace, "shown": self.shown().await});
        self.call(Method::POST, "transcript", Some(body)).await
    }

    async fn has_made(&self, summary: bool) {
        let (status, value) = self.make(summary, true).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{value}");
    }

    async fn retry(&self) -> (StatusCode, Value) {
        let body = json!({ "shown": self.shown().await });
        self.call(Method::POST, "transcript/retry", Some(body))
            .await
    }

    async fn make_summary(&self) -> (StatusCode, Value) {
        let body = json!({ "shown": self.shown().await });
        self.call(Method::POST, "summary", Some(body)).await
    }

    async fn correct(&self, lines: &[(&TranscriptLine, &str)]) -> (StatusCode, Value) {
        let line = |(line, text): &(&TranscriptLine, &str)| json!({"id": line.id, "was": line.text, "text": text});
        let lines: Vec<Value> = lines.iter().map(line).collect();
        self.call(
            Method::PUT,
            "transcript/lines",
            Some(json!({ "lines": lines })),
        )
        .await
    }

    async fn texts(&self) -> RecordingTexts {
        self.seen_by(&self.room.host).await
    }

    async fn seen_by(&self, who: &InCall) -> RecordingTexts {
        let recordings = self.server.recordings(who).await;
        let this = recordings
            .into_iter()
            .find(|recording| recording.id == self.id);
        this.unwrap().texts
    }

    async fn read_by(&self, who: &InCall) -> Transcript {
        let path = of(&self.room.id, &self.id, "transcript");
        self.server.ask(Method::GET, &path, who, None).await
    }

    async fn read(&self) -> Transcript {
        self.read_by(&self.room.host).await
    }

    /// Everything that is said in it, sorted, because of two who speak at once either may be the first.
    async fn lines(&self) -> Vec<String> {
        let lines = self.read().await.lines.into_iter();
        let mut lines: Vec<String> = lines.map(|line| line.text).collect();
        lines.sort();
        lines
    }

    /// Waits until nothing is being made any more, neither the transcript nor its summary.
    async fn settled(&self) -> RecordingTexts {
        let is_over = async || {
            let texts = self.texts().await;
            let is_made =
                |state| matches!(state, MakingState::Waiting | MakingState::Working { .. });
            let is_transcript_over = match texts.transcript {
                TranscriptState::Waiting | TranscriptState::Working { .. } => false,
                TranscriptState::Complete { making, .. } => {
                    making.is_none_or(|making| !is_made(making.state))
                }
                TranscriptState::None | TranscriptState::Failed { .. } => true,
            };
            is_transcript_over && texts.summary != SummaryState::Working
        };
        self.server.until("nothing is being made", is_over).await;
        let texts = self.texts().await;
        if let TranscriptState::Complete { lines, .. } = texts.transcript {
            let there = format!(
                "select count(*) from transcript_lines join transcripts on transcripts.id = transcript_id
                 where readable and recording_id = '{}'",
                self.id
            );
            assert_eq!(self.server.count(&there).await, i64::from(lines));
        }
        texts
    }

    async fn sent(&self, count: usize) {
        let has_come = async || self.server.speech.gate.came() >= count;
        self.server.until("the audio was sent", has_come).await;
        assert_eq!(self.server.speech.gate.came(), count);
    }

    async fn asked_for_a_summary(&self, count: usize) {
        let has_come = async || self.server.summarizer.gate.came() >= count;
        self.server.until("a summary was asked for", has_come).await;
        assert_eq!(self.server.summarizer.gate.came(), count);
    }

    /// What was counted today: the milliseconds of audio, and the units of the summaries.
    async fn used(&self) -> (i64, i64) {
        let used = |column| {
            let query = format!("select coalesce(sum({column}), 0)::bigint from service_use");
            async move { self.server.count(&query).await }
        };
        (used("speech_ms").await, used("summary_units").await)
    }
}

async fn record(server: &Server, room: &Room, voices: Vec<Voice>) -> RecordingId {
    *server.audio.voices.lock().unwrap() = voices;
    assert_eq!(server.put(&room.host, "audio").await.0, StatusCode::OK);
    assert_eq!(server.delete(&room.host).await.0, StatusCode::OK);
    server.recordings(&room.host).await.pop().unwrap().id
}

fn is_complete(texts: &RecordingTexts) -> bool {
    matches!(texts.transcript, TranscriptState::Complete { .. })
}

fn has_holes(texts: &RecordingTexts) -> bool {
    matches!(
        texts.transcript,
        TranscriptState::Complete {
            has_holes: true,
            ..
        }
    )
}

fn has_failed(reason: TextFailure) -> TranscriptState {
    TranscriptState::Failed {
        reason,
        again_at: None,
    }
}

// The way from a recording to its lines.

#[tokio::test]
async fn everybody_s_words_stand_under_their_name_and_at_their_time() {
    let mut came_anew = voice(5, &[(8, 9)]);
    came_anew.display_name = name(1);
    let show = Show::with(vec![
        voice(1, &[(1, 2)]),
        // Both at once.
        voice(2, &[(4, 5)]),
        voice(3, &[(4, 5)]),
        // Two pieces, in one parcel.
        voice(4, &[(6, 7), (12, 13)]),
        came_anew,
    ])
    .await;
    let Show {
        server, room, id, ..
    } = &show;
    server.allow(&room.host, RecordingAccess::Everyone).await;
    let none = show.read().await;
    assert_eq!(none.recording.id, *id);
    assert_eq!(
        (none.lines.len(), none.holes.len(), none.summary),
        (0, 0, None)
    );
    assert_eq!(none.speakers.len(), 5, "whoever is in the recording");
    // What a word says does not count here, so the times of the second piece are told by a word of its own.
    server.speech.answers(|number, sound| {
        let mut written = hears(number, sound)?;
        if who_is(sound) == 4 {
            let word = |text: &str, start_ms, end_ms| Word {
                text: text.into(),
                start_ms,
                end_ms,
            };
            // The first piece has 1700 ms, and there are 600 ms between the two.
            written.words = vec![word("声4", 0, 1_700), word("また声4", 2_300, 4_000)];
        }
        Ok(written)
    });

    let terms = ["田んぼの生き物図鑑", " 参加者B ", ""];
    let body = json!({"terms": terms, "summary": true, "replace": false, "shown": both()});
    let (status, value) = show.call(Method::POST, "transcript", Some(body)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{value}");
    let ordered: RecordingTexts = serde_json::from_value(value).unwrap();
    assert_ne!(ordered.transcript, TranscriptState::None);
    let texts = show.settled().await;
    let complete = TranscriptState::Complete {
        lines: 6,
        has_holes: false,
        may_fill: false,
        making: None,
    };
    assert_eq!(
        (texts.transcript, texts.summary),
        (complete, SummaryState::Complete)
    );

    let transcript = show.read().await;
    let speaker = |id: &ParticipantId| {
        let found = (transcript.speakers.iter()).find(|speaker| speaker.participant_id == *id);
        &*found.unwrap().display_name
    };
    let seconds = |ms: u64| (ms as f64 / 100.).round() / 10.;
    let lines = transcript.lines.iter().map(|line| {
        let when = (seconds(line.start_ms), seconds(line.end_ms));
        (
            speaker(&line.participant_id),
            &*line.participant_id.0,
            &*line.text,
            when,
        )
    });
    // A little before each voice and after it, but not behind the end of a file.
    let expected = [
        ("参加者A", "p1", "声1", (0.7, 2.)),
        ("参加者B", "p2", "声2", (3.7, 5.)),
        ("参加者C", "p3", "声3", (3.7, 5.)),
        ("参加者D", "p4", "声4", (5.7, 7.4)),
        ("参加者A", "p5", "声5", (7.7, 9.)),
        ("参加者D", "p4", "また声4", (11.7, 13.)),
    ];
    let mut lines: Vec<_> = lines.collect();
    // Of two that begin together either may be the first.
    lines[1..3].sort_by_key(|line| line.2);
    assert_eq!(lines, expected);
    assert_eq!(transcript.room_title, "Radio");
    assert_eq!(transcript.text_services, Some(both()));
    assert_eq!(transcript.recording.texts, texts);
    let summary = transcript.summary.clone().unwrap();
    assert_eq!((&*summary.overview, summary.outdated), ("要約0", false));
    assert_eq!(
        summary.topics[0].start_ms,
        Some(transcript.lines[0].start_ms)
    );

    // What went along with the audio, and what the meeting has kept.
    let names = [
        "参加者A",
        "参加者B",
        "参加者C",
        "参加者D",
        "Radio",
        "田んぼの生き物図鑑",
    ];
    let sent = std::mem::take(&mut *server.speech.sent.lock().unwrap());
    assert_eq!(sent.len(), 5);
    assert!(
        sent.iter().all(|(_, terms)| *terms == names),
        "{:?}",
        sent[0].1
    );
    assert_eq!(transcript.terms, ["田んぼの生き物図鑑", "参加者B"]);
    let (talk, max_tokens) = server.summarizer.sent.lock().unwrap()[0].clone();
    assert_eq!(
        (&*talk.title, talk.terms, max_tokens),
        ("Radio", names.map(String::from).to_vec(), 32_000)
    );
    let said: Vec<_> = talk
        .lines
        .iter()
        .map(|(name, start_ms, text)| (&**name, *start_ms, &**text))
        .collect();
    let read = transcript
        .lines
        .iter()
        .map(|line| (speaker(&line.participant_id), line.start_ms, &*line.text));
    assert_eq!(said, read.collect::<Vec<_>>());

    // A guest reads the same, but nobody has to know the terms who cannot use them.
    let for_guest = show.read_by(&room.guest).await;
    assert_eq!(
        for_guest,
        Transcript {
            terms: vec![],
            ..transcript
        }
    );
}

#[tokio::test]
async fn the_percentage_only_goes_up() {
    let show = Show::with(voices(6)).await;
    let gate = &show.server.speech.gate;
    gate.hold();
    show.has_made(false).await;
    show.sent(4).await;
    let mut seen = Vec::new();
    for written in 0..6 {
        let percent = async || match show.texts().await.transcript {
            TranscriptState::Working { percent } => Some(percent),
            _ => None,
        };
        let expected = Some((written * 100 / 6) as u8);
        (show.server.until("the next one is written", async || {
            percent().await == expected
        }))
        .await;
        seen.push(percent().await.unwrap());
        gate.let_through(1);
    }
    assert_eq!(seen, [0, 16, 33, 50, 66, 83]);
    assert!(is_complete(&show.settled().await));
}

/// Two hosts wait for each other and not for a service that refuses both.
#[tokio::test]
async fn one_recording_is_written_after_the_other_and_a_summary_does_not_wait_for_it() {
    let first = Show::with(voices(2)).await;
    first.has_made(true).await;
    first.settled().await;
    let Show { server, room, id } = first;
    let second = record(&server, &room, voices(3)).await;
    let show = |id| Show { server, room, id };
    let mut show = show(second);
    show.server.speech.gate.hold();
    show.has_made(true).await;
    show.sent(5).await;

    show.id = id;
    show.has_made(true).await;
    let waits = TranscriptState::Complete {
        lines: 2,
        has_holes: false,
        may_fill: false,
        making: Some(Making {
            whole: true,
            state: MakingState::Waiting,
        }),
    };
    assert_eq!(show.texts().await.transcript, waits);
    // There is a place at the service, and it is not for the next one.
    tokio::time::sleep(Duration::from_millis(100)).await;
    show.sent(5).await;
    show.done(Method::DELETE, "transcript/making", None).await;
    let (status, value) = show.make_summary().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{value}");
    assert_eq!(show.settled().await.summary, SummaryState::Complete);
    show.has_made(false).await;
    show.server.speech.gate.let_go();
    show.settled().await;
    show.sent(7).await;
    assert_eq!(show.lines().await, ["声1", "声2"]);
}

#[tokio::test]
async fn nobody_has_spoken() {
    let mut show = Show::with(vec![voice(1, &[(1, 1)]), voice(2, &[(1, 1)])]).await;
    let nothing = TranscriptState::Complete {
        lines: 0,
        has_holes: false,
        may_fill: false,
        making: None,
    };
    show.has_made(true).await;
    let texts = show.settled().await;
    // There is nothing to make a summary of.
    assert_eq!(
        (texts.transcript, texts.summary),
        (nothing, SummaryState::None)
    );
    assert_eq!(show.server.speech.gate.came(), 0);
    let (status, value) = show.make_summary().await;
    assert_eq!(status, CONFLICT, "{value}");

    // Or it was a cough, and the service has heard no word.
    show.id = record(&show.server, &show.room, voices(1)).await;
    show.server.speech.answers(|_, _| Ok(Written::default()));
    show.has_made(true).await;
    let texts = show.settled().await;
    assert_eq!(
        (texts.transcript, texts.summary),
        (nothing, SummaryState::None)
    );
    assert_eq!(show.server.speech.gate.came(), 1);
    assert_eq!(show.server.summarizer.gate.came(), 0);
    assert_eq!(show.read().await.speakers.len(), 1);
}

#[tokio::test]
async fn a_recording_that_broke_off_or_has_no_manifest_is_written_like_any_other() {
    let show = Show::with(voices(2)).await;
    let folder = show.server.dir.path().join(&show.id.0);
    std::fs::remove_file(folder.join("manifest.json")).unwrap();
    show.has_made(false).await;
    show.settled().await;
    assert_eq!(show.lines().await, ["声1", "声2"]);
    let names = show
        .read()
        .await
        .speakers
        .into_iter()
        .map(|speaker| speaker.display_name);
    assert_eq!(names.collect::<Vec<_>>(), ["参加者A", "参加者B"]);

    let Show { server, room, .. } = show;
    *server.audio.voices.lock().unwrap() = voices(3);
    server.put(&room.host, "audio").await;
    let server = server.crash().await;
    server.wait_for(&room, |state| !state.is_active()).await;
    server.speech.answers(hears);
    let recording = server.recordings(&room.host).await.pop().unwrap();
    assert!(recording.interrupted);
    let id = recording.id;
    let show = Show { server, room, id };
    show.has_made(false).await;
    show.settled().await;
    assert_eq!(show.lines().await, ["声1", "声2", "声3"]);
}

#[tokio::test]
async fn a_file_that_is_gone_is_a_hole_and_without_any_there_is_no_transcript() {
    let show = Show::with(voices(3)).await;
    let folder = show.server.dir.path().join(&show.id.0);
    let hide = |number| {
        let file = |ending| folder.join(format!("participant-{number}.{ending}"));
        std::fs::rename(file("wav"), file("gone")).unwrap();
    };
    let bring_back = |number| {
        let file = |ending| folder.join(format!("participant-{number}.{ending}"));
        std::fs::rename(file("gone"), file("wav")).unwrap();
    };
    (1..=3).for_each(hide);
    show.has_made(false).await;
    let texts = show.settled().await;
    assert_eq!(texts.transcript, has_failed(TextFailure::FilesMissing));
    assert_eq!(show.server.speech.gate.came(), 0);

    // They were on a disk that is there again, but not all of them.
    [1, 3].into_iter().for_each(bring_back);
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    let holed = show.settled().await;
    let with_hole = TranscriptState::Complete {
        lines: 2,
        has_holes: true,
        may_fill: true,
        making: None,
    };
    assert_eq!(holed.transcript, with_hole);
    show.sent(2).await;
    let transcript = show.read().await;
    let whole = Hole {
        participant_id: ParticipantId("p2".into()),
        start_ms: 0,
        end_ms: 2_000,
    };
    assert_eq!(transcript.holes, [whole]);
    assert_eq!(transcript.speakers.len(), 3);

    // Without its file it stays a hole. With it, only what is missing is sent.
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    assert_eq!(show.settled().await, holed);
    show.sent(2).await;
    bring_back(2);
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    let whole = show.settled().await;
    assert!(is_complete(&whole) && !has_holes(&whole), "{whole:?}");
    assert_ne!(whole.version, holed.version);
    show.sent(3).await;
    // As a parcel like any other, and not as the whole file.
    assert_eq!(show.used().await.0, 3 * PARCEL_MS);
    assert_eq!(show.lines().await, ["声1", "声2", "声3"]);
    let (status, value) = show.retry().await;
    assert_eq!(status, CONFLICT, "nothing is missing any more: {value}");

    // One that goes after it was found out when they speak.
    let gate = &show.server.speech.gate;
    gate.hold();
    let id = record(&show.server, &show.room, voices(6)).await;
    let show = Show { id, ..show };
    show.has_made(false).await;
    show.sent(3 + 4).await;
    let file = show
        .server
        .dir
        .path()
        .join(&show.id.0)
        .join("participant-6.wav");
    std::fs::remove_file(file).unwrap();
    show.server.speech.gate.let_go();
    let texts = show.settled().await;
    assert!(has_holes(&texts), "{texts:?}");
    let holes = show.read().await.holes;
    assert_eq!(holes.len(), 1);
    assert_eq!(
        (&*holes[0].participant_id.0, holes[0].start_ms / 100),
        ("p6", 7)
    );
}

// What goes wrong.

/// What a service answers, why the transcript has failed then, how many requests it took, and how many parcels stay
/// counted for the day.
#[tokio::test]
async fn each_way_in_which_a_service_fails_has_its_own_end() {
    use TextFailure::{ServiceLimit, ServiceRefused, ServiceUnavailable};
    let show = Show::with(voices(1)).await;
    let speech = &show.server.speech;
    let mut requests = 0;
    let mut counted = 0;
    for (failure, reason, tries, paid) in [
        // Our setting, or our bill. A second try would change nothing, and nobody has worked on it.
        (refused(), ServiceRefused, 1, 0),
        (limit(), ServiceLimit, 1, 0),
        // It may be well again soon. After a silence nobody knows whether it has to be paid.
        (busy(), ServiceUnavailable, 5, 0),
        (later(), ServiceUnavailable, 5, 5),
        // Somebody may try it again, but no program by itself.
        (enough(true), ServiceUnavailable, 1, 0),
        (enough(false), ServiceUnavailable, 1, 1),
        (never(), ServiceRefused, 1, 1),
    ] {
        let answer = failure.clone();
        speech.answers(move |_, _| Err(answer.clone()));
        match show.texts().await.transcript {
            TranscriptState::None => show.has_made(true).await,
            _ => assert_eq!(show.retry().await.0, StatusCode::ACCEPTED),
        }
        let texts = show.settled().await;
        assert_eq!(texts.transcript, has_failed(reason), "{failure:?}");
        (requests, counted) = (requests + tries, counted + paid);
        show.sent(requests).await;
        assert_eq!(show.used().await, (counted * PARCEL_MS, 0), "{failure:?}");
    }
    // Whatever it was, it goes on once the service is well again.
    speech.answers(hears);
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    let texts = show.settled().await;
    assert!(is_complete(&texts));
    assert_eq!(texts.summary, SummaryState::Complete);
    show.sent(requests + 1).await;
}

#[tokio::test]
async fn a_service_that_says_nothing_is_asked_again() {
    let server = server_with(|config| {
        config.texts = Some(text_settings("elevenlabs", true));
        config.timing.texts.patience = Some(Duration::from_millis(50));
    });
    let show = Show::on(server.await, voices(1)).await;
    show.server.speech.gate.hold();
    show.has_made(false).await;
    let texts = show.settled().await;
    assert_eq!(
        texts.transcript,
        has_failed(TextFailure::ServiceUnavailable)
    );
    show.sent(5).await;
    assert_eq!(
        show.used().await.0,
        5 * PARCEL_MS,
        "it may have worked on each of them"
    );
}

/// Whatever has been deleted, however that has come about, is not sent any more.
#[tokio::test]
async fn what_is_gone_when_its_turn_comes_is_not_sent() {
    let show = Show::with(voices(1)).await;
    let Show { server, .. } = &show;
    server.speech.answers(|_, _| {
        Err(ServiceFailure::Busy {
            said: String::new(),
            after: Some(Duration::from_millis(300)),
        })
    });
    show.has_made(false).await;
    show.sent(1).await;
    // Without a word to the worker.
    server.sql("delete from transcripts").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    show.sent(1).await;
    // It is there for the next one.
    server.speech.answers(hears);
    show.has_made(true).await;
    assert_eq!(show.settled().await.summary, SummaryState::Complete);
    show.sent(2).await;
    let after = Some(Duration::from_millis(300));
    server.summarizer.answers(move |_, _| {
        let said = String::new();
        let busy = ServiceFailure::Busy { said, after };
        (Err(SummaryFailure::Service(busy)), None)
    });
    assert_eq!(show.make_summary().await.0, StatusCode::ACCEPTED);
    show.asked_for_a_summary(2).await;
    show.done(Method::DELETE, "summary/making", None).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    show.asked_for_a_summary(2).await;
    assert_eq!(show.settled().await.summary, SummaryState::Complete);
}

/// Whoever fills a hole has asked for words and not for a summary.
#[tokio::test]
async fn a_summary_that_somebody_has_deleted_does_not_come_back_with_missing_parts() {
    let show = Show::with(voices(2)).await;
    show.server
        .speech
        .answers(|number, sound| match who_is(sound) {
            2 => Err(never()),
            _ => hears(number, sound),
        });
    show.has_made(true).await;
    assert_eq!(show.settled().await.summary, SummaryState::Complete);
    show.done(Method::DELETE, "summary", None).await;
    show.server.speech.answers(hears);
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    let texts = show.settled().await;
    assert!(!has_holes(&texts), "{texts:?}");
    assert_eq!(texts.summary, SummaryState::None);
    show.asked_for_a_summary(1).await;
}

#[tokio::test]
async fn while_one_parcel_waits_the_others_go_on() {
    let show = Show::with(voices(6)).await;
    // The first person is not heard at once, and the service says when it wants to be asked again.
    let wait = Duration::from_secs(1);
    let tries = AtomicUsize::new(0);
    show.server.speech.answers(move |number, sound| {
        let is_first = who_is(sound) == 1 && tries.fetch_add(1, SeqCst) == 0;
        match is_first {
            true => Err(ServiceFailure::Busy {
                said: String::new(),
                after: Some(wait),
            }),
            false => hears(number, sound),
        }
    });
    let begun = Instant::now();
    show.has_made(false).await;
    let written = "select count(*) from transcript_parcels where state = 'written'";
    let others = async || show.server.count(written).await == 5;
    show.server.until("the others are written", others).await;
    show.sent(6).await;
    let texts = show.settled().await;
    assert!(is_complete(&texts) && !has_holes(&texts), "{texts:?}");
    // Although our own wait is only 10 ms.
    assert!(begun.elapsed() >= wait, "{:?}", begun.elapsed());
    show.sent(7).await;
}

/// However few there are: nobody may read that nobody has spoken.
#[tokio::test]
async fn if_every_parcel_is_refused_it_is_not_the_parcels() {
    for count in [1, 2, 5, 10] {
        let show = Show::with(voices(count)).await;
        show.server.speech.answers(|_, _| Err(never()));
        show.has_made(true).await;
        let texts = show.settled().await;
        assert_eq!(
            texts.transcript,
            has_failed(TextFailure::ServiceRefused),
            "{count}"
        );
        // With the third one that is known. By then a service with four places has got two more and not all.
        assert!(show.server.speech.gate.came() <= 6, "{count}");
        assert_eq!(show.server.summarizer.gate.came(), 0);
    }
}

#[tokio::test]
async fn a_refused_parcel_is_a_hole_that_can_be_filled_later() {
    let show = Show::with(voices(3)).await;
    let Show { server, room, .. } = &show;
    server.allow(&room.host, RecordingAccess::Everyone).await;
    let refuses_the_second = |number, sound: &Sound| match who_is(sound) {
        2 => Err(never()),
        _ => hears(number, sound),
    };
    server.speech.answers(refuses_the_second);
    show.has_made(true).await;
    let holed = show.settled().await;
    assert!(has_holes(&holed), "{holed:?}");
    assert_eq!(holed.summary, SummaryState::Complete);
    let transcript = show.read().await;
    let hole = &transcript.holes[..];
    assert_eq!(hole.len(), 1);
    assert_eq!(
        (&*hole[0].participant_id.0, hole[0].start_ms, hole[0].end_ms),
        ("p2", 700, 2_000)
    );
    let first = &transcript.lines[0];
    let (status, value) = show.correct(&[(first, "直した声")]).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let corrected = show.texts().await;
    show.sent(3).await;

    // Refused again. Nothing is lost by that.
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    assert_eq!(show.settled().await, corrected);
    show.sent(4).await;

    // While they are made, the host sees it and others do not. The percentage is that of the missing part.
    server.speech.gate.hold();
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    show.sent(5).await;
    let making = |texts: &RecordingTexts| match texts.transcript {
        TranscriptState::Complete { making, .. } => making,
        _ => panic!("{texts:?}"),
    };
    let missing = Making {
        whole: false,
        state: MakingState::Working { percent: 0 },
    };
    assert_eq!(making(&show.texts().await), Some(missing));
    assert_eq!(making(&show.seen_by(&room.guest).await), None);
    assert_eq!(show.lines().await.len(), 2);
    // A correction is possible meanwhile, and stopping leaves what is there.
    let transcript = show.read().await;
    let (status, _) = show
        .correct(&[(&transcript.lines[1], "これも直した")])
        .await;
    assert_eq!(status, StatusCode::OK);
    show.done(Method::DELETE, "transcript/making", None).await;
    let stopped = show.texts().await;
    assert_eq!((making(&stopped), has_holes(&stopped)), (None, true));
    server.speech.answers(hears);
    server.speech.gate.let_go();

    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    let whole = show.settled().await;
    assert!(is_complete(&whole) && !has_holes(&whole), "{whole:?}");
    assert_eq!(show.lines().await, ["これも直した", "声2", "直した声"]);
    let transcript = show.read().await;
    assert_eq!(
        transcript
            .lines
            .iter()
            .filter(|line| line.corrected)
            .count(),
        2
    );
    // The summary knows less than there is now, and nobody has ordered another one.
    assert!(transcript.summary.unwrap().outdated);
    show.asked_for_a_summary(1).await;
}

/// Each of them counts for the day whenever it is sent, and maybe for the bill.
#[tokio::test]
async fn of_missing_parts_that_are_refused_again_only_three_are_sent() {
    let show = Show::with(voices(8)).await;
    let Show { server, .. } = &show;
    server.speech.answers(|number, sound| match number {
        0 => hears(number, sound),
        _ => Err(never()),
    });
    server.speech.gate.hold();
    show.has_made(false).await;
    show.sent(4).await;
    server.speech.gate.let_through(1);
    let written = "select count(*) from transcript_lines";
    server
        .until("one is written", async || server.count(written).await == 1)
        .await;
    server.speech.gate.let_go();
    assert!(has_holes(&show.settled().await));
    show.sent(8).await;

    let who_was_sent = |requests: std::ops::Range<usize>| -> Vec<usize> {
        let sent = server.speech.sent.lock().unwrap();
        let requests = sent[requests].iter();
        requests.map(|(sound, _)| who_is(sound)).collect()
    };
    let refused_again = Some(Making {
        whole: false,
        state: MakingState::Failed {
            reason: TextFailure::ServiceRefused,
            again_at: None,
        },
    });
    for round in 1..=2 {
        assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
        let texts = show.settled().await;
        let TranscriptState::Complete { lines, making, .. } = texts.transcript else {
            panic!("{texts:?}");
        };
        assert_eq!((lines, making), (1, refused_again));
        show.sent(8 + 3 * round).await;
        assert_eq!(show.used().await.0, (8 + 3 * round as i64) * PARCEL_MS);
    }
    // Those that were refused more often come last. Otherwise nobody would ever try the others.
    let (first, second) = (who_was_sent(8..11), who_was_sent(11..14));
    assert!(first.iter().all(|person| !second.contains(person)));
    server
        .speech
        .answers(move |number, sound| match first.contains(&who_is(sound)) {
            true => Err(never()),
            false => hears(number, sound),
        });
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    let holed = TranscriptState::Complete {
        lines: 5,
        has_holes: true,
        may_fill: true,
        making: None,
    };
    assert_eq!(show.settled().await.transcript, holed);
    show.sent(8 + 3 + 3 + 7).await;
}

#[tokio::test]
async fn what_has_failed_half_way_goes_on_there() {
    let show = Show::with(voices(5)).await;
    let gate = &show.server.speech.gate;
    show.server.speech.answers(|number, sound| match number {
        0..3 => hears(number, sound),
        _ => Err(limit()),
    });
    gate.hold();
    show.has_made(false).await;
    show.sent(4).await;
    for written in 1..=3 {
        gate.let_through(1);
        let query = "select count(*) from transcript_lines";
        (show.server.until("it is written", async || {
            show.server.count(query).await == written
        }))
        .await;
    }
    gate.let_go();
    let texts = show.settled().await;
    assert_eq!(texts.transcript, has_failed(TextFailure::ServiceLimit));
    // Nobody reads half of it.
    assert_eq!(show.read().await.lines, []);
    show.sent(5).await;
    show.server.speech.answers(hears);
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    assert!(is_complete(&show.settled().await));
    show.sent(7).await;
    assert_eq!(show.lines().await, ["声1", "声2", "声3", "声4", "声5"]);
}

/// A server for texts is not the only one that uses the database, and it is restarted now and then.
#[tokio::test]
async fn while_the_database_is_away_the_work_waits() {
    let show = Show::with(voices(1)).await;
    let server = &show.server;
    server.speech.gate.hold();
    show.has_made(false).await;
    show.sent(1).await;
    // So many requests wait for one row that there is no connection left.
    let mut lock = server.pool.begin().await.unwrap();
    sqlx::query("select from rooms for update")
        .execute(&mut *lock)
        .await
        .unwrap();
    let path = show.room.path("recording-access");
    let body = json!({"recording_access": "everyone"});
    let ask = || {
        server
            .request(Method::PUT, &path, &show.room.host)
            .json(&body)
            .send()
    };
    let asking: Vec<_> = (0..12).map(|_| tokio::spawn(ask())).collect();
    let waits = "select count(*) from pg_stat_activity
        where datname = current_database() and wait_event_type = 'Lock'";
    server
        .until("there is none left", async || {
            server.count(waits).await >= 10
        })
        .await;
    server.speech.gate.let_go();
    // By then it has given up once.
    tokio::time::sleep(Duration::from_millis(5_500)).await;
    lock.rollback().await.unwrap();
    for asked in asking {
        let _ = asked.await.unwrap();
    }
    assert!(is_complete(&show.settled().await));
    show.sent(1).await;
}

#[tokio::test]
async fn a_crash_ends_one_transcript_and_not_the_worker() {
    let show = Show::with(voices(3)).await;
    show.server
        .speech
        .answers(|number, sound| match who_is(sound) {
            2 => panic!("of the test"),
            _ => hears(number, sound),
        });
    show.has_made(true).await;
    let texts = show.settled().await;
    assert_eq!(texts.transcript, has_failed(TextFailure::Internal));

    // A summary, with everything that belongs to it.
    let Show { server, room, id } = show;
    let next = record(&server, &room, voices(1)).await;
    let mut show = Show {
        server,
        room,
        id: next,
    };
    show.server.summarizer.answers(|_, _| panic!("of the test"));
    show.has_made(true).await;
    let texts = show.settled().await;
    let reason = TextFailure::Internal;
    let again_at = None;
    assert!(is_complete(&texts), "{texts:?}");
    assert_eq!(texts.summary, SummaryState::Failed { reason, again_at });

    // And a plan, here with an id that the database does not take. How a crash in one ends is tested in worker.rs.
    show.id = id;
    show.server.speech.answers(hears);
    let file = show
        .server
        .dir
        .path()
        .join(&show.id.0)
        .join("manifest.json");
    let before = std::fs::read(&file).unwrap();
    let mut manifest: Value = serde_json::from_slice(&before).unwrap();
    manifest["participants"][0]["participant_id"] = json!("\0");
    std::fs::write(&file, manifest.to_string()).unwrap();
    show.has_made(false).await;
    assert_eq!(
        show.settled().await.transcript,
        has_failed(TextFailure::Internal)
    );

    // What comes after all this is written.
    std::fs::write(&file, before).unwrap();
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    assert!(is_complete(&show.settled().await));
}

// Another service.

/// What people were told is that their voices go to this one, and to no other.
#[tokio::test]
async fn another_service_gets_nothing_of_what_was_begun_with_the_first() {
    let show = Show::with(voices(3)).await;
    show.server.speech.gate.hold();
    show.has_made(true).await;
    show.sent(3).await;
    show.server.speech.gate.let_through(1);
    let written = "select count(*) from transcript_lines";
    (show.server.until("one is written", async || {
        show.server.count(written).await == 1
    }))
    .await;

    let azure = |config: &mut Config| config.texts = Some(text_settings("azure", true));
    let show = show.restart_with(azure).await;
    let texts = show.settled().await;
    let changed = has_failed(TextFailure::ServiceChanged);
    assert_eq!(texts.transcript, changed);
    let (status, value) = show.retry().await;
    assert_eq!(status, CONFLICT, "{value}");
    let show = show.restart_with(|_| {}).await;
    assert_eq!(show.texts().await.transcript, changed);
    tokio::time::sleep(Duration::from_millis(100)).await;
    show.sent(0).await;

    // The first one can go on where it was.
    let back = |config: &mut Config| config.texts = Some(text_settings("elevenlabs", true));
    let show = show.restart_with(back).await;
    assert_eq!(
        show.texts().await.transcript,
        has_failed(TextFailure::ServiceUnavailable)
    );
    show.sent(0).await;
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    assert!(is_complete(&show.settled().await));
    show.sent(2).await;

    // Whoever has read the new name can order a new one there.
    let show = show.restart_with(azure).await;
    show.has_made(false).await;
    assert!(is_complete(&show.settled().await));
    show.sent(3).await;
}

#[tokio::test]
async fn the_same_holds_for_a_summary() {
    let show = Show::with(voices(1)).await;
    show.server.summarizer.gate.hold();
    show.has_made(true).await;
    show.asked_for_a_summary(1).await;
    // The one that was asked for is another one than the one of today.
    let openai = settings_of("elevenlabs", Some("openai"));
    let show = show
        .restart_with(|config| config.texts = Some(openai))
        .await;
    let texts = show.settled().await;
    let because = |reason| SummaryState::Failed {
        reason,
        again_at: None,
    };
    assert_eq!(texts.summary, because(TextFailure::ServiceChanged));
    assert_eq!(show.server.summarizer.sent.lock().unwrap().len(), 0);
    // Ordering it again names the one of today.
    let (status, value) = show.make_summary().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{value}");
    assert_eq!(show.settled().await.summary, SummaryState::Complete);
    let of_today = "select count(*) from summaries where service = 'openai'";
    assert_eq!(show.server.count(of_today).await, 1);
}

#[tokio::test]
async fn without_a_service_what_waits_ends_and_what_is_there_can_be_read() {
    let show = Show::with(voices(2)).await;
    show.has_made(true).await;
    show.settled().await;
    show.server.speech.gate.hold();
    show.server.summarizer.gate.hold();
    let (status, _) = show.make_summary().await;
    assert_eq!(status, StatusCode::ACCEPTED);
    show.asked_for_a_summary(2).await;
    let Show { server, room, id } = show;
    let waiting = record(&server, &room, voices(2)).await;
    let mut show = Show {
        server,
        room,
        id: waiting.clone(),
    };
    show.has_made(true).await;
    show.sent(4).await;

    let mut show = {
        show.id = id;
        show.restart_with(|config| config.texts = None).await
    };
    let texts = show.settled().await;
    assert!(is_complete(&texts));
    let reason = TextFailure::NoService;
    let again_at = None;
    assert_eq!(texts.summary, SummaryState::Failed { reason, again_at });
    let transcript = show.read().await;
    assert_eq!(
        (transcript.lines.len(), transcript.text_services),
        (2, None)
    );
    assert!(transcript.summary.is_some(), "the one from before");
    let (status, value) = show.correct(&[(&transcript.lines[0], "直した")]).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    show.id = waiting;
    assert_eq!(show.settled().await.transcript, has_failed(reason));
    show.sent(0).await;
}

// A new one beside the old one.

#[tokio::test]
async fn the_old_one_is_read_until_the_new_one_is_there() {
    let show = Show::with(voices(2)).await;
    show.server
        .allow(&show.room.host, RecordingAccess::Everyone)
        .await;
    show.has_made(true).await;
    show.settled().await;
    let lines = show.read().await.lines;
    show.correct(&[(&lines[0], "直した声")]).await;
    let old = show.texts().await;
    let read = show.read().await;
    assert!(read.summary.as_ref().unwrap().outdated);
    let (status, value) = show.make(true, false).await;
    assert_eq!(status, CONFLICT, "{value}");

    let making = |texts: &RecordingTexts| match texts.transcript {
        TranscriptState::Complete { making, .. } => making,
        _ => panic!("{texts:?}"),
    };
    let is_the_old_one = async |show: &Show| {
        for who in show.room.everybody() {
            let now = show.read_by(who).await;
            assert_eq!((&now.lines, &now.summary), (&read.lines, &read.summary));
            let texts = show.seen_by(who).await;
            assert_eq!(texts.version, old.version);
            // Only the host and the co-hosts hear that there is another one.
            let hears = [&show.room.host, &show.room.co_host].map(|person| &person.participant_id);
            let hears = hears.contains(&&who.participant_id);
            assert!(hears || making(&texts).is_none(), "{texts:?}");
        }
    };
    // Stopped.
    show.server.speech.gate.hold();
    show.has_made(true).await;
    show.sent(4).await;
    let whole = true;
    let state = MakingState::Working { percent: 0 };
    assert_eq!(making(&show.texts().await), Some(Making { whole, state }));
    is_the_old_one(&show).await;
    for (method, rest, body) in [
        (Method::POST, "summary", json!({"shown": both()})),
        (
            Method::PUT,
            "transcript/lines",
            json!({"lines": [{"id": 1, "text": "a", "was": "直した声"}]}),
        ),
    ] {
        let (status, value) = show.call(method, rest, Some(body)).await;
        assert_eq!(
            status, CONFLICT,
            "{rest}: it would be gone with the old one: {value}"
        );
    }
    let (status, value) = show.make(true, true).await;
    assert_eq!(status, CONFLICT, "{value}");
    show.done(Method::DELETE, "transcript/making", None).await;
    assert_eq!(show.texts().await, old);
    is_the_old_one(&show).await;

    // Failed, and thrown away.
    show.server.speech.answers(|_, _| Err(limit()));
    show.server.speech.gate.let_go();
    show.has_made(true).await;
    let texts = show.settled().await;
    let reason = TextFailure::ServiceLimit;
    let again_at = None;
    let state = MakingState::Failed { reason, again_at };
    assert_eq!(making(&texts), Some(Making { whole, state }));
    is_the_old_one(&show).await;
    let (status, value) = show.make(true, false).await;
    assert_eq!(status, CONFLICT, "{value}");
    show.done(Method::DELETE, "transcript/making", None).await;
    assert_eq!(show.texts().await, old);

    // Failed and tried again, with a restart in between, until it takes the place of the old one.
    show.has_made(true).await;
    assert_eq!(making(&show.settled().await), Some(Making { whole, state }));
    let show = show.restart_with(|_| {}).await;
    is_the_old_one(&show).await;
    show.server.speech.gate.hold();
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    show.sent(2).await;
    show.server.speech.gate.let_through(1);
    let half = Some(Making {
        whole,
        state: MakingState::Working { percent: 50 },
    });
    let is_half = async || making(&show.texts().await) == half;
    show.server.until("one is written", is_half).await;
    let show = show.restart_with(|_| {}).await;
    let texts = show.settled().await;
    assert_eq!(
        (making(&texts), texts.summary),
        (None, SummaryState::Complete)
    );
    assert_ne!(texts.version, old.version);
    let now = show.read_by(&show.room.guest).await;
    assert!(
        now.lines.iter().all(|line| !line.corrected),
        "{:?}",
        now.lines
    );
    assert!(!now.summary.unwrap().outdated);
    let transcripts = "select count(*) from transcripts";
    assert_eq!(show.server.count(transcripts).await, 1);
}

/// What somebody has corrected would be gone for that.
#[tokio::test]
async fn a_new_one_with_less_in_it_does_not_take_the_place_of_the_old_one() {
    let show = Show::with(voices(3)).await;
    let Show { server, .. } = &show;
    show.has_made(true).await;
    show.settled().await;
    let lines = show.read().await.lines;
    show.correct(&[(&lines[0], "直した声")]).await;
    let (old, read) = (show.texts().await, show.read().await);
    let has_failed_beside_it = async |reason| {
        let texts = show.settled().await;
        let TranscriptState::Complete { making, .. } = texts.transcript else {
            panic!("{texts:?}");
        };
        let state = MakingState::Failed {
            reason,
            again_at: None,
        };
        assert_eq!(making, Some(Making { whole: true, state }));
        let now = show.read().await;
        assert_eq!((&now.lines, &now.holes), (&read.lines, &read.holes));
        assert_eq!(
            (texts.version, now.summary),
            (old.version.clone(), read.summary.clone())
        );
    };
    let is_thrown_away = async || {
        show.done(Method::DELETE, "transcript/making", None).await;
        assert_eq!(show.texts().await, old);
    };
    let refuses_the_second = |number, sound: &Sound| match who_is(sound) {
        2 => Err(never()),
        _ => hears(number, sound),
    };

    // With a hole that the old one does not have. Only that part is sent when it is tried again.
    server.speech.answers(refuses_the_second);
    show.has_made(true).await;
    has_failed_beside_it(TextFailure::ServiceUnavailable).await;
    show.sent(6).await;
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    has_failed_beside_it(TextFailure::ServiceUnavailable).await;
    show.sent(7).await;
    is_thrown_away().await;
    let folder = server.dir.path().join(&show.id.0);
    let (file, gone) = (folder.join("participant-3.wav"), folder.join("gone"));
    std::fs::rename(&file, &gone).unwrap();
    server.speech.answers(hears);
    show.has_made(true).await;
    has_failed_beside_it(TextFailure::FilesMissing).await;
    show.sent(9).await;
    is_thrown_away().await;
    std::fs::rename(&gone, &file).unwrap();

    // Without a word, although there were some. Then nobody knows which part it is.
    server.speech.answers(|_, _| Ok(Written::default()));
    show.has_made(true).await;
    has_failed_beside_it(TextFailure::ServiceUnavailable).await;
    show.sent(12).await;
    server.speech.answers(hears);
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    let whole = |texts: &RecordingTexts| match texts.transcript {
        TranscriptState::Complete { making, .. } => making.is_none(),
        _ => false,
    };
    let texts = show.settled().await;
    assert!(whole(&texts) && texts.version != old.version, "{texts:?}");
    assert_eq!(show.lines().await, ["声1", "声2", "声3"]);
    show.sent(15).await;
    // A summary of what was never read has not been paid.
    show.asked_for_a_summary(2).await;
}

/// Otherwise nobody could ever make a recording anew that has a part which no service takes.
#[tokio::test]
async fn a_new_one_with_the_same_hole_takes_the_place_of_the_old_one() {
    let show = Show::with(voices(3)).await;
    show.server
        .speech
        .answers(|number, sound| match who_is(sound) {
            2 => Err(never()),
            _ => hears(number, sound),
        });
    show.has_made(false).await;
    let old = show.settled().await;
    assert!(has_holes(&old), "{old:?}");
    show.has_made(false).await;
    let new = show.settled().await;
    assert_eq!(new.transcript, old.transcript);
    assert_ne!(new.version, old.version);
    // One in which nobody has said anything is replaced by whatever comes.
    let lines = show.read().await.lines;
    show.correct(&[(&lines[0], ""), (&lines[1], "")]).await;
    let old = show.settled().await;
    show.server.speech.answers(|_, sound| match who_is(sound) {
        2 => Err(never()),
        _ => Ok(Written::default()),
    });
    show.has_made(false).await;
    let new = show.settled().await;
    assert_eq!(new.transcript, old.transcript);
    assert_ne!(new.version, old.version);
}

// Several people at the same moment.

#[tokio::test]
async fn of_two_who_order_at_the_same_moment_one_is_too_late() {
    let show = Show::with(voices(1)).await;
    let Show { server, room, id } = &show;
    let path = of(&room.id, id, "transcript");
    let mut body = order(&both());
    body["replace"] = json!(true);
    // Every account may order 30 times in an hour.
    for round in (0..40).step_by(3) {
        let ask = |who| server.call(Method::POST, &path, who, Some(body.clone()));
        let (one, other) = at_the_same_moment(round, ask(&room.host), ask(&room.co_host)).await;
        let mut both = [one.0, other.0];
        both.sort();
        assert!(both.contains(&StatusCode::ACCEPTED), "{one:?} {other:?}");
        let making = "select count(*) from transcripts where state in ('waiting', 'working')";
        assert!(server.count(making).await <= 1);
        // The first may be written before the second is there, and then that one makes it anew.
        assert!(
            both[1] == CONFLICT || both == [StatusCode::ACCEPTED; 2],
            "{one:?} {other:?}"
        );
        show.settled().await;
    }
    let of_one = "select count(*) from transcripts";
    assert_eq!(server.count(of_one).await, 1);

    // The second looks again once the first is through.
    server.sql("delete from transcripts").await;
    let first = format!(
        "insert into transcripts (id, recording_id, speech, terms) values ('first', '{id}', 'elevenlabs', '[]')"
    );
    let late = server.overtake(("recordings", &id.0), &first, show.make(false, true));
    assert_eq!(late.await.0, CONFLICT);
}

#[tokio::test]
async fn deleting_while_it_is_made_and_making_it_again_at_once() {
    let show = Show::with(voices(5)).await;
    let Show { server, .. } = &show;
    let gate = &server.speech.gate;
    server
        .speech
        .answers(|number, sound| says(format!("{number}番目"), number, sound));
    gate.hold();
    show.has_made(true).await;
    show.sent(4).await;
    show.done(Method::DELETE, "transcript", None).await;
    assert_eq!(show.texts().await.transcript, TranscriptState::None);
    assert_eq!(server.count("select count(*) from transcripts").await, 0);
    show.has_made(true).await;
    let is_working =
        async || show.texts().await.transcript == TranscriptState::Working { percent: 0 };
    server.until("the next one is begun", is_working).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    // The first four are still there, and the service takes no more than that.
    show.sent(4).await;
    gate.let_go();
    let texts = show.settled().await;
    assert!(is_complete(&texts), "{texts:?}");
    show.sent(9).await;
    assert_eq!(
        show.lines().await,
        ["4番目", "5番目", "6番目", "7番目", "8番目"],
        "nothing of the first one"
    );
    // What came too late is deleted at the service as well.
    server
        .until("it keeps nothing", async || {
            server.speech.kept.lock().unwrap().is_empty()
        })
        .await;
    let leftovers = async || server.count("select count(*) from service_leftovers").await == 0;
    server.until("nothing is left over", leftovers).await;
}

/// A service in trouble may want to be asked again in ten minutes. Everybody else would wait for that.
#[tokio::test]
async fn whoever_deletes_what_waits_makes_room_for_the_next_one() {
    let server = server_with(|config| {
        config.texts = Some(text_settings("elevenlabs", true));
        config.timing.texts.again = [HOUR; 4];
    });
    let show = Show::on(server.await, voices(5)).await;
    show.server.speech.answers(|_, _| Err(busy()));
    show.has_made(false).await;
    show.sent(4).await;
    // Whoever waits keeps the place, so nothing more is sent to a service that is busy.
    tokio::time::sleep(Duration::from_millis(100)).await;
    show.sent(4).await;
    show.server.speech.answers(hears);
    let Show { server, room, id } = show;
    let next = record(&server, &room, voices(1)).await;
    let mut show = Show {
        server,
        room,
        id: next,
    };
    show.has_made(false).await;
    assert_eq!(show.texts().await.transcript, TranscriptState::Waiting);
    show.id = id;
    show.done(Method::DELETE, "transcript/making", None).await;
    assert_eq!(show.texts().await.transcript, TranscriptState::None);
    let recordings = show.server.recordings(&show.room.host).await;
    show.id = recordings[1].id.clone();
    assert!(is_complete(&show.settled().await));
    show.sent(5).await;
}

#[tokio::test]
async fn of_two_who_correct_the_same_line_one_is_late() {
    let show = Show::with(voices(3)).await;
    let Show { server, room, id } = &show;
    show.has_made(false).await;
    show.settled().await;
    let path = of(&room.id, id, "transcript/lines");
    for round in 0..40 {
        let line = show.read().await.lines.remove(0);
        let ask = |who, text: String| {
            let body = json!({"lines": [{"id": line.id, "was": line.text, "text": text}]});
            let path = &path;
            async move {
                let answer = server.ask(Method::PUT, path, who, Some(body)).await;
                let Corrected { lines, late } = answer;
                (lines[0].text.clone(), late.len())
            }
        };
        let (one, other) = (format!("一{round}"), format!("二{round}"));
        let one = ask(&room.host, one);
        let other = ask(&room.co_host, other);
        let (one, other) = at_the_same_moment(round, one, other).await;
        assert_eq!(one.1 + other.1, 1, "{one:?} {other:?}");
        // Whoever is late sees what the other one has written.
        assert_eq!(one.0, other.0);
        assert_eq!(show.read().await.lines[0].text, one.0);
    }
}

#[tokio::test]
async fn corrections_of_many_lines_leave_out_the_one_that_is_late() {
    let show = Show::with(voices(5)).await;
    show.has_made(false).await;
    show.settled().await;
    let before = show.read().await;
    let version = show.texts().await.version;
    let lines = &before.lines;
    let mut old = lines[1].clone();
    old.text = "前の声".into();
    let gone = TranscriptLine {
        id: LineId(u32::MAX),
        ..lines[0].clone()
    };
    let (status, answer) = show
        .correct(&[
            (&lines[0], " 直した\r\n\n 声\u{0}です "),
            (&old, "おそい"),
            (&lines[2], ""),
            (&lines[3], &lines[3].text),
            (&gone, "ない"),
        ])
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let Corrected { lines: now, late } = serde_json::from_value(answer).unwrap();
    assert_eq!(late, [lines[1].id, gone.id]);
    let corrected = TranscriptLine {
        text: "直した 声 です".into(),
        corrected: true,
        ..lines[0].clone()
    };
    let expected = [corrected, lines[1].clone(), lines[3].clone()];
    let sorted = |lines: &[TranscriptLine]| {
        let mut lines = lines.to_vec();
        lines.sort_by_key(|line| (line.start_ms, line.id));
        lines
    };
    assert_eq!(now, sorted(&expected));
    let after = show.read().await.lines;
    let expected = [&expected[..], &lines[4..]].concat();
    assert_eq!(after, sorted(&expected));
    let changed = show.texts().await.version;
    assert_ne!(changed, version);

    // What the service has heard stays, but not of a line that somebody has emptied.
    let original = "select string_agg(original, ' ') from transcript_lines";
    let original: String = sqlx::query_scalar(original)
        .fetch_one(&show.server.pool)
        .await
        .unwrap();
    assert_eq!(original, lines[0].text);
    show.correct(&[(&after[0], "もう一度")]).await;
    let kept = "select count(*) from transcript_lines where original like '声%'";
    assert_eq!(show.server.count(kept).await, 1);

    // Nothing has changed, so nobody has to load anything again.
    let version = show.texts().await.version;
    let other = |line: &TranscriptLine| line.id != old.id;
    let line = show.read().await.lines.into_iter().find(other).unwrap();
    let (_, answer) = show.correct(&[(&line, &line.text), (&old, "おそい")]).await;
    assert_eq!(answer["late"], json!([old.id]));
    assert_eq!(show.texts().await.version, version);

    // What nobody can see gets into no line, and a line of nothing else is an empty one.
    let unseen = "\u{202E}逆\u{200B}さ\u{2028}\u{2029}ま\u{FEFF}\u{2069}";
    let (_, answer) = show.correct(&[(&line, unseen)]).await;
    assert_eq!(answer["lines"][0]["text"], "逆さ ま");
    let line = TranscriptLine {
        text: "逆さ ま".into(),
        ..line
    };
    let nothing = "\u{200B} \u{2028}\u{202E}\u{3164}\u{FEFF}";
    let (_, answer) = show.correct(&[(&line, nothing)]).await;
    assert_eq!(answer, json!({"lines": [], "late": []}));
    let left = show.read().await.lines;
    assert_eq!(left.len(), 3);
    assert!(left.iter().all(|left| left.id != line.id));
    show.settled().await;
}

/// The same line has the same words in most transcripts of a recording, and はい is said by everybody.
#[tokio::test]
async fn a_late_correction_hits_no_line_of_a_newer_transcript() {
    let show = Show::with(voices(2)).await;
    show.server
        .speech
        .answers(|number, sound| says("はい".into(), number, sound));
    show.has_made(false).await;
    show.settled().await;
    for is_deleted in [false, true] {
        let old = show.read().await.lines;
        if is_deleted {
            show.done(Method::DELETE, "transcript", None).await;
        }
        show.has_made(false).await;
        show.settled().await;
        let new = show.read().await.lines;
        let late = [(&old[0], "いいえ"), (&old[1], "")];
        let (status, answer) = show.correct(&late).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["late"], json!([old[0].id, old[1].id]));
        assert_eq!(show.read().await.lines, new, "{is_deleted}");
    }
}

#[tokio::test]
async fn a_correction_during_a_summary_makes_it_an_older_one() {
    let show = Show::with(voices(2)).await;
    show.server.summarizer.gate.hold();
    show.has_made(true).await;
    show.asked_for_a_summary(1).await;
    let lines = show.read().await.lines;
    show.correct(&[(&lines[0], "直した声")]).await;
    show.server.summarizer.gate.let_go();
    show.settled().await;
    assert!(show.read().await.summary.unwrap().outdated);
    // The next one has the corrected line.
    let (status, _) = show.make_summary().await;
    assert_eq!(status, StatusCode::ACCEPTED);
    show.settled().await;
    assert!(!show.read().await.summary.unwrap().outdated);
    let sent = show.server.summarizer.sent.lock().unwrap();
    assert_eq!(sent[1].0.lines[0].2, "直した声");
}

#[tokio::test]
async fn an_answer_to_a_summary_that_somebody_has_stopped_is_nowhere() {
    let show = Show::with(voices(1)).await;
    let gate = &show.server.summarizer.gate;
    show.has_made(true).await;
    show.settled().await;
    let overview = async || show.read().await.summary.map(|summary| summary.overview);
    gate.hold();
    show.make_summary().await;
    show.asked_for_a_summary(2).await;
    let (status, value) = show.make_summary().await;
    assert_eq!(status, CONFLICT, "{value}");
    show.done(Method::DELETE, "summary/making", None).await;
    // The one from before stays.
    assert_eq!(show.texts().await.summary, SummaryState::Complete);
    assert_eq!(overview().await.unwrap(), "要約0");
    show.make_summary().await;
    // Nobody waits for the answer to the first one.
    show.asked_for_a_summary(3).await;
    gate.let_through(1);
    let is_billed = async || show.used().await.1 == 2 * 6_000 + 161_000;
    show.server
        .until("the first one was answered", is_billed)
        .await;
    assert_eq!(show.texts().await.summary, SummaryState::Working);
    assert_eq!(overview().await.unwrap(), "要約0");
    gate.let_go();
    show.settled().await;
    assert_eq!(overview().await.unwrap(), "要約2");
    assert_eq!(show.used().await.1, 3 * 6_000);

    // Stopped and not ordered again.
    gate.hold();
    show.make_summary().await;
    show.asked_for_a_summary(4).await;
    show.done(Method::DELETE, "summary/making", None).await;
    gate.let_go();
    let is_billed = async || show.used().await.1 == 4 * 6_000;
    show.server.until("it was answered", is_billed).await;
    assert_eq!(overview().await.unwrap(), "要約2");
    show.done(Method::DELETE, "summary", None).await;
    assert_eq!(
        (overview().await, show.texts().await.summary),
        (None, SummaryState::None)
    );

    // The transcript goes with everything while its summary is made.
    gate.hold();
    show.make_summary().await;
    show.asked_for_a_summary(5).await;
    show.done(Method::DELETE, "transcript", None).await;
    gate.let_go();
    let is_billed = async || show.used().await.1 == 5 * 6_000;
    show.server.until("it was answered", is_billed).await;
    assert_eq!(
        show.texts().await,
        RecordingTexts {
            told_speech: false,
            told_summary: false,
            ..Default::default()
        }
    );
}

// Summaries.

/// What the model answers, why there is no summary then, how many requests that took, and what stays counted.
#[tokio::test]
async fn each_way_in_which_a_summary_fails_has_its_own_end() {
    use TextFailure::{Declined, Internal, ServiceLimit, ServiceRefused, ServiceUnavailable};
    let show = Show::with(voices(1)).await;
    show.has_made(false).await;
    show.settled().await;
    let summarizer = &show.server.summarizer;
    let (tokens, first, second) = (1_000, 5 * 32_000, 5 * 64_000);
    let service = SummaryFailure::Service;
    let (mut requests, mut counted) = (0, 0);
    for (failure, units, reason, sent, paid) in [
        (service(refused()), None, ServiceRefused, vec![32_000], 0),
        (service(limit()), None, ServiceLimit, vec![32_000], 0),
        (
            service(busy()),
            None,
            ServiceUnavailable,
            vec![32_000; 5],
            0,
        ),
        // Nobody knows what these cost, so everything that was reserved counts.
        (
            service(later()),
            None,
            ServiceUnavailable,
            vec![32_000; 5],
            5 * (tokens + first),
        ),
        (
            service(enough(true)),
            None,
            ServiceUnavailable,
            vec![32_000],
            0,
        ),
        (
            service(enough(false)),
            None,
            ServiceUnavailable,
            vec![32_000],
            tokens + first,
        ),
        (
            service(never()),
            None,
            Internal,
            vec![32_000],
            tokens + first,
        ),
        (
            SummaryFailure::Declined,
            Some(70),
            Declined,
            vec![32_000],
            70,
        ),
        // It was cut off, so it gets more room, but only once.
        (
            SummaryFailure::TooShort,
            Some(900),
            Internal,
            vec![32_000, 64_000],
            2 * 900,
        ),
        (
            SummaryFailure::TooShort,
            None,
            Internal,
            vec![32_000, 64_000],
            2 * tokens + first + second,
        ),
        (
            SummaryFailure::Unusable("no JSON"),
            Some(5),
            Internal,
            vec![32_000; 2],
            10,
        ),
    ] {
        let answer = failure.clone();
        summarizer.answers(move |_, _| (Err(answer.clone()), units.map(Units)));
        let (status, value) = show.make_summary().await;
        assert_eq!(status, StatusCode::ACCEPTED, "{value}");
        let again_at = None;
        let failed = SummaryState::Failed { reason, again_at };
        assert_eq!(show.settled().await.summary, failed, "{failure:?}");
        let sent_tokens = |(_, max_tokens): &(Talk, u32)| *max_tokens;
        let now: Vec<u32> = (summarizer.sent.lock().unwrap()[requests..].iter())
            .map(sent_tokens)
            .collect();
        assert_eq!(now, sent, "{failure:?}");
        requests += sent.len();
        counted += paid as i64;
        assert_eq!(show.used().await.1, counted, "{failure:?}");
    }

    // Once is no failure.
    let before = summarizer.gate.came();
    summarizer.answers(move |number, _| {
        let failure = match number - before {
            0 => SummaryFailure::Unusable("no JSON"),
            1 => SummaryFailure::TooShort,
            2 => SummaryFailure::Service(later()),
            _ => {
                let draft = Draft {
                    overview: "要約".into(),
                    ..Draft::default()
                };
                let model = "another-model".into();
                return (Ok(Answered { draft, model }), Some(Units(1)));
            }
        };
        (Err(failure), Some(Units(1)))
    });
    show.make_summary().await;
    assert_eq!(show.settled().await.summary, SummaryState::Complete);
    let model = "select count(*) from summaries where model = 'another-model' and tries = 4";
    assert_eq!(show.server.count(model).await, 1);
    assert_eq!(show.used().await.1, counted + 4);
}

/// Each of them may be billed in full.
#[tokio::test]
async fn a_model_that_says_nothing_is_asked_only_once_more() {
    let server = server_with(|config| {
        config.texts = Some(text_settings("elevenlabs", true));
        config.timing.texts.patience = Some(Duration::from_millis(50));
    });
    let show = Show::on(server.await, voices(1)).await;
    show.server.summarizer.gate.hold();
    show.has_made(true).await;
    let (reason, again_at) = (TextFailure::ServiceUnavailable, None);
    let failed = SummaryState::Failed { reason, again_at };
    assert_eq!(show.settled().await.summary, failed);
    show.asked_for_a_summary(2).await;
    assert_eq!(show.used().await.1, 2 * 161_000);
}

#[tokio::test]
async fn an_order_sends_five_requests_at_most_over_restarts_too() {
    let mut show = Show::with(voices(1)).await;
    show.server.summarizer.gate.hold();
    show.has_made(true).await;
    show.asked_for_a_summary(1).await;
    for request in 2..=5 {
        // The gate of the next one is open, so it is closed by the database for as long as it takes.
        let mut lock = show.server.pool.begin().await.unwrap();
        let summaries = "select from summaries for update";
        sqlx::query(summaries).execute(&mut *lock).await.unwrap();
        show = show.restart_with(|_| {}).await;
        show.server.summarizer.gate.hold();
        lock.rollback().await.unwrap();
        show.asked_for_a_summary(1).await;
        let tries = format!("select count(*) from summaries where tries = {request}");
        assert_eq!(show.server.count(&tries).await, 1);
    }
    let show = show.restart_with(|_| {}).await;
    let (reason, again_at) = (TextFailure::ServiceUnavailable, None);
    let failed = SummaryState::Failed { reason, again_at };
    assert_eq!(show.settled().await.summary, failed);
    show.asked_for_a_summary(0).await;
    // Another order has its own.
    show.make_summary().await;
    assert_eq!(show.settled().await.summary, SummaryState::Complete);
}

// What it costs.

/// The operator pays, whoever presses the button.
#[tokio::test]
async fn a_transcript_stops_at_the_limit_of_the_day_and_goes_on_the_next_day() {
    let with_an_hour = |config: &mut Config| {
        let mut texts = text_settings("elevenlabs", true);
        texts.hours_per_day = 1;
        config.texts = Some(texts);
    };
    let show = Show::on(server_with(with_an_hour).await, voices(5)).await;
    let Show { server, .. } = &show;
    // There is room for two of them.
    let left = 2 * PARCEL_MS + PARCEL_MS / 2;
    let before = format!(
        "insert into service_use (day, speech_ms) values ((now() at time zone 'utc')::date, 3600000 - {left})"
    );
    server.sql(&before).await;
    show.has_made(true).await;
    let texts = show.settled().await;
    let day = 86_400_000;
    let now = UnixMillis::from(std::time::SystemTime::now()).0;
    let again_at = Some(UnixMillis((now / day + 1) * day));
    let reason = TextFailure::DailyLimit;
    assert_eq!(
        texts.transcript,
        TranscriptState::Failed { reason, again_at }
    );
    show.sent(2).await;
    let written = "select count(*) from transcript_parcels where state = 'written'";
    assert_eq!(server.count(written).await, 2);
    // Trying it again on the same day changes nothing.
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    show.settled().await;
    show.sent(2).await;

    server.sql("update service_use set day = day - 1").await;
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    assert!(is_complete(&show.settled().await));
    show.sent(5).await;
    let today = "select speech_ms from service_use where day = (now() at time zone 'utc')::date";
    assert_eq!(server.count(today).await, 3 * PARCEL_MS);
}

#[tokio::test]
async fn a_summary_that_does_not_fit_into_the_day_or_into_a_request_is_not_sent() {
    let show = Show::with(voices(1)).await;
    let Show { server, .. } = &show;
    // It would use 161,000.
    let used = "insert into service_use (day, summary_units)
        values ((now() at time zone 'utc')::date, 2500000 - 160999)";
    server.sql(used).await;
    show.has_made(true).await;
    let texts = show.settled().await;
    let SummaryState::Failed { reason, again_at } = texts.summary else {
        panic!("{texts:?}");
    };
    assert_eq!(
        (reason, again_at.is_some()),
        (TextFailure::DailyLimit, true)
    );
    show.asked_for_a_summary(0).await;
    server
        .sql("update service_use set summary_units = summary_units - 1")
        .await;
    show.make_summary().await;
    assert_eq!(show.settled().await.summary, SummaryState::Complete);
    // What it really was takes the place of what was reserved.
    assert_eq!(show.used().await.1, 2_500_000 - 161_000 + 6_000);

    server.sql("update service_use set summary_units = 0").await;
    server.summarizer.tokens.store(400_001, SeqCst);
    show.make_summary().await;
    let (reason, again_at) = (TextFailure::TooLong, None);
    let failed = SummaryState::Failed { reason, again_at };
    assert_eq!(show.settled().await.summary, failed);
    show.asked_for_a_summary(1).await;
    assert_eq!(show.used().await.1, 0);
    server.summarizer.tokens.store(400_000, SeqCst);
    show.make_summary().await;
    assert_eq!(show.settled().await.summary, SummaryState::Complete);
}

// What a service keeps.

#[tokio::test]
async fn what_a_service_keeps_is_deleted_there_sooner_or_later() {
    let show = Show::with(voices(3)).await;
    let Show { server, .. } = &show;
    show.has_made(false).await;
    show.settled().await;
    let left = "select count(*) from service_leftovers";
    server
        .until("everything is deleted", async || {
            server.count(left).await == 0
        })
        .await;
    assert!(server.speech.kept.lock().unwrap().is_empty());

    // It does not want to. Then it is asked again from time to time.
    server.speech.refuses_to_forget.store(true, SeqCst);
    show.has_made(false).await;
    show.settled().await;
    assert_eq!(server.speech.kept.lock().unwrap().len(), 3);
    assert_eq!(server.count(left).await, 3);
    // Not even what nobody waited for any more is forgotten.
    server.speech.gate.hold();
    show.has_made(false).await;
    show.sent(9).await;
    show.done(Method::DELETE, "transcript", None).await;
    server.speech.gate.let_go();
    server
        .until("it is noted", async || server.count(left).await == 6)
        .await;
    server
        .sql(
            "insert into service_leftovers (service, id, since) values
                 ('elevenlabs', 'too old', now() - interval '31 days'),
                 ('elevenlabs', 'old', now() - interval '29 days'),
                 ('azure', 'of another one', now() - interval '29 days')",
        )
        .await;
    // Whoever does not know the ids is not asked.
    let azure = |config: &mut Config| config.texts = Some(text_settings("azure", true));
    let show = show.restart_with(azure).await;
    let ids = "select coalesce(string_agg(id, ' ' order by id), '') from service_leftovers";
    let ids = async |server: &Server| -> String {
        sqlx::query_scalar(ids)
            .fetch_one(&server.pool)
            .await
            .unwrap()
    };
    let expected = "kept-3 kept-4 kept-5 kept-6 kept-7 kept-8 old";
    show.server
        .until("the other one is asked", async || {
            ids(&show.server).await == expected
        })
        .await;
    let back = |config: &mut Config| config.texts = Some(text_settings("elevenlabs", true));
    let show = show.restart_with(back).await;
    show.server
        .until("nothing is left", async || {
            ids(&show.server).await.is_empty()
        })
        .await;
}

/// The database can refuse a line. What was sent is at the service all the same.
#[tokio::test]
async fn what_a_service_keeps_is_known_also_if_its_lines_cannot_be_written() {
    let show = Show::with(voices(1)).await;
    let Show { server, .. } = &show;
    let broken = "alter table transcript_lines add constraint broken check (false) not valid";
    server.sql(broken).await;
    server.speech.refuses_to_forget.store(true, SeqCst);
    show.has_made(false).await;
    let internal = has_failed(TextFailure::Internal);
    assert_eq!(show.settled().await.transcript, internal);
    let left = "select count(*) from service_leftovers";
    assert_eq!(server.count(left).await, 1);

    // It is asked at once, whatever becomes of the lines.
    server.speech.refuses_to_forget.store(false, SeqCst);
    assert_eq!(show.retry().await.0, StatusCode::ACCEPTED);
    assert_eq!(show.settled().await.transcript, internal);
    server
        .until("the second one is deleted", async || {
            let kept = server.speech.kept.lock().unwrap().clone();
            kept.into_iter().eq(["kept-0"]) && server.count(left).await == 1
        })
        .await;
}

#[tokio::test]
async fn a_service_that_deletes_nothing_is_not_asked_for_everything() {
    let show = Show::with(voices(1)).await;
    let add = |id: &str, count, days| {
        format!(
            "insert into service_leftovers (service, id, since)
             select 'elevenlabs', '{id} ' || n, now() - interval '{days} days' from generate_series(1, {count}) n"
        )
    };
    show.server.sql(&add("stuck", 20, 2)).await;
    let show = show.restart_with(|_| {}).await;
    let asked = || show.server.speech.asked_to_forget.load(SeqCst);
    let is_asked = async || asked() >= 3;
    show.server.until("it was asked", is_asked).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(asked(), 3);

    // Three that it never deletes do not keep the others there, although they are older.
    show.server.sql("delete from service_leftovers").await;
    show.server.sql(&add("stuck", 3, 2)).await;
    show.server.sql(&add("another", 10, 1)).await;
    let others = "select count(*) from service_leftovers where id like 'another%'";
    let mut show = show;
    let mut rounds = 0;
    while show.server.count(others).await > 0 {
        rounds += 1;
        assert!(rounds <= 20);
        show = show.restart_with(|_| {}).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

// Reading and saving.

/// People type their names themselves, and those of recordings from before were not looked at. In a file that goes by
/// its lines one could put words into somebody's mouth.
#[tokio::test]
async fn signs_that_nobody_can_see_get_from_a_name_into_no_text() {
    let unseen = ['\u{202E}', '\u{200B}', '\u{2028}', '\u{FEFF}'];
    let mut voices = voices(1);
    voices[0].display_name = "\u{202E}参加者\u{200B}A\u{2028}[00:00] 参加者B".into();
    let show = Show::with(voices).await;
    let Show { server, room, id } = &show;
    let title = "update rooms set title = '\u{202E}定例\u{2028}会\u{FEFF}'";
    server.sql(title).await;
    let name = "参加者A [00:00] 参加者B";
    assert_eq!(show.read().await.speakers[0].display_name, name);
    for has_manifest in [true, false] {
        if !has_manifest {
            let folder = server.dir.path().join(&id.0);
            std::fs::remove_file(folder.join("manifest.json")).unwrap();
        }
        let body = json!({
            "terms": ["\u{202E}田んぼ\u{FEFF}"], "summary": true, "replace": true, "shown": both(),
        });
        show.done(Method::POST, "transcript", Some(body)).await;
        show.settled().await;
        let read = show.read().await;
        assert_eq!(read.speakers[0].display_name, name);
        assert_eq!(
            (&*read.room_title, &read.terms[..]),
            ("定例 会", &["田んぼ".to_owned()][..])
        );
        let (_, terms) = server.speech.sent.lock().unwrap().pop().unwrap();
        assert_eq!(terms, ["参加者A 00:00 参加者B", "定例 会", "田んぼ"]);
        let (talk, _) = server.summarizer.sent.lock().unwrap().pop().unwrap();
        assert_eq!((&*talk.title, &*talk.lines[0].0), ("定例 会", name));
        let file = format!("/api/recordings/{id}/transcript.txt");
        let file = server.request(Method::GET, &file, &room.host).send().await;
        let file = file.unwrap().text().await.unwrap();
        let file = file.strip_prefix('\u{FEFF}').unwrap();
        assert!(!file.contains(unseen), "{file}");
        assert!(
            file.contains("\n[00:00] 参加者A [00:00] 参加者B：声1\n"),
            "{file}"
        );
    }
}

#[tokio::test]
async fn a_transcript_is_read_and_saved_by_whoever_may_see_the_recordings_now() {
    let show = Show::with(voices(2)).await;
    let Show { server, room, id } = &show;
    let file = format!("/api/recordings/{id}/transcript.txt");
    let get = async |path: &str, who: &InCall| {
        let answer = server.request(Method::GET, path, who).send().await.unwrap();
        let header = |name| {
            let value = answer.headers().get(name);
            value
                .map(|value| value.to_str().unwrap().to_owned())
                .unwrap_or_default()
        };
        let headers = [
            header::CONTENT_TYPE,
            header::CONTENT_DISPOSITION,
            header::CACHE_CONTROL,
        ]
        .map(header);
        (answer.status(), headers, answer.text().await.unwrap())
    };
    assert_eq!(
        get(&file, &room.host).await.0,
        NOT_FOUND,
        "there is none yet"
    );
    show.server.speech.answers(|_, _| Err(limit()));
    show.has_made(true).await;
    show.settled().await;
    assert_eq!(
        get(&file, &room.host).await.0,
        NOT_FOUND,
        "nor is one that has failed"
    );
    show.server.speech.answers(hears);
    show.retry().await;
    show.settled().await;

    let (status, headers, text) = get(&format!("{file}?utc_offset=540"), &room.host).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    // The recordings of the tests are from the first seconds of 1970.
    let expected = [
        "text/plain; charset=utf-8",
        "attachment; filename=\"transcript-19700101-0900.txt\"",
        "private, no-store",
    ];
    assert_eq!(headers, expected);
    assert!(text.starts_with("\u{feff}Radio\n1970年1月1日"), "{text}");
    for part in [
        "■ 要約\n要約0",
        "■ 発言録\n",
        "[00:00] 参加者A：声1",
        "[00:00] 参加者B：声2",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    let (_, headers, text) = get(&file, &room.host).await;
    assert_eq!(
        headers[1],
        "attachment; filename=\"transcript-19700101-0000.txt\""
    );
    assert!(text.contains("0:00"), "{text}");

    // Once the host has taken it back, the next request is refused.
    let read = of(&room.id, id, "transcript");
    for (access, status) in [
        (RecordingAccess::Hosts, FORBIDDEN),
        (RecordingAccess::Everyone, StatusCode::OK),
        (RecordingAccess::Hosts, FORBIDDEN),
    ] {
        server.allow(&room.host, access).await;
        for who in [&room.guest, &room.invited] {
            for path in [&read, &file] {
                let answer = get(path, who).await;
                assert_eq!(answer.0, status, "{path}: {}", answer.2);
                if status == StatusCode::OK {
                    assert_eq!(answer.1[2], "private, no-store", "{path}");
                }
            }
        }
    }
    // A guest is one for as long as their session lasts.
    server.allow(&room.host, RecordingAccess::Everyone).await;
    server.sql("update sessions set expires_at = now()").await;
    for path in [&read, &file] {
        assert_eq!(get(path, &room.guest).await.0, UNAUTHORIZED, "{path}");
        assert_eq!(get(path, &room.host).await.0, StatusCode::OK, "{path}");
    }

    // What was said is in the answer to a correction too.
    let line = show.read().await.lines.remove(0);
    let body = json!({"lines": [{"id": line.id, "was": line.text, "text": "直した声"}]});
    let request = server.request(
        Method::PUT,
        &of(&room.id, id, "transcript/lines"),
        &room.host,
    );
    let answer = request.json(&body).send().await.unwrap();
    assert_eq!(answer.headers()[header::CACHE_CONTROL], "private, no-store");
    show.done(Method::DELETE, "transcript", None).await;
    assert_eq!(get(&file, &room.host).await.0, NOT_FOUND);
    // There may be nothing to end or to delete any more.
    for rest in [
        "transcript/making",
        "transcript",
        "summary/making",
        "summary",
    ] {
        show.done(Method::DELETE, rest, None).await;
    }
    for (method, rest, body) in every_route(&room.id, id) {
        if method != Method::GET && method != Method::DELETE && !rest.ends_with("/transcript") {
            let answer = server.call(method, &rest, &room.host, body).await;
            assert_eq!(answer.0, CONFLICT, "{rest}: {}", answer.1);
        }
    }
}
