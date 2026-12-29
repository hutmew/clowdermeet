//! The services that people set on a page: whose count for a meeting, how the server keeps the keys, who may do what, and
//! what happens when something changes while there is work.
//!
//! The clients are the real ones, and the services only pretend: `Addresses` leads all five to 127.0.0.1.

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use clowdermeet_protocol::*;
use clowdermeet_server::Config;
use clowdermeet_server::transcripts::{Addresses, SummarySettings};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

mod support;
use support::devices::{PASSWORD, administrator, code, with_password};
use support::fakes::*;
use support::services::{Misbehaviour, PretendServices, VOICES, Wanted};

const OK: StatusCode = StatusCode::OK;
const ACCEPTED: StatusCode = StatusCode::ACCEPTED;
const OWN: &str = "/api/account/text-services";
const OF_SERVER: &str = "/api/text-services";

const INVALID: (u16, &str) = (400, "invalid_request");
const CONFLICT: (u16, &str) = (409, "conflict");
const NOT_FOUND: (u16, &str) = (404, "not_found");
const UNREADABLE: (u16, &str) = (503, "secret_unreadable");

/// A server on which nothing is set, and services that pretend to be all five.
struct Stage {
    server: Server,
    services: PretendServices,
}

impl Stage {
    async fn new() -> Self {
        Self::with(|_| {}).await
    }

    async fn with(change: impl FnOnce(&mut Config)) -> Self {
        let services = PretendServices::start().await;
        let addresses = Addresses::read(|_| Some(services.url.clone())).unwrap();
        let server = server_with(|config| {
            config.addresses = addresses;
            change(config);
        });
        Self {
            server: server.await,
            services,
        }
    }

    /// Everybody has `PASSWORD` from now on, and stays logged in.
    async fn give_passwords(&self) {
        let (with, _) = with_password(&self.server, "password@example.com", "参加者F").await;
        let change = format!(
            "update accounts set password_hash = (select password_hash from accounts where id = '{with}')"
        );
        self.server.sql(&change).await;
    }

    async fn room(&self) -> Room {
        let room = self.server.room().await;
        self.give_passwords_if_needed().await;
        room
    }

    /// Hashing one takes long, so it is done once.
    async fn give_passwords_if_needed(&self) {
        let with = "select count(*) from accounts where password_hash like '$%'";
        if self.server.count(with).await == 0 {
            return self.give_passwords().await;
        }
        let change = "update accounts set password_hash =
            (select password_hash from accounts where password_hash like '$%' limit 1)";
        self.server.sql(change).await;
    }

    async fn administrator(&self) -> Somebody {
        let admin = administrator(&self.server).await;
        self.give_passwords_if_needed().await;
        admin
    }

    /// Saves or removes something. `path` is that of the kind.
    async fn change(
        &self,
        who: impl Into<Caller>,
        path: &str,
        setting: Value,
    ) -> (StatusCode, Value) {
        let body = json!({"setting": setting, "current_password": PASSWORD});
        self.server.call(Method::PUT, path, who, Some(body)).await
    }

    async fn has(&self, who: impl Into<Caller>, path: &str, setting: Value) -> ServiceSettings {
        let (status, value) = self.change(who, path, setting).await;
        assert_eq!(status, OK, "{path}: {value}");
        serde_json::from_value(value).unwrap()
    }

    /// The host sets both kinds.
    async fn has_own(&self, who: &Somebody, speech: Value, summary: Value) -> ServiceSettings {
        self.has(who, &format!("{OWN}/speech"), speech).await;
        self.has(who, &format!("{OWN}/summary"), summary).await
    }

    async fn seen(&self, who: impl Into<Caller>, path: &str) -> ServiceSettings {
        self.server.ask(Method::GET, path, who, None).await
    }

    /// The names that somebody hears who opens the link.
    async fn told(&self, room: &Room) -> Option<String> {
        let path = format!("/api/invites/{}", room.invite.0);
        let info: InviteInfo = self.server.ask(Method::GET, &path, (), None).await;
        info.text_services.map(names)
    }

    async fn record(&self, room: &Room) -> Recorded<'_> {
        self.record_voices(room, 1).await
    }

    /// So many people who speak at the same time, for a second each.
    async fn record_voices(&self, room: &Room, count: usize) -> Recorded<'_> {
        let people = room.everybody();
        let voices = people.iter().zip(&VOICES).take(count);
        *self.server.audio.voices.lock().unwrap() = voices
            .map(|(person, voice)| Voice {
                participant_id: person.participant_id.clone(),
                display_name: "Someone".into(),
                samples: voice.speaks(2., &[(0.4, 1.4)]),
            })
            .collect();
        assert_eq!(self.server.put(&room.host, "audio").await.0, OK);
        assert_eq!(self.server.delete(&room.host).await.0, OK);
        let id = self.server.recordings(&room.host).await.pop().unwrap().id;
        Recorded {
            stage: self,
            host: room.host.clone(),
            id,
        }
    }

    async fn asked(&self, wanted: Wanted, count: usize) {
        let has_come = async || self.services.keys(wanted).len() >= count;
        self.server.until("the service was asked", has_come).await;
    }
}

/// A recording that is over.
struct Recorded<'a> {
    stage: &'a Stage,
    host: InCall,
    id: RecordingId,
}

impl Recorded<'_> {
    fn path(&self, rest: &str) -> String {
        format!(
            "/api/rooms/{}/recordings/{}/{rest}",
            self.host.room_id, self.id
        )
    }

    async fn ordered_by(&self, who: &InCall) -> (StatusCode, Value) {
        let server = &self.stage.server;
        let path = format!("/api/rooms/{}/recordings", self.host.room_id);
        let list: RecordingList = server.ask(Method::GET, &path, &self.host, None).await;
        let shown = list
            .text_services
            .unwrap_or_else(|| both("ElevenLabs", "Anthropic"));
        let body = json!({"terms": [], "summary": true, "replace": true, "shown": shown});
        server
            .call(Method::POST, &self.path("transcript"), who, Some(body))
            .await
    }

    async fn is_ordered(&self) {
        let (status, value) = self.ordered_by(&self.host).await;
        assert_eq!(status, ACCEPTED, "{value}");
    }

    async fn retried(&self, rest: &str, shown: TextServices) -> (StatusCode, Value) {
        let body = Some(json!({ "shown": shown }));
        let path = self.path(rest);
        let server = &self.stage.server;
        server.call(Method::POST, &path, &self.host, body).await
    }

    async fn texts(&self) -> RecordingTexts {
        let recordings = self.stage.server.recordings(&self.host).await;
        let this = recordings.into_iter().find(|one| one.id == self.id);
        this.unwrap().texts
    }

    /// Waits until nothing is being made any more.
    async fn settled(&self) -> RecordingTexts {
        let is_over = async || {
            let RecordingTexts {
                transcript,
                summary,
                ..
            } = self.texts().await;
            let is_made = match transcript {
                TranscriptState::Waiting | TranscriptState::Working { .. } => true,
                TranscriptState::Complete { making, .. } => making.is_some(),
                _ => false,
            };
            !is_made && summary != SummaryState::Working
        };
        self.stage.server.until("it is settled", is_over).await;
        self.texts().await
    }

    async fn is_complete(&self) {
        let texts = self.settled().await;
        let is_written = matches!(texts.transcript, TranscriptState::Complete { .. });
        assert!(
            is_written && texts.summary == SummaryState::Complete,
            "{texts:?}"
        );
    }

    async fn has_failed(&self, reason: TextFailure) {
        let failed = TranscriptState::Failed {
            reason,
            again_at: None,
        };
        assert_eq!(self.settled().await.transcript, failed);
    }
}

fn both(speech: &str, summary: &str) -> TextServices {
    let outside = |name: &str| TextService {
        name: name.to_owned(),
        outside: true,
    };
    TextServices {
        speech: outside(speech),
        summary: Some(outside(summary)),
    }
}

fn names(services: TextServices) -> String {
    let summary = services.summary.map(|service| service.name);
    format!("{} + {}", services.speech.name, summary.unwrap_or_default())
}

/// Every one ends in characters of its own.
fn key(of: &str) -> String {
    format!("letmein-key-for-{of}")
}

fn elevenlabs(of: &str) -> Value {
    json!({"service": "elevenlabs", "resource": null, "key": key(of), "hours_per_day": null})
}

fn azure(of: &str) -> Value {
    json!({"service": "azure", "resource": "my-resource", "key": key(of), "hours_per_day": null})
}

fn summary_by(service: &str, of: &str) -> Value {
    json!({"service": service, "model": null, "key": key(of), "tokens_per_day": null})
}

// Whose setting counts.

/// All four places for each kind, every mix of them.
#[tokio::test]
async fn each_kind_comes_from_the_first_place_that_has_it() {
    let only_summary = || {
        let settings = SummarySettings::alone(|name| {
            let value = match name {
                "SUMMARY_KEY" => "letmein-from-env",
                "SUMMARY_URL" => "http://127.0.0.1:1",
                _ => return None,
            };
            Some(value.to_owned())
        });
        settings.unwrap()
    };
    let mut stage = Stage::new().await;
    let (room, admin) = (stage.room().await, stage.administrator().await);
    let host = room.host.somebody().clone();
    stage
        .has_own(&host, azure("host"), summary_by("google", "host"))
        .await;
    let path = |kind: &str| format!("{OF_SERVER}/{kind}");
    stage
        .has(&admin, &path("speech"), elevenlabs("server"))
        .await;
    stage
        .has(&admin, &path("summary"), summary_by("openai", "server"))
        .await;
    let sql = "create table kept as select * from service_settings";
    stage.server.sql(sql).await;

    for (env_speech, env_summary) in [(false, false), (false, true), (true, false), (true, true)] {
        let change = |config: &mut Config| {
            config.texts = env_speech.then(|| text_settings("azure", env_summary));
            config.summaries = only_summary().filter(|_| env_summary && !env_speech);
        };
        stage.server = stage.server.restart_with(change).await;
        for mix in 0..16 {
            let has = |bit: u32| mix & (1 << bit) != 0;
            let row = |bit, of: &str, kind: &str| {
                format!("({} and account_id is {of} and kind = '{kind}')", has(bit))
            };
            let rows = [
                row(0, "null", "speech"),
                row(1, "null", "summary"),
                row(2, "not null", "speech"),
                row(3, "not null", "summary"),
            ];
            stage.server.sql("delete from service_settings").await;
            let some = rows.join(" or ");
            let some = format!("insert into service_settings select * from kept where {some}");
            stage.server.sql(&some).await;

            let speech = match (env_speech, has(0), has(2)) {
                (true, ..) => Some("Microsoft Azure"),
                (_, true, _) => Some("ElevenLabs"),
                (.., true) => Some("Microsoft Azure"),
                _ => None,
            };
            let summary = match (env_summary, has(1), has(3)) {
                (true, ..) => Some("Anthropic"),
                (_, true, _) => Some("OpenAI"),
                (.., true) => Some("Google"),
                _ => None,
            };
            let expected = match (speech, summary) {
                (Some(speech), Some(summary)) => Some(format!("{speech} + {summary}")),
                // As it has always been: an operator can leave the summaries out.
                (Some(speech), None) if env_speech => Some(format!("{speech} + ")),
                _ => None,
            };
            let what =
                format!("speech in .env: {env_speech}, summary: {env_summary}, saved: {mix:04b}");
            assert_eq!(stage.told(&room).await, expected, "{what}");
            let meeting = stage.server.meeting(&room.host, &room.id).await;
            assert_eq!(meeting.texts, expected.is_some(), "{what}");

            let own = stage.seen(&host, OWN).await;
            assert_eq!(own.ready, expected.is_some(), "{what}");
            let fixed = (own.speech.fixed.is_some(), own.summary.fixed.is_some());
            assert_eq!(
                fixed,
                (env_speech || has(0), env_summary || has(1)),
                "{what}"
            );
            // It stays there, used or not.
            let saved = (own.speech.saved.is_some(), own.summary.saved.is_some());
            assert_eq!(saved, (has(2), has(3)), "{what}");
            let whole = stage.seen(&admin, OF_SERVER).await;
            let fixed = (whole.speech.fixed.is_some(), whole.summary.fixed.is_some());
            assert_eq!(fixed, (env_speech, env_summary), "{what}");
            let saved = (whole.speech.saved.is_some(), whole.summary.saved.is_some());
            assert_eq!(saved, (has(0), has(1)), "{what}");
        }
    }
}

/// The co-host has services too, and they are none of this meeting's business.
#[tokio::test]
async fn a_co_host_presses_and_the_host_s_services_get_it() {
    let stage = Stage::new().await;
    let room = stage.room().await;
    let (host, co_host) = (room.host.somebody(), room.co_host.somebody());
    stage
        .has_own(host, azure("host"), summary_by("google", "host"))
        .await;
    stage
        .has_own(
            co_host,
            elevenlabs("co-host"),
            summary_by("openai", "co-host"),
        )
        .await;
    let expected = Some("Microsoft Azure + Google".to_owned());
    assert_eq!(stage.told(&room).await, expected);
    let recorded = stage.record(&room).await;
    let texts = recorded.texts().await;
    assert!(texts.told_speech && texts.told_summary);
    let (status, value) = recorded.ordered_by(&room.co_host).await;
    assert_eq!(status, ACCEPTED, "{value}");
    recorded.is_complete().await;
    let keys: Vec<String> = stage
        .services
        .asked()
        .iter()
        .map(|asked| asked.key())
        .collect();
    assert_eq!(keys.len(), 3, "the audio, the counting and the summary");
    assert!(keys.iter().all(|used| *used == key("host")), "{keys:?}");
    let resources = "select count(*) from service_use";
    assert_eq!(
        stage.server.count(resources).await,
        0,
        "the server pays for nothing"
    );

    // Whoever is only invited, or a guest, hears the names and has nothing to order.
    for who in [&room.invited, &room.guest] {
        assert_eq!(recorded.ordered_by(who).await.0, StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn two_hosts_use_different_services_at_the_same_time() {
    let stage = Stage::new().await;
    let (first, second) = (stage.room().await, stage.room().await);
    stage
        .has_own(
            first.host.somebody(),
            elevenlabs("first"),
            summary_by("anthropic", "first"),
        )
        .await;
    stage
        .has_own(
            second.host.somebody(),
            azure("second"),
            summary_by("openai", "second"),
        )
        .await;
    assert_eq!(stage.told(&first).await.unwrap(), "ElevenLabs + Anthropic");
    assert_eq!(
        stage.told(&second).await.unwrap(),
        "Microsoft Azure + OpenAI"
    );
    let slow = stage.record(&first).await;
    let quick = stage.record(&second).await;
    let late = Misbehaviour::Late(Duration::from_millis(1500));
    stage.services.misbehave_at(Wanted::Transcript, [late]);
    slow.is_ordered().await;
    stage.asked(Wanted::Transcript, 1).await;
    quick.is_ordered().await;
    // Nobody waits for the service of somebody else.
    quick.is_complete().await;
    let is_working = matches!(
        slow.texts().await.transcript,
        TranscriptState::Working { .. }
    );
    assert!(is_working, "the first one is still being made");
    slow.is_complete().await;
    assert_eq!(stage.services.keys(Wanted::Transcript), [key("first")]);
    assert_eq!(
        stage.services.keys(Wanted::AzureTranscript),
        [key("second")]
    );
    let mut summaries = stage.services.keys(Wanted::Summary);
    summaries.sort();
    assert_eq!(summaries, [key("first"), key("second")]);
    // What the first service keeps is deleted with the same key.
    stage.asked(Wanted::Deleting, 1).await;
    assert_eq!(stage.services.keys(Wanted::Deleting), [key("first")]);
}

#[tokio::test]
async fn without_one_of_the_two_there_are_no_texts() {
    let stage = Stage::new().await;
    let room = stage.room().await;
    let host = room.host.somebody();
    let settings = [
        (format!("{OWN}/speech"), elevenlabs("host")),
        (format!("{OWN}/summary"), summary_by("anthropic", "host")),
    ];
    for (path, setting) in settings {
        let seen = stage.has(host, &path, setting).await;
        assert!(!seen.ready);
        assert_eq!(stage.told(&room).await, None);
        assert_eq!(stage.server.metadata().text_services, None);
        assert!(!stage.server.meeting(host, &room.id).await.texts);
        let recorded = stage.record(&room).await;
        let texts = recorded.texts().await;
        assert_eq!((texts.told_speech, texts.told_summary), (false, false));
        let answer = recorded.ordered_by(&room.host).await;
        assert_eq!(code(&answer), CONFLICT, "{}", answer.1);
        let gone = stage.has(host, &path, Value::Null).await;
        assert!(gone.speech.saved.is_none() && gone.summary.saved.is_none());
    }
    assert_eq!(stage.services.asked().len(), 0);
}

/// Older clients ask the page for logging in, which is about no meeting. They hear of what everybody has.
#[tokio::test]
async fn logging_in_tells_only_what_holds_for_everybody() {
    let stage = Stage::new().await;
    let (room, admin) = (stage.room().await, stage.administrator().await);
    let offers = async || {
        let options: LoginOptions = stage.server.ask(Method::GET, "/api/login", (), None).await;
        options.texts
    };
    stage
        .has_own(
            room.host.somebody(),
            elevenlabs("host"),
            summary_by("google", "host"),
        )
        .await;
    assert!(!offers().await);
    let speech = format!("{OF_SERVER}/speech");
    stage.has(&admin, &speech, elevenlabs("server")).await;
    assert!(!offers().await, "one kind is not enough");
    let summary = format!("{OF_SERVER}/summary");
    stage
        .has(&admin, &summary, summary_by("google", "server"))
        .await;
    assert!(offers().await);
}

// What changes while things run.

/// The names in the call are those of this moment, and a recording was told only what stood there all the time.
#[tokio::test]
async fn people_in_a_call_hear_of_a_change_at_once() {
    let stage = Stage::new().await;
    let server = &stage.server;
    let (room, admin) = (stage.room().await, stage.administrator().await);
    let host = room.host.somebody();
    let hears = async |expected: Option<&str>| {
        let expected = expected.map(str::to_owned);
        let what = format!("the call hears {expected:?}");
        let is_told = async || server.metadata().text_services.map(names) == expected;
        server.until(&what, is_told).await;
        assert_eq!(stage.told(&room).await, expected);
    };
    hears(None).await;
    stage
        .has_own(host, elevenlabs("host"), summary_by("anthropic", "host"))
        .await;
    hears(Some("ElevenLabs + Anthropic")).await;

    // During a recording: whoever leaves before the change has not heard the new name.
    let told = async || {
        let texts = server.recordings(&room.host).await.remove(0).texts;
        (texts.told_speech, texts.told_summary)
    };
    let voices = [&room.host].map(|person| Voice::of(person, 2));
    *server.audio.voices.lock().unwrap() = voices.to_vec();
    let own_summary = format!("{OWN}/summary");
    server.put(&room.host, "audio").await;
    stage
        .has(host, &own_summary, summary_by("openai", "host"))
        .await;
    hears(Some("ElevenLabs + OpenAI")).await;
    server.delete(&room.host).await;
    assert_eq!(told().await, (true, false));
    // Back to the first one while it runs is not enough either, because meanwhile it was another one.
    server.sql("delete from recordings").await;
    server.put(&room.host, "audio").await;
    stage
        .has(host, &own_summary, summary_by("google", "host"))
        .await;
    hears(Some("ElevenLabs + Google")).await;
    stage
        .has(host, &own_summary, summary_by("openai", "host"))
        .await;
    hears(Some("ElevenLabs + OpenAI")).await;
    server.delete(&room.host).await;
    assert_eq!(told().await, (true, false));
    // The next one is told of what is there now.
    server.sql("delete from recordings").await;
    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    assert_eq!(told().await, (true, true));

    // Administrators change it for everybody, and give it back.
    let speech = format!("{OF_SERVER}/speech");
    stage.has(&admin, &speech, azure("server")).await;
    hears(Some("Microsoft Azure + OpenAI")).await;
    assert_eq!(
        told().await,
        (false, true),
        "of another service nobody was told"
    );
    stage.has(&admin, &speech, Value::Null).await;
    hears(Some("ElevenLabs + OpenAI")).await;
    assert_eq!(told().await, (true, true));

    // While the media server is away it waits, and nobody who saves something does.
    server
        .media
        .down
        .store(true, std::sync::atomic::Ordering::SeqCst);
    stage.has(host, &own_summary, Value::Null).await;
    assert_eq!(stage.told(&room).await, None);
    server
        .media
        .down
        .store(false, std::sync::atomic::Ordering::SeqCst);
    hears(None).await;
}

/// Nobody is served twice at a time with the same key, and another host does not wait for that.
#[tokio::test]
async fn a_host_with_own_keys_has_one_recording_made_at_a_time() {
    let stage = Stage::new().await;
    let room = stage.room().await;
    let own = (elevenlabs("host"), summary_by("anthropic", "host"));
    stage.has_own(room.host.somebody(), own.0, own.1).await;
    let (first, second) = (stage.record(&room).await, stage.record(&room).await);
    let late = Misbehaviour::Late(Duration::from_millis(600));
    stage.services.misbehave_at(Wanted::Transcript, [late]);
    first.is_ordered().await;
    stage.asked(Wanted::Transcript, 1).await;
    second.is_ordered().await;
    stage.server.some_rounds().await;
    assert_eq!(second.texts().await.transcript, TranscriptState::Waiting);
    assert_eq!(stage.services.keys(Wanted::Transcript).len(), 1);
    first.is_complete().await;
    second.is_complete().await;
    assert_eq!(stage.services.keys(Wanted::Transcript).len(), 2);
}

/// The setting for the whole server makes one after the other. What has begun with a service ends there, and what waits
/// takes the setting of the moment at which it begins.
#[tokio::test]
async fn work_that_waits_meets_the_setting_of_its_turn() {
    let stage = Stage::new().await;
    let (room, other) = (stage.room().await, stage.room().await);
    let admin = stage.administrator().await;
    let (speech, summary) = (
        format!("{OF_SERVER}/speech"),
        format!("{OF_SERVER}/summary"),
    );
    stage.has(&admin, &speech, elevenlabs("server")).await;
    stage
        .has(&admin, &summary, summary_by("anthropic", "server"))
        .await;
    let late = || Misbehaviour::Late(Duration::from_millis(600));
    let begins = async |count| {
        let recorded = (stage.record(&room).await, stage.record(&other).await);
        stage.services.misbehave_at(Wanted::Transcript, [late()]);
        recorded.0.is_ordered().await;
        stage.asked(Wanted::Transcript, count).await;
        recorded.1.is_ordered().await;
        assert_eq!(
            recorded.1.texts().await.transcript,
            TranscriptState::Waiting
        );
        recorded
    };

    // Another key for the same service: it goes on, with that one.
    let (first, second) = begins(1).await;
    stage.has(&admin, &speech, elevenlabs("server-2")).await;
    first.is_complete().await;
    second.is_complete().await;
    let keys = stage.services.keys(Wanted::Transcript);
    assert_eq!(keys, [key("server"), key("server-2")]);

    // Another service: what was sent is answered and written, and the other one is not sent there.
    let (first, second) = begins(3).await;
    stage.has(&admin, &speech, azure("server")).await;
    second.has_failed(TextFailure::ServiceChanged).await;
    first.is_complete().await;
    assert_eq!(stage.services.keys(Wanted::AzureTranscript).len(), 0);
    let texts = second.texts().await;
    assert!(!texts.told_speech, "nobody was told of the new one");
    // The host can order it there after having read the new name.
    second.is_ordered().await;
    second.is_complete().await;
    assert_eq!(
        stage.services.keys(Wanted::AzureTranscript),
        [key("server")]
    );

    // None at all.
    stage.has(&admin, &speech, elevenlabs("server")).await;
    let (first, second) = begins(4).await;
    stage.has(&admin, &speech, Value::Null).await;
    second.has_failed(TextFailure::NoService).await;
    let texts = first.settled().await;
    assert!(
        matches!(texts.transcript, TranscriptState::Complete { .. }),
        "{texts:?}"
    );
    assert_eq!(stage.services.keys(Wanted::Transcript).len(), 4);
    let answer = second
        .retried("transcript/retry", both("ElevenLabs", "Anthropic"))
        .await;
    assert_eq!(code(&answer), CONFLICT, "{}", answer.1);

    // Each host's own comes back, and what has failed goes on with it.
    stage
        .has(
            other.host.somebody(),
            &format!("{OWN}/speech"),
            elevenlabs("other"),
        )
        .await;
    let answer = second
        .retried("transcript/retry", both("ElevenLabs", "Anthropic"))
        .await;
    assert_eq!(answer.0, ACCEPTED, "{}", answer.1);
    second.is_complete().await;
    let keys = stage.services.keys(Wanted::Transcript);
    assert_eq!(keys.last().unwrap(), &key("other"));
}

/// Everybody in the recording has a request of their own. After the first ones nothing more goes to a service that is not
/// set any more.
#[tokio::test]
async fn work_that_has_begun_sends_nothing_after_the_change() {
    let stage = Stage::new().await;
    let room = stage.room().await;
    let host = room.host.somebody();
    stage
        .has_own(host, elevenlabs("host"), summary_by("anthropic", "host"))
        .await;
    let recorded = stage.record_voices(&room, 4).await;
    // All four are sent at once, and all of them have to come again.
    let busy = Misbehaviour::Status {
        status: 503,
        retry_after: Some(Duration::from_secs(1)),
    };
    let four = std::iter::repeat_n(busy, 4);
    stage.services.misbehave_at(Wanted::Transcript, four);
    recorded.is_ordered().await;
    stage.asked(Wanted::Transcript, 4).await;
    stage
        .has(host, &format!("{OWN}/speech"), azure("host"))
        .await;
    recorded.has_failed(TextFailure::ServiceChanged).await;
    assert_eq!(stage.services.asked().len(), 4);
}

/// Whoever goes on with something that has failed is not asked whose key it is.
#[tokio::test]
async fn a_co_host_goes_on_with_the_services_of_the_host() {
    let stage = Stage::new().await;
    let room = stage.room().await;
    let (host, co_host) = (room.host.somebody(), room.co_host.somebody());
    stage
        .has_own(host, elevenlabs("host"), summary_by("anthropic", "host"))
        .await;
    let own = (azure("co-host"), summary_by("openai", "co-host"));
    stage.has_own(co_host, own.0, own.1).await;
    let recorded = stage.record(&room).await;
    let refused = || Misbehaviour::Status {
        status: 401,
        retry_after: None,
    };
    stage.services.misbehave_at(Wanted::Transcript, [refused()]);
    recorded.is_ordered().await;
    recorded.has_failed(TextFailure::ServiceRefused).await;
    let body = json!({ "shown": both("ElevenLabs", "Anthropic") });
    let presses = async |rest: &str| {
        let path = recorded.path(rest);
        let body = Some(body.clone());
        let answer = stage
            .server
            .call(Method::POST, &path, &room.co_host, body)
            .await;
        assert_eq!(answer.0, ACCEPTED, "{rest}: {}", answer.1);
    };
    // The summary fails too, and a co-host has it made again.
    let counting = [refused()];
    stage
        .services
        .misbehave_at(Wanted::CountingTokens, counting);
    presses("transcript/retry").await;
    let SummaryState::Failed { reason, .. } = recorded.settled().await.summary else {
        panic!("the service has refused it");
    };
    assert_eq!(reason, TextFailure::ServiceRefused);
    presses("summary").await;
    recorded.is_complete().await;
    let keys: Vec<String> = stage.services.asked().iter().map(|one| one.key()).collect();
    let of_host = |used: &String| *used == key("host");
    assert!(!keys.is_empty() && keys.iter().all(of_host), "{keys:?}");
}

/// The operator pays only for what is set for everybody.
#[tokio::test]
async fn only_the_whole_server_has_limits_of_a_day() {
    let stage = Stage::new().await;
    let server = &stage.server;
    let (room, admin) = (stage.room().await, stage.administrator().await);
    let mut speech = elevenlabs("server");
    speech["hours_per_day"] = json!(1);
    let mut summary = summary_by("anthropic", "server");
    summary["tokens_per_day"] = json!(1_000_000);
    let path = |kind: &str| format!("{OF_SERVER}/{kind}");
    stage.has(&admin, &path("speech"), speech).await;
    let seen = stage.has(&admin, &path("summary"), summary).await;
    assert_eq!(seen.speech.saved.unwrap().hours_per_day, Some(1));
    assert_eq!(seen.summary.saved.unwrap().tokens_per_day, Some(1_000_000));
    let used = "insert into service_use (day, speech_ms, summary_units)
        values ((now() at time zone 'utc')::date, 3600000, 999999)";
    server.sql(used).await;

    let recorded = stage.record(&room).await;
    recorded.is_ordered().await;
    let TranscriptState::Failed { reason, again_at } = recorded.settled().await.transcript else {
        panic!("it has to wait for tomorrow");
    };
    assert_eq!(
        (reason, again_at.is_some()),
        (TextFailure::DailyLimit, true)
    );
    // More room for speech, and none for the summary.
    let mut speech = elevenlabs("server");
    speech["key"] = Value::Null;
    stage.has(&admin, &path("speech"), speech).await;
    let shown = || both("ElevenLabs", "Anthropic");
    let answer = recorded.retried("transcript/retry", shown()).await;
    assert_eq!(answer.0, ACCEPTED, "{}", answer.1);
    let texts = recorded.settled().await;
    let SummaryState::Failed { reason, .. } = texts.summary else {
        panic!("{texts:?}");
    };
    assert_eq!(reason, TextFailure::DailyLimit);
    assert_eq!(stage.services.keys(Wanted::Transcript), [key("server")]);
    assert_eq!(stage.services.keys(Wanted::Summary).len(), 0);

    // With the own keys nothing is counted, and nothing that the server has spent stands in the way.
    for kind in ["speech", "summary"] {
        stage.has(&admin, &path(kind), Value::Null).await;
    }
    let now = "select speech_ms + summary_units from service_use";
    let before = server.count(now).await;
    let host = room.host.somebody();
    let texts = recorded.texts().await;
    assert!(!texts.speech_by_host && !texts.summary_by_host);
    stage
        .has_own(host, elevenlabs("host"), summary_by("anthropic", "host"))
        .await;
    // Nobody waits for tomorrow any more.
    let texts = recorded.texts().await;
    assert!(texts.speech_by_host && texts.summary_by_host);
    let SummaryState::Failed { reason, again_at } = texts.summary else {
        panic!("{texts:?}");
    };
    assert_eq!((reason, again_at), (TextFailure::ServiceUnavailable, None));
    recorded.is_ordered().await;
    recorded.is_complete().await;
    assert_eq!(server.count(now).await, before);
    assert_eq!(stage.services.keys(Wanted::Summary), [key("host")]);
}

// Keeping the keys.

/// Everything that is in the database, as text. Bytes are hex digits there.
async fn whole_database(server: &Server) -> String {
    let tables = "select table_name::text from information_schema.tables
        where table_schema = 'public' and table_type = 'BASE TABLE'";
    let tables: Vec<String> = sqlx::query_scalar(tables)
        .fetch_all(&server.pool)
        .await
        .unwrap();
    let mut everything = String::new();
    for table in tables {
        let text = format!("select coalesce(string_agg(t::text, ''), '') from {table} t");
        let text = sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(text));
        everything += &text.fetch_one(&server.pool).await.unwrap();
    }
    everything
}

#[tokio::test]
async fn a_key_is_sealed_in_the_database_and_in_no_answer() {
    let stage = Stage::new().await;
    let server = &stage.server;
    let (room, admin) = (stage.room().await, stage.administrator().await);
    let host = room.host.somebody();
    let mut answers = String::new();
    for (who, path, setting) in [
        (host, format!("{OWN}/speech"), azure("own-speech")),
        (
            host,
            format!("{OWN}/summary"),
            summary_by("google", "own-summary"),
        ),
        (
            &admin,
            format!("{OF_SERVER}/speech"),
            elevenlabs("all-speech"),
        ),
        (
            &admin,
            format!("{OF_SERVER}/summary"),
            summary_by("openai", "all-summary"),
        ),
    ] {
        let (status, value) = stage.change(who, &path, setting).await;
        assert_eq!(status, OK, "{value}");
        answers += &value.to_string();
        let test = server
            .call(Method::POST, &format!("{path}/test"), who, None)
            .await;
        assert_eq!(test.1, json!({"result": "works"}));
        answers += &test.1.to_string();
    }
    let recorded = stage.record(&room).await;
    recorded.is_ordered().await;
    recorded.is_complete().await;
    for (who, path) in [
        (host, OWN),
        (&admin, OF_SERVER),
        (host, "/api/account"),
        (&admin, "/api/accounts"),
        (host, "/api/rooms"),
    ] {
        answers += &server
            .call(Method::GET, path, who, None)
            .await
            .1
            .to_string();
    }
    answers += &server.list(&room.host).await.1.to_string();
    answers += &json!(server.metadata()).to_string();

    let kept = whole_database(server).await;
    let secret = std::fs::read_to_string(server.dir.path().join("keys.secret")).unwrap();
    for of in ["own-speech", "own-summary", "all-speech", "all-summary"] {
        let hex: String = key(of).bytes().map(|byte| format!("{byte:02x}")).collect();
        assert!(!kept.contains(&key(of)) && !kept.contains(&hex), "{of}");
        assert!(!answers.contains(&key(of)), "{of}: {answers}");
    }
    assert!(!kept.contains(secret.trim()) && !answers.contains(secret.trim()));
    // Only their owner sees the last four characters.
    let own = stage.seen(host, OWN).await;
    let ending = |of: &str| Some(Ending(key(of)[key(of).len() - 4..].to_owned()));
    assert_eq!(own.speech.saved.unwrap().ending, ending("own-speech"));
    assert_eq!(own.speech.fixed.unwrap().hours_per_day, None);
    assert_eq!(own.summary.fixed.unwrap().model, None);
    let whole = stage.seen(&admin, OF_SERVER).await;
    assert_eq!(whole.summary.saved.unwrap().ending, ending("all-summary"));
    let of_admin = stage.seen(&admin, OWN).await;
    assert!(of_admin.speech.saved.is_none() && of_admin.summary.saved.is_none());
}

/// Whoever can write into the database gets no key out of it, and sends none somewhere else.
#[tokio::test]
async fn a_row_that_is_moved_does_not_open() {
    let stage = Stage::new().await;
    let server = &stage.server;
    let (room, other) = (stage.room().await, stage.room().await);
    let (owner, thief) = (room.host.somebody(), other.host.somebody());
    stage
        .has_own(owner, azure("owner"), summary_by("google", "owner"))
        .await;
    server
        .sql("create table kept as select * from service_settings")
        .await;
    let to_thief = format!("account_id = '{}'", thief.id());
    for (change, who, of) in [
        (&*to_thief, thief, &other),
        ("resource = 'of-a-thief'", owner, &room),
        ("service = 'elevenlabs', resource = null", owner, &room),
        (
            "sealed = set_byte(sealed, 20, get_byte(sealed, 20) # 1)",
            owner,
            &room,
        ),
        ("sealed = ''", owner, &room),
    ] {
        let change = format!("update service_settings set {change} where kind = 'speech'");
        server.sql(&change).await;
        let theirs = "update service_settings set account_id = (select account_id from service_settings where kind = 'speech')";
        server.sql(theirs).await;
        let seen = stage.seen(who, OWN).await;
        assert_eq!(seen.speech.saved.unwrap().ending, None, "{change}");
        assert!(!seen.ready, "{change}");
        assert_eq!(stage.told(of).await, None, "{change}");
        let test = format!("{OWN}/speech/test");
        let answer = server.call(Method::POST, &test, who, None).await;
        assert_eq!(code(&answer), NOT_FOUND, "{change}");
        server.sql("delete from service_settings").await;
        server
            .sql("insert into service_settings select * from kept")
            .await;
        assert!(stage.seen(owner, OWN).await.ready);
    }
    // Another model costs more, and nobody has allowed that.
    let dearer = "update service_settings set model = 'another-model' where kind = 'summary'";
    server.sql(dearer).await;
    let seen = stage.seen(owner, OWN).await;
    assert_eq!(seen.summary.saved.unwrap().ending, None);
    server
        .sql("update service_settings set model = null where kind = 'summary'")
        .await;
    assert!(stage.seen(owner, OWN).await.ready);
    // For the whole server it would be used by everybody.
    server
        .sql("update service_settings set account_id = null, per_day = 1000000 where kind = 'summary'")
        .await;
    let admin = stage.administrator().await;
    assert_eq!(
        stage
            .seen(&admin, OF_SERVER)
            .await
            .summary
            .saved
            .unwrap()
            .ending,
        None
    );
    assert_eq!(stage.told(&room).await, None);
    // Nor does anybody get more hours or tokens out of it than an administrator has allowed.
    let path = format!("{OF_SERVER}/speech");
    stage.has(&admin, &path, elevenlabs("server")).await;
    let more = "update service_settings set per_day = per_day + 1 where kind = 'speech' and account_id is null";
    server.sql(more).await;
    let seen = stage.seen(&admin, OF_SERVER).await;
    assert_eq!(seen.speech.saved.unwrap().ending, None);
    assert_eq!(stage.services.asked().len(), 0);
}

#[tokio::test]
async fn a_lost_or_changed_secret_asks_for_the_keys_again() {
    let stage = Stage::new().await;
    let server = &stage.server;
    let room = stage.room().await;
    let host = room.host.somebody();
    let file = server.dir.path().join("keys.secret");
    assert!(!file.exists(), "nobody has needed it yet");
    stage
        .has_own(host, elevenlabs("host"), summary_by("anthropic", "host"))
        .await;
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let secret = std::fs::read_to_string(&file).unwrap();
    let recorded = stage.record(&room).await;
    let typed_again = async |keeps: Option<&str>| {
        let mut speech = elevenlabs("again");
        speech["key"] = json!(keeps);
        stage.change(host, &format!("{OWN}/speech"), speech).await
    };

    let another = "0123456789abcdef".repeat(4);
    for (what, content) in [
        ("another one", Some(another)),
        ("something else", Some("no secret".to_owned())),
        ("none", None),
    ] {
        match content {
            Some(content) => std::fs::write(&file, content).unwrap(),
            None => std::fs::remove_file(&file).unwrap(),
        }
        let seen = stage.seen(host, OWN).await;
        assert!(!seen.ready, "{what}");
        // What is set stays in sight, and only the key is missing.
        let (speech, summary) = (seen.speech.saved.unwrap(), seen.summary.saved.unwrap());
        assert_eq!(
            (speech.service, speech.ending),
            (SpeechService::ElevenLabs, None)
        );
        assert_eq!(summary.ending, None, "{what}");
        assert_eq!(stage.told(&room).await, None, "{what}");
        let answer = recorded.ordered_by(&room.host).await;
        assert_eq!(code(&answer), CONFLICT, "{what}: {}", answer.1);
        let answer = typed_again(None).await;
        assert_eq!(code(&answer), INVALID, "{what}: {}", answer.1);
        // Nobody writes over a file that is something else, and typing the key again does not help there.
        if what == "something else" {
            let answer = typed_again(Some(&key("again"))).await;
            assert_eq!(code(&answer), UNREADABLE, "{}", answer.1);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "no secret");
        }
    }
    assert_eq!(stage.services.asked().len(), 0);
    // A new secret is made with the next key. The other one stays closed until it is typed again too.
    let answer = typed_again(Some(&key("again"))).await;
    assert_eq!(answer.0, OK, "{}", answer.1);
    assert_ne!(std::fs::read_to_string(&file).unwrap(), secret);
    let seen = stage.seen(host, OWN).await;
    assert!(seen.speech.saved.unwrap().ending.is_some());
    assert_eq!(seen.summary.saved.unwrap().ending, None);
    assert!(!seen.ready);
    // Whoever finds the old file in a backup has the keys of that time back.
    std::fs::write(&file, &secret).unwrap();
    let seen = stage.seen(host, OWN).await;
    assert!(seen.summary.saved.unwrap().ending.is_some());
    assert_eq!(seen.speech.saved.unwrap().ending, None);
}

/// Otherwise what everybody says goes to the key of a host, while the page of the server still names another one.
#[tokio::test]
async fn a_key_of_the_whole_server_that_does_not_open_is_not_replaced_by_that_of_a_host() {
    let stage = Stage::new().await;
    let (room, admin) = (stage.room().await, stage.administrator().await);
    let host = room.host.somebody();
    stage
        .has_own(host, elevenlabs("host"), summary_by("anthropic", "host"))
        .await;
    let recorded = stage.record(&room).await;
    for (kind, setting) in [
        ("speech", azure("server")),
        ("summary", summary_by("openai", "server")),
    ] {
        let path = format!("{OF_SERVER}/{kind}");
        stage.has(&admin, &path, setting).await;
        assert!(stage.told(&room).await.is_some());
        let closed = "update service_settings set sealed = '' where account_id is null";
        stage.server.sql(closed).await;
        assert_eq!(stage.told(&room).await, None, "{kind}");
        let seen = stage.seen(host, OWN).await;
        assert!(!seen.ready, "{kind}");
        assert!(seen.speech.fixed.is_some() || seen.summary.fixed.is_some());
        let answer = recorded.ordered_by(&room.host).await;
        assert_eq!(code(&answer), CONFLICT, "{kind}: {}", answer.1);
        // An administrator can still give it back to the hosts.
        stage.has(&admin, &path, Value::Null).await;
        let own = Some("ElevenLabs + Anthropic".to_owned());
        assert_eq!(stage.told(&room).await, own, "{kind}");
    }
    assert_eq!(stage.services.asked().len(), 0);
}

/// Somebody saves something else and leaves the key, while an administrator beside them removes or replaces it.
#[tokio::test]
async fn a_key_that_somebody_removes_does_not_come_back() {
    let stage = Stage::new().await;
    let admin = stage.administrator().await;
    let path = format!("{OF_SERVER}/speech");
    let count = "select count(*) from service_settings";
    for (change, left) in [
        ("delete from service_settings", 0),
        ("update service_settings set sealed = ''", 1),
    ] {
        stage.has(&admin, &path, elevenlabs("server")).await;
        let mut keeps = elevenlabs("server");
        keeps["key"] = Value::Null;
        keeps["hours_per_day"] = json!(2);
        // The login is looked at first, and by then the key has been read.
        let login = ("accounts", &*admin.id().0);
        let saving = stage.change(&admin, &path, keeps);
        let answer = stage.server.overtake(login, change, saving).await;
        assert_eq!(code(&answer), INVALID, "{change}: {}", answer.1);
        assert_eq!(stage.server.count(count).await, left, "{change}");
        let hours = "select count(*) from service_settings where per_day = 2";
        assert_eq!(stage.server.count(hours).await, 0, "{change}");
    }
}

/// What a service keeps can be deleted only with the key that it was made with. With another one it says that there is
/// nothing, and that would look as if it were deleted.
#[tokio::test]
async fn what_a_service_keeps_is_deleted_with_the_key_that_it_was_made_with() {
    let mut stage = Stage::new().await;
    let room = stage.room().await;
    let host = room.host.somebody().clone();
    stage
        .has_own(&host, elevenlabs("host"), summary_by("anthropic", "host"))
        .await;
    let fails = |count| {
        let how = Misbehaviour::Status {
            status: 503,
            retry_after: None,
        };
        std::iter::repeat_n(how, count)
    };
    let noted = "select count(*) from service_leftovers";
    let speech = format!("{OWN}/speech");

    // The service does not delete it at once. After a restart it is asked again, with the same key.
    stage.services.misbehave_at(Wanted::Deleting, fails(1));
    let recorded = stage.record(&room).await;
    recorded.is_ordered().await;
    recorded.is_complete().await;
    stage.asked(Wanted::Deleting, 1).await;
    assert_eq!(stage.server.count(noted).await, 1);
    stage.server = stage.server.restart().await;
    let is_gone = async || stage.server.count(noted).await == 0;
    stage.server.until("it is deleted", is_gone).await;
    assert_eq!(stage.services.kept().len(), 0);
    assert_eq!(
        stage.services.keys(Wanted::Deleting),
        [key("host"), key("host")]
    );

    // Whoever replaces the key has the rest deleted with the old one.
    stage.services.misbehave_at(Wanted::Deleting, fails(1));
    let recorded = stage.record(&room).await;
    recorded.is_ordered().await;
    recorded.is_complete().await;
    stage.asked(Wanted::Deleting, 3).await;
    stage.has(&host, &speech, elevenlabs("host-2")).await;
    let is_gone = async || stage.server.count(noted).await == 0;
    stage.server.until("it is deleted", is_gone).await;
    assert_eq!(stage.services.kept().len(), 0);
    let keys = stage.services.keys(Wanted::Deleting);
    assert!(keys.len() == 4 && keys.iter().all(|used| *used == key("host")));

    // If the service does not answer even then, the new key is not tried on it, and the row stays for the warning.
    stage.services.misbehave_at(Wanted::Deleting, fails(2));
    let recorded = stage.record(&room).await;
    recorded.is_ordered().await;
    recorded.is_complete().await;
    stage.asked(Wanted::Deleting, 5).await;
    stage.has(&host, &speech, elevenlabs("host-3")).await;
    stage.asked(Wanted::Deleting, 6).await;
    stage.server = stage.server.restart().await;
    stage.server.some_rounds().await;
    let keys = stage.services.keys(Wanted::Deleting);
    assert_eq!(keys[4..], [key("host-2"), key("host-2")]);
    assert_eq!(stage.server.count(noted).await, 1);
    assert_eq!(stage.services.kept().len(), 1);
    // The same key again, and it goes on.
    stage.has(&host, &speech, elevenlabs("host-2")).await;
    stage.server = stage.server.restart().await;
    let is_gone = async || stage.server.count(noted).await == 0;
    stage.server.until("it is deleted", is_gone).await;
    assert_eq!(stage.services.kept().len(), 0);
}

/// Removing it and stopping the account take the key away for good.
#[tokio::test]
async fn before_a_key_is_gone_the_rest_is_deleted_with_it() {
    let stage = Stage::new().await;
    let admin = stage.administrator().await;
    let noted = "select count(*) from service_leftovers";
    for stops in [false, true] {
        let room = stage.room().await;
        let host = room.host.somebody();
        stage
            .has_own(host, elevenlabs("host"), summary_by("anthropic", "host"))
            .await;
        let fails = Misbehaviour::Status {
            status: 503,
            retry_after: None,
        };
        stage.services.misbehave_at(Wanted::Deleting, [fails]);
        let before = stage.services.keys(Wanted::Deleting).len();
        let recorded = stage.record(&room).await;
        recorded.is_ordered().await;
        recorded.is_complete().await;
        stage.asked(Wanted::Deleting, before + 1).await;
        assert_eq!(stage.server.count(noted).await, 1);
        if stops {
            let path = format!("/api/accounts/{}", host.id());
            let body = json!({"disabled": true});
            let answer = stage
                .server
                .call(Method::PUT, &path, &admin, Some(body))
                .await;
            assert_eq!(answer.0, OK, "{}", answer.1);
        } else {
            let path = format!("{OWN}/speech");
            stage.has(host, &path, Value::Null).await;
        }
        let is_gone = async || stage.server.count(noted).await == 0;
        stage.server.until("it is deleted", is_gone).await;
        assert_eq!(stage.services.kept().len(), 0);
        assert_eq!(stage.services.keys(Wanted::Deleting).len(), before + 2);
    }
}

#[tokio::test]
async fn a_restart_changes_nothing() {
    let mut stage = Stage::new().await;
    let room = stage.room().await;
    let host = room.host.somebody().clone();
    let before = stage
        .has_own(&host, azure("host"), summary_by("google", "host"))
        .await;
    stage.server = stage.server.restart().await;
    assert_eq!(stage.seen(&host, OWN).await, before);
    let recorded = stage.record(&room).await;
    recorded.is_ordered().await;
    recorded.is_complete().await;
}

// Who may do what. What each route answers to whom is in the table of `meetings.rs`.

#[tokio::test]
async fn saving_and_removing_need_the_password() {
    let stage = Stage::new().await;
    let server = &stage.server;
    let (room, admin) = (stage.room().await, stage.administrator().await);
    let host = room.host.somebody();
    for (who, path) in [(host, OWN), (&admin, OF_SERVER)] {
        let speech = format!("{path}/speech");
        let wrong = async |setting: Value| {
            let body = json!({"setting": setting, "current_password": "not this one"});
            let answer = server.call(Method::PUT, &speech, who, Some(body)).await;
            assert_eq!(code(&answer), (401, "login_failed"), "{}", answer.1);
        };
        wrong(elevenlabs("host")).await;
        assert!(stage.seen(who, path).await.speech.saved.is_none());
        stage.has(who, &speech, elevenlabs("host")).await;
        wrong(Value::Null).await;
        wrong(azure("host")).await;
        let saved = stage.seen(who, path).await.speech.saved.unwrap();
        assert_eq!(saved.service, SpeechService::ElevenLabs);
        let gone = stage.has(who, &speech, Value::Null).await;
        assert!(gone.speech.saved.is_none());
        // Once more is no mistake.
        stage.has(who, &speech, Value::Null).await;
    }
}

/// Nobody could take a key back from an account that is stopped, and its meetings would go on using it.
#[tokio::test]
async fn stopping_an_account_removes_its_keys() {
    let stage = Stage::new().await;
    let server = &stage.server;
    let (room, admin) = (stage.room().await, stage.administrator().await);
    let (host, co_host) = (room.host.somebody(), room.co_host.somebody());
    stage
        .has_own(host, elevenlabs("host"), summary_by("anthropic", "host"))
        .await;
    stage
        .has_own(co_host, azure("co-host"), summary_by("openai", "co-host"))
        .await;
    let is_told = async || server.metadata().text_services.is_some();
    server.until("the call hears the names", is_told).await;
    let path = format!("/api/accounts/{}", host.id());
    for (disabled, left) in [(true, 2), (false, 2)] {
        let change = Some(json!({ "disabled": disabled }));
        let answer = server.call(Method::PUT, &path, &admin, change).await;
        assert_eq!(answer.0, OK, "{}", answer.1);
        let rows = "select count(*) from service_settings";
        assert_eq!(
            server.count(rows).await,
            left,
            "those of the other account stay"
        );
        assert_eq!(stage.told(&room).await, None);
    }
    let is_silent = async || server.metadata().text_services.is_none();
    server
        .until("the call hears that there is nothing", is_silent)
        .await;
    let answer = stage
        .change(host, &format!("{OWN}/speech"), elevenlabs("host"))
        .await;
    assert_eq!(
        code(&answer),
        (401, "login_required"),
        "the login has ended"
    );
}

/// The password was right, and then somebody was faster.
#[tokio::test]
async fn whoever_loses_the_right_meanwhile_saves_nothing() {
    let stage = Stage::new().await;
    let server = &stage.server;
    let admin = stage.administrator().await;
    let row = ("accounts", &*admin.id().0);
    let speech = format!("{OF_SERVER}/speech");
    let saving = stage.change(&admin, &speech, elevenlabs("server"));
    let demoted = format!(
        "update accounts set is_admin = false where id = '{}'",
        admin.id()
    );
    let answer = server.overtake(row, &demoted, saving).await;
    assert_eq!(code(&answer), (403, "forbidden"), "{}", answer.1);
    let own = format!("{OWN}/speech");
    let saving = stage.change(&admin, &own, elevenlabs("own"));
    let stopped = format!(
        "update accounts set disabled = true where id = '{}'",
        admin.id()
    );
    let answer = server.overtake(row, &stopped, saving).await;
    assert_eq!(code(&answer), (401, "login_required"), "{}", answer.1);
    assert_eq!(
        server.count("select count(*) from service_settings").await,
        0
    );
}

/// What counts for everybody cannot be replaced. Whoever has saved something before can take it away all the same.
#[tokio::test]
async fn nobody_replaces_what_is_set_for_the_whole_server() {
    let stage = Stage::with(|config| {
        let mut texts = text_settings("elevenlabs", true);
        texts.summary = None;
        config.texts = Some(texts);
    });
    let stage = stage.await;
    let (room, admin) = (stage.room().await, stage.administrator().await);
    let host = room.host.somebody();
    let path = |of: &str, kind: &str| format!("{of}/{kind}");
    // The operator has set speech, so nobody on a page can.
    for (who, of) in [(host, OWN), (&admin, OF_SERVER)] {
        let answer = stage.change(who, &path(of, "speech"), azure("host")).await;
        assert_eq!(code(&answer), CONFLICT, "{}", answer.1);
    }
    let whole = stage.seen(&admin, OF_SERVER).await;
    let fixed = whole.speech.fixed.unwrap();
    assert_eq!(
        (fixed.service, fixed.hours_per_day),
        (SpeechService::ElevenLabs, Some(20))
    );
    // Of the summary each has their own, until an administrator sets one.
    stage
        .has(host, &path(OWN, "summary"), summary_by("google", "host"))
        .await;
    assert_eq!(stage.told(&room).await.unwrap(), "ElevenLabs + Google");
    stage
        .has(
            &admin,
            &path(OF_SERVER, "summary"),
            summary_by("openai", "server"),
        )
        .await;
    assert_eq!(stage.told(&room).await.unwrap(), "ElevenLabs + OpenAI");
    let answer = stage
        .change(host, &path(OWN, "summary"), summary_by("google", "host"))
        .await;
    assert_eq!(code(&answer), CONFLICT, "{}", answer.1);
    let own = stage.seen(host, OWN).await.summary;
    let fixed = FixedSummary {
        service: SummaryService::OpenAi,
        model: None,
        tokens_per_day: None,
    };
    assert_eq!(own.fixed, Some(fixed));
    assert_eq!(own.saved.unwrap().service, SummaryService::Google);
    let own = stage
        .has(host, &path(OWN, "summary"), Value::Null)
        .await
        .summary;
    assert!(own.saved.is_none() && own.fixed.is_some());
    stage
        .has(&admin, &path(OF_SERVER, "summary"), Value::Null)
        .await;
    assert_eq!(stage.told(&room).await.unwrap(), "ElevenLabs + ");
}

// What somebody types.

#[tokio::test]
async fn what_cannot_work_is_refused_with_the_name_of_the_field() {
    let stage = Stage::new().await;
    let (host, admin) = (stage.server.account().await, stage.administrator().await);
    let with = |mut setting: Value, field: &str, value: Value| {
        setting[field] = value;
        setting
    };
    let speech = || elevenlabs("host");
    let of_azure = || azure("host");
    let summary = || summary_by("anthropic", "host");
    const OTHER: (u16, &str) = (400, "key_of_another");
    let of_openai = format!("sk-proj-{}", key("host"));
    let of_claude = format!("sk-ant-{}", key("host"));
    let of_google = format!("AIza{}", key("host"));
    let of_elevenlabs = format!("sk_{}", key("host"));
    let long = "a".repeat(513);
    for (kind, setting, field, expected) in [
        ("speech", with(speech(), "key", json!(null)), "key", INVALID),
        (
            "speech",
            with(speech(), "key", json!("too-short")),
            "key",
            INVALID,
        ),
        ("speech", with(speech(), "key", json!(long)), "key", INVALID),
        (
            "speech",
            with(speech(), "key", json!("letmein key with spaces")),
            "key",
            INVALID,
        ),
        (
            "speech",
            with(speech(), "key", json!(of_openai)),
            "key",
            OTHER,
        ),
        (
            "speech",
            with(of_azure(), "key", json!(of_elevenlabs)),
            "key",
            OTHER,
        ),
        (
            "speech",
            with(speech(), "resource", json!("my-resource")),
            "resource",
            INVALID,
        ),
        (
            "speech",
            with(of_azure(), "resource", json!(null)),
            "resource",
            INVALID,
        ),
        (
            "speech",
            with(of_azure(), "resource", json!("https://letmein.test")),
            "resource",
            INVALID,
        ),
        (
            "speech",
            with(of_azure(), "resource", json!("letmein.test/a#")),
            "resource",
            INVALID,
        ),
        (
            "speech",
            with(speech(), "hours_per_day", json!(5)),
            "hours_per_day",
            INVALID,
        ),
        (
            "summary",
            with(summary(), "key", json!(of_openai)),
            "key",
            OTHER,
        ),
        (
            "summary",
            with(summary(), "key", json!(of_google)),
            "key",
            OTHER,
        ),
        (
            "summary",
            with(summary(), "key", json!(of_elevenlabs)),
            "key",
            OTHER,
        ),
        (
            "summary",
            with(summary_by("openai", "host"), "key", json!(of_claude)),
            "key",
            OTHER,
        ),
        (
            "summary",
            with(summary(), "model", json!("")),
            "model",
            INVALID,
        ),
        (
            "summary",
            with(summary(), "model", json!("letmein model")),
            "model",
            INVALID,
        ),
        (
            "summary",
            with(summary(), "tokens_per_day", json!(2_000_000)),
            "tokens_per_day",
            INVALID,
        ),
    ] {
        let answer = stage
            .change(&host, &format!("{OWN}/{kind}"), setting.clone())
            .await;
        assert_eq!(code(&answer), expected, "{kind} {field}: {}", answer.1);
        let message = answer.1["message"].as_str().unwrap();
        assert!(message.starts_with(field), "{message}");
        assert!(
            !message.contains("letmein") && !message.contains("too-short"),
            "{message}"
        );
    }
    for (kind, setting, field) in [
        (
            "speech",
            with(speech(), "hours_per_day", json!(0)),
            "hours_per_day",
        ),
        (
            "speech",
            with(speech(), "hours_per_day", json!(1001)),
            "hours_per_day",
        ),
        (
            "summary",
            with(summary(), "tokens_per_day", json!(999_999)),
            "tokens_per_day",
        ),
    ] {
        let answer = stage
            .change(&admin, &format!("{OF_SERVER}/{kind}"), setting)
            .await;
        assert_eq!(code(&answer), INVALID, "{}", answer.1);
        assert!(answer.1["message"].as_str().unwrap().starts_with(field));
    }
    // A key in the wrong place, and other bodies that are none. Nothing of them comes back.
    for body in [
        json!({"setting": {"service": key("host"), "key": null}, "current_password": PASSWORD}),
        json!({"setting": key("host"), "current_password": PASSWORD}),
        json!({"setting": {"service": "elevenlabs", "url": "http://letmein.test", "key": 5}}),
        json!([key("host")]),
    ] {
        let path = format!("{OWN}/speech");
        let answer = stage
            .server
            .call(Method::PUT, &path, &host, Some(body))
            .await;
        assert_eq!(code(&answer), INVALID, "{}", answer.1);
        assert!(!answer.1.to_string().contains("letmein"), "{}", answer.1);
    }
    assert_eq!(
        stage
            .server
            .count("select count(*) from service_settings")
            .await,
        0
    );
}

#[tokio::test]
async fn what_is_saved_can_be_changed_without_typing_the_key_again() {
    let stage = Stage::new().await;
    let (room, admin) = (stage.room().await, stage.administrator().await);
    let host = room.host.somebody();
    let path = format!("{OWN}/summary");
    let seen = stage
        .has(host, &path, summary_by("anthropic", "host"))
        .await
        .summary
        .saved
        .unwrap();
    assert!(
        seen.usual_model && seen.model.starts_with("claude-"),
        "{seen:?}"
    );
    assert_eq!((seen.model_of, seen.tokens_per_day), (None, None));
    // The model of another service is a warning, and no more: they name new ones every month.
    let mut setting = summary_by("anthropic", "host");
    setting["key"] = Value::Null;
    setting["model"] = json!("gpt-6.2-sol");
    let changed = stage
        .has(host, &path, setting.clone())
        .await
        .summary
        .saved
        .unwrap();
    assert_eq!(&*changed.model, "gpt-6.2-sol");
    assert!(!changed.usual_model);
    assert_eq!(
        (changed.model_of, &changed.ending),
        (Some(SummaryService::OpenAi), &seen.ending)
    );
    // The key for one service goes to no other.
    setting["service"] = json!("openai");
    let answer = stage.change(host, &path, setting).await;
    assert_eq!(code(&answer), INVALID, "{}", answer.1);
    let speech = format!("{OWN}/speech");
    let small = stage
        .has(host, &speech, azure("host"))
        .await
        .speech
        .saved
        .unwrap();
    let mut setting = azure("host");
    setting["key"] = Value::Null;
    setting["resource"] = json!("another");
    let answer = stage.change(host, &speech, setting.clone()).await;
    assert_eq!(code(&answer), INVALID, "{}", answer.1);
    // Capital letters make no other address.
    setting["resource"] = json!("My-Resource");
    let same = stage
        .has(host, &speech, setting)
        .await
        .speech
        .saved
        .unwrap();
    assert_eq!(same, small);

    // The limits of a day have their usual numbers if nobody types any.
    let path = format!("{OF_SERVER}/speech");
    let seen = stage.has(&admin, &path, elevenlabs("server")).await;
    assert_eq!(
        seen.speech.saved.unwrap().hours_per_day,
        Some(HOURS_PER_DAY)
    );
    let path = format!("{OF_SERVER}/summary");
    let seen = stage
        .has(&admin, &path, summary_by("google", "server"))
        .await;
    assert_eq!(
        seen.summary.saved.unwrap().tokens_per_day,
        Some(TOKENS_PER_DAY)
    );
}

// Trying a key.

#[tokio::test]
async fn trying_a_key_says_what_the_service_says_of_it() {
    let stage = Stage::new().await;
    let status = |status| Misbehaviour::Status {
        status,
        retry_after: None,
    };
    for (kind, setting, wanted) in [
        ("speech", elevenlabs("host"), Wanted::Trying),
        ("speech", azure("host"), Wanted::AzureTrying),
        (
            "summary",
            summary_by("anthropic", "host"),
            Wanted::CountingTokens,
        ),
        (
            "summary",
            summary_by("openai", "host"),
            Wanted::CountingTokens,
        ),
        (
            "summary",
            summary_by("google", "host"),
            Wanted::CountingTokens,
        ),
    ] {
        // Another account for each of them, because of the limit.
        let host = stage.server.account().await;
        stage.give_passwords_if_needed().await;
        let path = format!("{OWN}/{kind}");
        let test = format!("{path}/test");
        let answer = stage.server.call(Method::POST, &test, &host, None).await;
        assert_eq!(
            code(&answer),
            NOT_FOUND,
            "nothing is saved yet: {}",
            answer.1
        );
        stage.has(&host, &path, setting.clone()).await;
        for (how, expected) in [
            (None, "works"),
            (Some(status(401)), "refused"),
            (Some(Misbehaviour::OutOfMoney), "used_up"),
            (Some(status(403)), "refused"),
            (Some(status(500)), "unanswered"),
        ] {
            stage.services.misbehave_at(wanted, how);
            let before = stage.services.asked().len();
            let answer = stage.server.call(Method::POST, &test, &host, None).await;
            assert_eq!(answer.1, json!({ "result": expected }), "{setting}");
            // One request, whatever comes back.
            let asked = stage.services.asked().split_off(before);
            assert_eq!(asked.len(), 1, "{setting}");
            assert_eq!((asked[0].wanted, asked[0].key()), (wanted, key("host")));
            assert_eq!(asked[0].complaint, None);
            if kind == "speech" {
                assert!(asked[0].body.is_empty(), "no sound goes along");
            }
        }
        // Five a minute, and what others do does not count.
        let answer = stage.server.call(Method::POST, &test, &host, None).await;
        assert_eq!(code(&answer), (429, "too_often"), "{}", answer.1);
    }
    let answer = stage
        .server
        .call(
            Method::POST,
            &format!("{OWN}/other/test"),
            &stage.server.account().await,
            None,
        )
        .await;
    assert_eq!(code(&answer), NOT_FOUND);
    assert_eq!(
        stage.server.count("select count(*) from service_use").await,
        0
    );
}

/// What nobody uses at the moment can be tried all the same, and administrators try what is for everybody.
#[tokio::test]
async fn a_key_that_does_not_count_can_be_tried() {
    let stage = Stage::new().await;
    let (host, admin) = (stage.server.account().await, stage.administrator().await);
    let path = |of: &str| format!("{of}/summary");
    stage
        .has(&host, &path(OWN), summary_by("google", "host"))
        .await;
    stage
        .has(&admin, &path(OF_SERVER), summary_by("google", "server"))
        .await;
    for (who, of, expected) in [(&host, OWN, "host"), (&admin, OF_SERVER, "server")] {
        let test = format!("{}/test", path(of));
        let test: KeyTest = stage.server.ask(Method::POST, &test, who, None).await;
        assert_eq!(test.result, KeyTestResult::Works);
        let last = stage.services.keys(Wanted::CountingTokens).pop().unwrap();
        assert_eq!(last, key(expected));
    }
}
