//! What goes to the services for transcripts and summaries, and what becomes of their answers. Pretend services take the
//! requests, and nothing leaves this computer. The files in `answers` are written after the examples on the pages of the
//! real ones.

use std::path::Path;
use std::process::Output;
use std::time::Duration;

use clowdermeet_protocol::UnixMillis;
use clowdermeet_server::transcripts::TextSettings;
use clowdermeet_server::transcripts::asking::ServiceFailure;
use clowdermeet_server::transcripts::speech::azure::Azure;
use clowdermeet_server::transcripts::speech::elevenlabs::ElevenLabs;
use clowdermeet_server::transcripts::speech::{Sound, Speech, Word, Written};
use clowdermeet_server::transcripts::summary::{
    Answered, SYSTEM, Summarizer, SummaryFailure, Talk, Tokens, Units, Writer, checked, question,
};
use serde_json::{Value, json};

mod support;
use support::program::{program_in, running_server, until_it_says};
use support::services::*;

const SPEECH_KEY: &str = "letmein-speech";
const SUMMARY_KEY: &str = "letmein-summary";
/// Long enough for everything that comes at all.
const PATIENCE: Duration = Duration::from_secs(20);
const SHORT: Duration = Duration::from_millis(400);

fn settings(speech: &str, summary: &str, url: &str) -> TextSettings {
    let settings = TextSettings::read(|name| {
        let value = match name {
            "SPEECH_SERVICE" => speech,
            "SUMMARY_SERVICE" => summary,
            "SPEECH_KEY" => SPEECH_KEY,
            "SUMMARY_KEY" => SUMMARY_KEY,
            "SPEECH_URL" | "SUMMARY_URL" => url,
            _ => return None,
        };
        Some(value.to_owned())
    });
    settings.unwrap().unwrap()
}

fn elevenlabs(url: &str, patience: Duration) -> Box<dyn Speech> {
    let service = ElevenLabs::new(&settings("elevenlabs", "anthropic", url)).unwrap();
    Box::new(service.with_patience(patience))
}

fn azure(url: &str, patience: Duration) -> Box<dyn Speech> {
    let service = Azure::new(&settings("azure", "anthropic", url), true).unwrap();
    Box::new(service.with_patience(patience))
}

fn writer(service: &str, url: &str, patience: Duration) -> Writer {
    let settings = settings("elevenlabs", service, url).summary.unwrap();
    Writer::new(&settings).unwrap().with_patience(patience)
}

fn claude(url: &str, patience: Duration) -> Writer {
    writer("anthropic", url, patience)
}

type MakeSpeech = fn(&str, Duration) -> Box<dyn Speech>;
const SPEECH: [MakeSpeech; 2] = [elevenlabs, azure];
/// For each `SUMMARY_SERVICE` its name for people and its usual model.
const MODELS: [(&str, &str, &str); 3] = [
    ("anthropic", "Anthropic", "claude-opus-5-6"),
    ("openai", "OpenAI", "gpt-6.2-sol"),
    ("google", "Google", "gemini-helium"),
];

/// What the server sends of somebody who speaks in these stretches.
fn sound(who: &Voice, seconds: f64, stretches: &[(f64, f64)]) -> Sound {
    let samples = who.speaks(seconds, stretches);
    let samples = samples
        .iter()
        .step_by(3)
        .flat_map(|sample| sample.to_le_bytes());
    Sound(samples.collect::<Vec<u8>>().into())
}

fn short_sound() -> Sound {
    sound(&VOICES[0], 1.5, &[(0.2, 1.2)])
}

fn terms() -> Vec<String> {
    ["参加者A", "田んぼの生き物図鑑"]
        .map(str::to_owned)
        .to_vec()
}

fn talk() -> Talk {
    let line = |name: &str, start_ms, text: &str| (name.to_owned(), start_ms, text.to_owned());
    Talk {
        title: "定例 <公開>".into(),
        length_ms: 3_723_000,
        terms: terms(),
        lines: vec![
            line("参加者A", 3_000, "こんばんは。"),
            line("参加者B", 5_000, "本を読みました。"),
            line("参加者A", 9_000, "A < B & C"),
        ],
    }
}

fn text(written: &Written) -> String {
    written.words.iter().map(|word| &*word.text).collect()
}

/// The kind of a failure, without the words.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Refused,
    Limit,
    Busy(Option<u64>),
    Later(Option<u64>),
    TimedOut,
    /// Whether it has cost nothing for sure.
    Enough(bool),
    Never,
}

fn kind(failure: &ServiceFailure) -> Kind {
    let seconds = |after: &Option<Duration>| after.map(|after| after.as_secs());
    match failure {
        ServiceFailure::Refused(_) => Kind::Refused,
        ServiceFailure::Limit(_) => Kind::Limit,
        ServiceFailure::Busy { after, .. } => Kind::Busy(seconds(after)),
        ServiceFailure::Later {
            timed_out: true, ..
        } => Kind::TimedOut,
        ServiceFailure::Later { after, .. } => Kind::Later(seconds(after)),
        ServiceFailure::Enough { is_free, .. } => Kind::Enough(*is_free),
        ServiceFailure::Never(_) => Kind::Never,
    }
}

fn said(failure: &ServiceFailure) -> &str {
    match failure {
        ServiceFailure::Refused(said)
        | ServiceFailure::Limit(said)
        | ServiceFailure::Busy { said, .. }
        | ServiceFailure::Later { said, .. }
        | ServiceFailure::Enough { said, .. }
        | ServiceFailure::Never(said) => said,
    }
}

type Summarized = (Result<Answered, SummaryFailure>, Option<Units>);

/// Of the service itself, and not something about its answer.
fn failure_of((answer, units): Summarized) -> (ServiceFailure, Option<Units>) {
    match answer {
        Err(SummaryFailure::Service(failure)) => (failure, units),
        answer => panic!("{answer:?}"),
    }
}

/// The one request that has come. Its key stands in this header and nowhere else.
fn only_one(services: &PretendServices, header: &str, key: &str) -> Asked {
    let mut asked = services.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    let asked = asked.remove(0);
    assert_eq!(asked.complaint, None);
    let with_key: Vec<&str> = (asked.headers.iter())
        .filter(|(_, value)| String::from_utf8_lossy(value.as_bytes()).contains(key))
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(with_key, [header]);
    assert!(!asked.uri.to_string().contains(key));
    assert!(!String::from_utf8_lossy(&asked.body).contains(key));
    asked
}

fn named(fields: &[Field]) -> Vec<(&str, &str)> {
    fields
        .iter()
        .map(|field| (&*field.name, field.text()))
        .collect()
}

#[tokio::test]
async fn elevenlabs_gets_the_request_of_its_page() {
    let services = PretendServices::start().await;
    let sound = short_sound();
    let service = elevenlabs(&services.url, PATIENCE);
    service.write(sound.clone(), &terms()).await.unwrap();
    let asked = only_one(&services, "xi-api-key", SPEECH_KEY);
    assert_eq!(
        (asked.method.as_str(), &*asked.uri.to_string()),
        ("POST", "/v1/speech-to-text")
    );
    let mut fields = asked.fields();
    let file = fields.pop().unwrap();
    assert_eq!((&*file.name, &file.body), ("file", &sound.0));
    let expected = [
        ("model_id", "scribe_v3"),
        ("file_format", "pcm_s16le_16"),
        ("language_code", "ja"),
        ("secondary_language_codes", "en"),
        ("timestamps_granularity", "word"),
        ("tag_audio_events", "false"),
        ("diarize", "false"),
        ("keyterms", "参加者A"),
        ("keyterms", "田んぼの生き物図鑑"),
    ];
    assert_eq!(named(&fields), expected);
}

#[tokio::test]
async fn azure_gets_the_request_of_its_page() {
    let expected = json!({
        "enhancedMode": {
            "enabled": true, "model": "MAI-Transcribe-2.5",
            "modelOptions": {"timestamps": "word", "transcribeStyle": "verbatim"}
        },
        "phraseList": {"phrases": ["参加者A", "田んぼの生き物図鑑"]},
        "locales": ["ja"]
    });
    let without = |parts: &[&str]| {
        let mut expected = expected.clone();
        for part in parts {
            expected.as_object_mut().unwrap().remove(*part);
        }
        expected
    };
    for (says_language, terms, expected) in [
        (true, terms(), expected.clone()),
        (false, terms(), without(&["locales"])),
        (true, vec![], without(&["phraseList"])),
    ] {
        let services = PretendServices::start().await;
        let sound = short_sound();
        let settings = settings("azure", "anthropic", &services.url);
        let service = Azure::new(&settings, says_language).unwrap();
        service.write(sound.clone(), &terms).await.unwrap();
        let asked = only_one(&services, "ocp-apim-subscription-key", SPEECH_KEY);
        let address = "/speechtotext/transcriptions:transcribe?api-version=2025-10-15";
        assert_eq!(
            (asked.method.as_str(), &*asked.uri.to_string()),
            ("POST", address)
        );
        let fields = asked.fields();
        let names: Vec<&str> = fields.iter().map(|field| &*field.name).collect();
        assert_eq!(names, ["audio", "definition"]);
        // The pretend service has looked at the header.
        assert_eq!(fields[0].body[44..], sound.0);
        let definition: Value = serde_json::from_slice(&fields[1].body).unwrap();
        assert_eq!(definition, expected);
    }
}

/// So the audio is right, and what comes back is where it was said.
#[tokio::test]
async fn both_write_what_they_hear_with_its_times() {
    let services = PretendServices::start().await;
    for service in SPEECH.map(|service| service(&services.url, PATIENCE)) {
        for who in &VOICES {
            let sound = sound(who, 7., &[(0.5, 3.5), (4.5, 6.5)]);
            let written = service.write(sound, &[]).await.unwrap();
            let expected = who.sentence(3) + &who.sentence(2);
            let without_spaces = |text: &str| text.replace(' ', "");
            assert_eq!(without_spaces(&text(&written)), without_spaces(&expected));
            let words = written.words.iter().filter(|word| word.text != " ");
            let times: Vec<(u32, u32)> = words.map(|word| (word.start_ms, word.end_ms)).collect();
            let expected = [
                (500, 1_500),
                (1_500, 2_500),
                (2_500, 3_500),
                (4_500, 5_500),
                (5_500, 6_500),
            ];
            let near = |(a, b): (&(u32, u32), &(u32, u32))| {
                a.0.abs_diff(b.0) <= 20 && a.1.abs_diff(b.1) <= 20
            };
            assert!(
                times.len() == 5 && times.iter().zip(&expected).all(near),
                "{times:?}"
            );
        }
        // A cough, or music.
        let nobody = service
            .write(sound(&VOICES[0], 1., &[]), &[])
            .await
            .unwrap();
        assert_eq!(nobody.words, []);
    }
    // Only one of them keeps something.
    assert_eq!(services.kept().len(), VOICES.len() + 1);
}

/// The longest that the server sends at once.
#[tokio::test]
async fn five_minutes_of_audio_arrive_whole() {
    let services = PretendServices::start().await;
    let sound = sound(&VOICES[1], 300., &[(0., 1.), (299., 300.)]);
    assert_eq!(sound.0.len(), 9_600_000);
    for service in SPEECH.map(|service| service(&services.url, PATIENCE)) {
        let written = service.write(sound.clone(), &[]).await.unwrap();
        let end = written.words.last().unwrap().end_ms;
        assert_eq!((text(&written), end), ("one. one.".into(), 300_000));
    }
}

fn word(text: &str, start_ms: u32, end_ms: u32) -> Word {
    Word {
        text: text.into(),
        start_ms,
        end_ms,
    }
}

fn says(status: u16, body: &str) -> [Misbehaviour; 1] {
    let body = body.to_owned();
    [Misbehaviour::Says { status, body }]
}

/// With the signs in the words and beside them.
#[tokio::test]
async fn the_answers_of_the_speech_services_are_read() {
    let services = PretendServices::start().await;
    services.misbehave(says(
        200,
        include_str!("answers/elevenlabs-transcript.json"),
    ));
    let written = elevenlabs(&services.url, PATIENCE)
        .write(short_sound(), &[])
        .await
        .unwrap();
    let expected = [
        word("こんばんは、", 120, 860),
        word("世界。", 900, 1_426),
        word(" ", 1_426, 1_900),
        word("Hello,", 1_900, 2_300),
        word(" ", 2_300, 2_360),
        word("world!", 2_360, 2_800),
        word("はい", 3_000, 3_500),
        word("。", 3_500, 3_500),
    ];
    assert_eq!(written.words, expected);
    assert_eq!(written.kept.as_deref(), Some("abc123"));

    services.misbehave(says(200, include_str!("answers/azure-transcript.json")));
    let written = azure(&services.url, PATIENCE)
        .write(short_sound(), &[])
        .await
        .unwrap();
    let expected = [
        word("こんばんは、", 120, 860),
        word("世界。", 900, 1_420),
        word("Hello, ", 1_900, 2_300),
        word("world! ", 2_360, 2_800),
        word("Good ", 5_960, 6_200),
        word("afternoon.", 6_200, 6_600),
    ];
    assert_eq!(written.words, expected);
    assert_eq!(written.kept, None);
}

/// What each status means, with and without a time to wait. 303 and 307 lead to another address.
const STATUSES: [(u16, Option<u64>, Kind); 22] = [
    (303, None, Kind::Refused),
    (307, None, Kind::Refused),
    (400, None, Kind::Never),
    (401, None, Kind::Refused),
    (402, None, Kind::Limit),
    (403, None, Kind::Refused),
    (404, None, Kind::Refused),
    (405, None, Kind::Never),
    (408, None, Kind::Later(None)),
    (409, None, Kind::Never),
    (413, None, Kind::Never),
    (415, None, Kind::Never),
    (422, None, Kind::Never),
    (429, None, Kind::Busy(None)),
    (429, Some(7), Kind::Busy(Some(7))),
    (500, None, Kind::Later(None)),
    (500, Some(700), Kind::Later(Some(700))),
    (502, None, Kind::Later(None)),
    (503, Some(7), Kind::Later(Some(7))),
    (504, None, Kind::Later(None)),
    (529, None, Kind::Later(None)),
    (529, Some(7), Kind::Later(Some(7))),
];

fn status(status: u16, after: Option<u64>) -> [Misbehaviour; 1] {
    let retry_after = after.map(Duration::from_secs);
    [Misbehaviour::Status {
        status,
        retry_after,
    }]
}

/// The worker counts the requests, and what they cost. So an adapter never sends a second one by itself.
#[tokio::test]
async fn each_status_of_a_speech_service_is_one_failure_after_one_request() {
    for service in SPEECH {
        for (number, after, expected) in STATUSES {
            let services = PretendServices::start().await;
            services.misbehave(status(number, after));
            let service = service(&services.url, PATIENCE);
            let failure = service.write(short_sound(), &terms()).await.unwrap_err();
            let what = format!("{} {number} {after:?}", service.name());
            assert_eq!(kind(&failure), expected, "{what}");
            // Whoever runs a command sees what the service has said.
            assert!(
                said(&failure).starts_with(&number.to_string()),
                "{what}: {failure:?}"
            );
            assert!(
                said(&failure).contains("田んぼの生き物図鑑"),
                "{what}: {failure:?}"
            );
            assert_eq!(services.asked().len(), 1, "{what}");
        }
    }
}

#[tokio::test]
async fn each_status_of_whoever_has_a_model_is_one_failure_after_one_request() {
    for (service, ..) in MODELS {
        for (number, after, expected) in STATUSES {
            let what = format!("{service} {number} {after:?}");
            let services = PretendServices::start().await;
            let writer = writer(service, &services.url, PATIENCE);
            services.misbehave(status(number, after));
            let failure = writer.count(&talk()).await.unwrap_err();
            assert_eq!(kind(&failure), expected, "{what}, counting");
            assert_eq!(services.asked().len(), 1, "{what}, counting");
            services.misbehave(status(number, after));
            let (failure, units) = failure_of(writer.summarize(&talk(), 32_000).await);
            assert_eq!(kind(&failure), expected, "{what}");
            // One of them says on its pages that this costs nothing. After a 5xx it may have worked all the same.
            let is_free = service == "google" && (400..500).contains(&number);
            assert_eq!(units, is_free.then_some(Units(0)), "{what}");
            assert!(
                number < 400 || said(&failure).contains("本を読みました"),
                "{what}: {failure:?}"
            );
            assert_eq!(services.asked().len(), 2, "{what}");
        }
    }
}

/// It says so in headers of its own, and then nobody asks again, whatever time to wait stands beside it.
#[tokio::test]
async fn openai_can_want_no_other_try() {
    let services = PretendServices::start().await;
    let openai = writer("openai", &services.url, PATIENCE);
    for (status, headers, expected) in [
        (
            429,
            vec![("retry-after", "9"), ("retry-after-ms", "7500")],
            Kind::Busy(Some(7)),
        ),
        (429, vec![("x-should-retry", "true")], Kind::Busy(None)),
        (
            429,
            vec![("x-should-retry", "false"), ("retry-after", "7")],
            Kind::Enough(true),
        ),
        (503, vec![("x-should-retry", "false")], Kind::Enough(false)),
        // It can say when, and not how long.
        (
            503,
            vec![
                ("date", "Tue, 29 Dec 2026 09:00:00 GMT"),
                ("retry-after", "Tue, 29 Dec 2026 09:00:56 GMT"),
            ],
            Kind::Later(Some(56)),
        ),
        // There nobody would have tried it again.
        (401, vec![("x-should-retry", "false")], Kind::Refused),
    ] {
        services.misbehave([Misbehaviour::With { status, headers }]);
        let (failure, units) = failure_of(openai.summarize(&talk(), 32_000).await);
        assert_eq!((kind(&failure), units), (expected, None), "{status}");
    }
}

/// Between us and the service there can be something that answers in a way of its own.
#[tokio::test]
async fn a_status_counts_whatever_stands_in_the_answer() {
    let services = PretendServices::start().await;
    for (status, body, expected) in [
        (502, "<html>Bad Gateway</html>", Kind::Later(None)),
        (404, "", Kind::Refused),
        (429, "[]", Kind::Busy(None)),
        (400, "{\"detail\": \"good evening\"}", Kind::Never),
    ] {
        for service in SPEECH {
            services.misbehave(says(status, body));
            let service = service(&services.url, PATIENCE);
            let failure = service.write(short_sound(), &[]).await.unwrap_err();
            assert_eq!(kind(&failure), expected, "{} {status}", service.name());
        }
        for (service, ..) in MODELS {
            services.misbehave(says(status, body));
            let writer = writer(service, &services.url, PATIENCE);
            let failure = writer.count(&talk()).await.unwrap_err();
            assert_eq!(kind(&failure), expected, "{service} {status}");
        }
    }
}

/// To try it again would not help, and an operator who has read it can do something about it.
#[tokio::test]
async fn other_statuses_can_say_that_the_money_is_used_up() {
    let services = PretendServices::start().await;
    let quota = include_str!("answers/azure-quota.json");
    let credits = include_str!("answers/elevenlabs-no-credits.json");
    let old_quota = include_str!("answers/elevenlabs-quota.json");
    let new_quota = &credits.replace("insufficient_credits", "quota_exceeded");
    for (service, how) in [
        (elevenlabs as MakeSpeech, [Misbehaviour::OutOfMoney]),
        (elevenlabs, says(429, credits)),
        (elevenlabs, says(402, credits)),
        (elevenlabs, says(400, old_quota)),
        (elevenlabs, says(401, old_quota)),
        (elevenlabs, says(401, new_quota)),
        (azure, [Misbehaviour::OutOfMoney]),
        (azure, says(429, quota)),
    ] {
        services.misbehave(how.clone());
        let failure = service(&services.url, PATIENCE)
            .write(short_sound(), &[])
            .await;
        assert_eq!(kind(&failure.unwrap_err()), Kind::Limit, "{how:?}");
    }
    let rate_limit = include_str!("answers/elevenlabs-rate-limit.json");
    let wrong_key = &old_quota.replace("quota_exceeded", "invalid_api_key");
    for (how, expected) in [
        (says(429, rate_limit), Kind::Busy(None)),
        (says(401, wrong_key), Kind::Refused),
    ] {
        services.misbehave(how.clone());
        let failure = elevenlabs(&services.url, PATIENCE)
            .write(short_sound(), &[])
            .await;
        assert_eq!(kind(&failure.unwrap_err()), expected, "{how:?}");
    }

    let claude = claude(&services.url, PATIENCE);
    let (spent, own) = (
        include_str!("answers/claude-spend-limit.json"),
        include_str!("answers/claude-own-limit.json"),
    );
    let of_contract = spent.replace("enforced", "contract");
    for (how, expected) in [
        ([Misbehaviour::OutOfMoney], Kind::Limit),
        (says(429, spent), Kind::Limit),
        (says(429, &of_contract), Kind::Limit),
        (says(400, spent), Kind::Limit),
        // The limit that the operator has set for the account.
        (says(400, own), Kind::Limit),
        (
            says(
                400,
                &own.replace("specified API", "specified workspace API"),
            ),
            Kind::Limit,
        ),
        (
            says(400, &own.replace("You have reached", "Nobody has reached")),
            Kind::Never,
        ),
        (
            says(
                429,
                &spent.replace("enforced_spend_limit_reached", "something_new"),
            ),
            Kind::Busy(None),
        ),
    ] {
        let before = services.asked().len();
        services.misbehave(how.clone());
        let failure = claude.count(&talk()).await.unwrap_err();
        assert_eq!(kind(&failure), expected, "{how:?}");
        services.misbehave(how.clone());
        let (failure, _) = failure_of(claude.summarize(&talk(), 32_000).await);
        assert_eq!(kind(&failure), expected, "{how:?}");
        assert_eq!(services.asked().len(), before + 2, "{how:?}");
    }

    let of_openai = include_str!("answers/openai-error.json");
    let openai = |status, code: &str| {
        let error = of_openai.replace("credit_balance_exhausted", code);
        ("openai", says(status, &error))
    };
    let of_kind = |status, kind: &str, code: &str| {
        let error = of_openai.replace("insufficient_quota", kind);
        let error = error.replace("credit_balance_exhausted", code);
        ("openai", says(status, &error))
    };
    let of_google = include_str!("answers/google-error.json");
    let google = |status, code: &str| {
        let error = of_google.replace("quota_exceeded", code);
        ("google", says(status, &error))
    };
    for ((service, how), expected) in [
        (("openai", [Misbehaviour::OutOfMoney]), Kind::Limit),
        (openai(429, "credit_balance_exhausted"), Kind::Limit),
        (openai(429, "something_new"), Kind::Limit),
        (
            of_kind(429, "new_error", "project_spend_limit_exceeded"),
            Kind::Limit,
        ),
        (
            of_kind(429, "rate_limit_error", "slow_down"),
            Kind::Busy(None),
        ),
        (
            of_kind(403, "invalid_request_error", "data_residency_mismatch"),
            Kind::Refused,
        ),
        (
            of_kind(400, "invalid_request_error", "data_residency_mismatch"),
            Kind::Refused,
        ),
        (
            of_kind(400, "invalid_request_error", "context_length_exceeded"),
            Kind::Never,
        ),
        (("google", [Misbehaviour::OutOfMoney]), Kind::Limit),
        (google(429, "quota_exceeded"), Kind::Limit),
        (google(402, "payment_required"), Kind::Limit),
        (google(429, "too_many_requests"), Kind::Busy(None)),
        // An account where no payment is set up.
        (google(400, "failed_precondition"), Kind::Refused),
        (google(400, "parameter_unknown"), Kind::Never),
        // The older part of its interface has no status for a key that is none.
        (
            (
                "google",
                says(400, include_str!("answers/google-wrong-key.json")),
            ),
            Kind::Refused,
        ),
    ] {
        let writer = writer(service, &services.url, PATIENCE);
        services.misbehave(how.clone());
        let failure = writer.count(&talk()).await.unwrap_err();
        assert_eq!(kind(&failure), expected, "{how:?}");
        services.misbehave(how.clone());
        let (failure, _) = failure_of(writer.summarize(&talk(), 32_000).await);
        assert_eq!(kind(&failure), expected, "{how:?}");
    }
}

async fn soon<T>(answer: impl Future<Output = T>) -> T {
    let answer = tokio::time::timeout(PATIENCE, answer).await;
    answer.expect("it waits for ever")
}

/// Nobody knows then whether the service has worked on it.
#[tokio::test]
async fn an_answer_that_is_none_comes_later() {
    for (how, expected) in [
        (Misbehaviour::HalfAnAnswer, Kind::Later(None)),
        (Misbehaviour::NoJson, Kind::Later(None)),
        (
            Misbehaviour::Says {
                status: 200,
                body: "{}".into(),
            },
            Kind::Later(None),
        ),
        (Misbehaviour::Silence, Kind::TimedOut),
        // Something comes all the time, and that is not enough.
        (Misbehaviour::Endless, Kind::TimedOut),
        (Misbehaviour::Late(3 * SHORT), Kind::TimedOut),
    ] {
        let services = PretendServices::start().await;
        let patience = if expected == Kind::TimedOut {
            SHORT
        } else {
            PATIENCE
        };
        let one = || [how.clone()];
        for (number, service) in SPEECH.into_iter().enumerate() {
            services.misbehave(one());
            let service = service(&services.url, patience);
            let failure = soon(service.write(short_sound(), &[])).await;
            assert_eq!(kind(&failure.unwrap_err()), expected, "{how:?}");
            assert_eq!(services.asked().len(), number + 1, "{how:?}");
        }
        for (service, ..) in MODELS {
            let before = services.asked().len();
            let what = format!("{service} {how:?}");
            let writer = writer(service, &services.url, patience);
            services.misbehave(one());
            let failure = soon(writer.count(&talk())).await.unwrap_err();
            assert_eq!(kind(&failure), expected, "{what}, counting");
            assert_eq!(services.asked().len(), before + 1, "{what}, counting");
            services.misbehave(one());
            let answer = soon(writer.summarize(&talk(), 32_000)).await;
            let (failure, units) = failure_of(answer);
            assert_eq!((kind(&failure), units), (expected.clone(), None), "{what}");
            assert_eq!(services.asked().len(), before + 2, "{what}");
        }
    }
}

/// One without an end would fill the memory of the whole server.
#[tokio::test]
async fn an_answer_of_many_megabytes_is_none() {
    let services = PretendServices::start().await;
    // White space may stand before every value of JSON.
    let long = |body: &str| " ".repeat(9 << 20) + body;
    let of_elevenlabs = include_str!("answers/elevenlabs-transcript.json");
    let of_azure = include_str!("answers/azure-transcript.json");
    for (service, body) in [(elevenlabs as MakeSpeech, of_elevenlabs), (azure, of_azure)] {
        let service = service(&services.url, PATIENCE);
        for (status, expected) in [(200, Kind::Later(None)), (429, Kind::Busy(None))] {
            services.misbehave(says(status, &long(body)));
            let failure = service.write(short_sound(), &[]).await.unwrap_err();
            assert_eq!(kind(&failure), expected, "{} {status}", service.name());
        }
    }
    let claude = claude(&services.url, PATIENCE);
    services.misbehave(says(200, &long("{\"input_tokens\": 7}")));
    let failure = claude.count(&talk()).await.unwrap_err();
    assert_eq!(kind(&failure), Kind::Later(None));
    let answer = include_str!("answers/claude-summary.sse");
    let signature = format!("\"signature\":\"{}", "A".repeat(9 << 20));
    let answer = answer.replace("\"signature\":\"E", &signature);
    services.misbehave(says(200, &answer));
    let (failure, _) = failure_of(claude.summarize(&talk(), 32_000).await);
    assert_eq!(kind(&failure), Kind::Later(None));

    for (service, counted, answer) in [
        ("openai", "{\"input_tokens\": 7}", OF_OPENAI),
        ("google", "{\"totalTokens\": 7}", OF_GOOGLE),
    ] {
        let writer = writer(service, &services.url, PATIENCE);
        services.misbehave(says(200, &long(counted)));
        let failure = writer.count(&talk()).await.unwrap_err();
        assert_eq!(kind(&failure), Kind::Later(None), "{service}");
        for (status, expected) in [(200, Kind::Later(None)), (429, Kind::Busy(None))] {
            services.misbehave(says(status, &long(answer)));
            let (failure, _) = failure_of(writer.summarize(&talk(), 32_000).await);
            assert_eq!(kind(&failure), expected, "{service} {status}");
        }
    }
}

/// It is not the time that makes an answer bad.
#[tokio::test]
async fn an_answer_that_takes_long_is_one() {
    let services = PretendServices::start().await;
    let late = || [Misbehaviour::Late(SHORT)];
    for service in SPEECH {
        services.misbehave(late());
        let written = service(&services.url, PATIENCE)
            .write(short_sound(), &[])
            .await;
        assert_eq!(text(&written.unwrap()), "いち。");
    }
    for (service, ..) in MODELS {
        services.misbehave(late());
        let writer = writer(service, &services.url, PATIENCE);
        let (answer, _) = writer.summarize(&talk(), 32_000).await;
        assert!(answer.is_ok(), "{service}: {answer:?}");
    }
}

/// Only then is it sure that nobody has worked on it.
#[tokio::test]
async fn whoever_cannot_be_reached_is_busy() {
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", nobody.local_addr().unwrap());
    drop(nobody);
    for service in SPEECH {
        let service = service(&url, PATIENCE);
        let failure = service.write(short_sound(), &[]).await.unwrap_err();
        assert_eq!(kind(&failure), Kind::Busy(None), "{failure:?}");
    }
    let failure = elevenlabs(&url, PATIENCE).forget("abc").await.unwrap_err();
    assert_eq!(kind(&failure), Kind::Busy(None));
    for (service, ..) in MODELS {
        let writer = writer(service, &url, PATIENCE);
        let failure = writer.count(&talk()).await.unwrap_err();
        assert_eq!(kind(&failure), Kind::Busy(None), "{service}: {failure:?}");
        let (failure, units) = failure_of(writer.summarize(&talk(), 32_000).await);
        assert_eq!((kind(&failure), units), (Kind::Busy(None), None));
    }
}

#[tokio::test]
async fn what_elevenlabs_keeps_is_deleted_there() {
    let services = PretendServices::start().await;
    let service = elevenlabs(&services.url, PATIENCE);
    let written = service.write(short_sound(), &[]).await.unwrap();
    let kept = written.kept.unwrap();
    assert_eq!(services.kept(), [&*kept]);
    services.misbehave_at(Wanted::Deleting, status(500, Some(7)));
    let failure = service.forget(&kept).await.unwrap_err();
    assert_eq!(kind(&failure), Kind::Later(Some(7)));
    assert_eq!(services.asked().len(), 2);
    assert_eq!(services.kept(), [&*kept]);
    // The second time it has nothing of that, and that is fine.
    for _ in 0..2 {
        assert_eq!(service.forget(&kept).await, Ok(()));
        assert_eq!(services.kept(), [""; 0]);
    }
    let asked = services.asked().pop().unwrap();
    let address = format!("/v1/speech-to-text/transcripts/{kept}");
    assert_eq!(
        (asked.method.as_str(), asked.uri.path()),
        ("DELETE", &*address)
    );
    assert_eq!(asked.headers["xi-api-key"], SPEECH_KEY);
    assert_eq!((asked.complaint, asked.uri.query()), (None, None));
    // Another refusal is one, and nobody is led to another address with the key.
    for number in [401, 303, 307] {
        let before = services.asked().len();
        services.misbehave(status(number, None));
        let failure = service.forget("another").await.unwrap_err();
        assert_eq!(kind(&failure), Kind::Refused, "{number}");
        assert_eq!(services.asked().len(), before + 1, "{number}");
    }

    // The other one keeps nothing, so nobody asks it.
    let before = services.asked().len();
    assert_eq!(azure(&services.url, PATIENCE).forget("abc").await, Ok(()));
    assert_eq!(services.asked().len(), before);
}

/// Written out once more, because Anthropic keeps it for a day and every change makes a new one.
fn expected_schema() -> Value {
    let (text, line) = (json!({"type": "string"}), json!({"type": "integer"}));
    let list = |required: Value, properties: Value| {
        json!({"type": "array", "items": {
            "type": "object", "additionalProperties": false, "required": required, "properties": properties
        }})
    };
    json!({
        "type": "object", "additionalProperties": false,
        "required": ["overview", "topics", "mentions", "decisions", "actions"],
        "properties": {
            "overview": text,
            "topics": list(json!(["title", "text", "line"]), json!({"title": text, "text": text, "line": line})),
            "mentions": list(json!(["name", "note", "line"]), json!({"name": text, "note": text, "line": line})),
            "decisions": list(json!(["text", "line"]), json!({"text": text, "line": line})),
            "actions": list(
                json!(["text", "who", "line"]),
                json!({"text": text, "who": {"type": ["string", "null"]}, "line": line})
            )
        }
    })
}

/// Whoever makes the summary has no use for what kind of machine this server runs on.
fn says_nothing_of_the_machine(asked: &Asked) {
    let names = asked.headers.keys().map(|name| name.as_str());
    let of_the_machine = ["-os", "-arch", "-runtime", "-runtime-version"];
    let told: Vec<&str> = names
        .filter(|name| of_the_machine.iter().any(|end| name.ends_with(end)))
        .collect();
    assert_eq!(told, [""; 0]);
    let values = asked.headers.values();
    let values: Vec<_> = values
        .map(|value| String::from_utf8_lossy(value.as_bytes()).to_lowercase())
        .collect();
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let has = |what: &str| values.iter().any(|value| value.contains(what));
    assert!(!has(os) && !has(arch) && !has("arm64"), "{values:?}");
}

#[tokio::test]
async fn claude_gets_the_same_request_to_count_and_to_answer() {
    let output = json!({
        "effort": "medium",
        "format": {"type": "json_schema", "schema": expected_schema()}
    });
    let shared = |request: &Value| {
        assert_eq!(request["model"], "claude-opus-5-6");
        assert_eq!(request["system"], SYSTEM);
        assert_eq!(request["output_config"], output);
        let messages = request["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], "user");
        let content = &messages[0]["content"];
        let text = content.as_str().or(content[0]["text"].as_str());
        assert_eq!(text, Some(&*question(&talk())));
        // No word of a talk stands anywhere else.
        let mut rest = request.clone();
        rest["messages"].take();
        let rest = rest.to_string();
        for word in ["公開", "3723", "1:02:03", "こんばんは"] {
            assert!(!rest.contains(word), "{rest}");
        }
    };
    let names = |request: &Value| {
        let mut names: Vec<String> = request.as_object().unwrap().keys().cloned().collect();
        names.sort();
        names
    };
    let services = PretendServices::start().await;
    let claude = claude(&services.url, PATIENCE);
    let tokens = claude.count(&talk()).await.unwrap();
    assert_eq!(
        tokens as usize,
        SYSTEM.chars().count() + question(&talk()).chars().count()
    );
    let asked = only_one(&services, "authorization", SUMMARY_KEY);
    assert_eq!(
        (asked.method.as_str(), asked.uri.path()),
        ("POST", "/v1/messages/count_tokens")
    );
    says_nothing_of_the_machine(&asked);
    let request = asked.json();
    shared(&request);
    assert_eq!(
        names(&request),
        ["messages", "model", "output_config", "system"]
    );

    let services = PretendServices::start().await;
    let claude = self::claude(&services.url, PATIENCE);
    let (answer, _) = claude.summarize(&talk(), 32_000).await;
    assert!(answer.is_ok(), "{answer:?}");
    let asked = only_one(&services, "authorization", SUMMARY_KEY);
    assert_eq!(
        (asked.method.as_str(), asked.uri.path()),
        ("POST", "/v1/messages")
    );
    assert_eq!(
        asked.headers["anthropic-beta"],
        "server-side-fallback-2026-07-01"
    );
    says_nothing_of_the_machine(&asked);
    let request = asked.json();
    shared(&request);
    let expected = [
        "fallbacks",
        "max_tokens",
        "messages",
        "model",
        "output_config",
        "stream",
        "system",
    ];
    assert_eq!(names(&request), expected);
    let own = [
        &request["max_tokens"],
        &request["fallbacks"],
        &request["stream"],
    ];
    assert_eq!(own, [&json!(32_000), &json!("default"), &json!(true)]);
}

/// Without a crate that adds something, every header can be named.
fn has_only(asked: &Asked, expected: [&str; 5]) {
    let names = asked.headers.keys().map(|name| name.as_str());
    // It is there or not, depending on what other programs of the workspace want of the same crate.
    let mut names: Vec<&str> = names.filter(|name| *name != "accept-encoding").collect();
    names.sort_unstable();
    assert_eq!(names, expected);
}

/// All that we send of a talk, as each of them counts it in the tests.
fn tokens_of(talk: &Talk) -> u64 {
    (SYSTEM.chars().count() + question(talk).chars().count()) as u64
}

#[tokio::test]
async fn openai_gets_the_requests_of_its_pages() {
    let services = PretendServices::start().await;
    let openai = writer("openai", &services.url, PATIENCE);
    // This number is exact there, so nothing is added.
    assert_eq!(openai.count(&talk()).await, Ok(tokens_of(&talk())));
    let asked = only_one(&services, "authorization", SUMMARY_KEY);
    assert_eq!(
        (asked.method.as_str(), &*asked.uri.to_string()),
        ("POST", "/v1/responses/input_tokens")
    );
    let headers = [
        "accept",
        "authorization",
        "content-length",
        "content-type",
        "host",
    ];
    has_only(&asked, headers);
    let format = json!({
        "type": "json_schema", "name": "summary", "strict": true, "schema": expected_schema()
    });
    let mut expected = json!({
        "model": "gpt-6.2-sol", "instructions": SYSTEM, "input": question(&talk()),
        "reasoning": {"effort": "medium"}, "text": {"format": format}
    });
    assert_eq!(asked.json(), expected);

    let services = PretendServices::start().await;
    let openai = writer("openai", &services.url, PATIENCE);
    let (answer, _) = openai.summarize(&talk(), 32_000).await;
    assert!(answer.is_ok(), "{answer:?}");
    let asked = only_one(&services, "authorization", SUMMARY_KEY);
    assert_eq!(
        (asked.method.as_str(), &*asked.uri.to_string()),
        ("POST", "/v1/responses")
    );
    has_only(&asked, headers);
    let key = format!("Bearer {SUMMARY_KEY}");
    assert_eq!(asked.headers["authorization"], &*key);
    expected["max_output_tokens"] = json!(32_000);
    // It keeps no answer, and nothing that we have sent is written into a cache.
    expected["store"] = json!(false);
    expected["prompt_cache_options"] = json!({"mode": "explicit"});
    assert_eq!(asked.json(), expected);
}

#[tokio::test]
async fn google_gets_the_requests_of_its_pages() {
    let services = PretendServices::start().await;
    let google = writer("google", &services.url, PATIENCE);
    let counted = google.count(&talk()).await.unwrap();
    let asked = only_one(&services, "x-goog-api-key", SUMMARY_KEY);
    assert_eq!(
        (asked.method.as_str(), &*asked.uri.to_string()),
        ("POST", "/v1/models/gemini-helium:countTokens")
    );
    let headers = [
        "accept",
        "content-length",
        "content-type",
        "host",
        "x-goog-api-key",
    ];
    has_only(&asked, headers);
    let request = asked.json();
    let schema = request["contents"][0]["parts"][1]["text"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(schema).unwrap(),
        expected_schema()
    );
    let parts = json!([{"text": SYSTEM}, {"text": schema}, {"text": question(&talk())}]);
    let expected = json!({"contents": [{"role": "user", "parts": parts}]});
    assert_eq!(request, expected);
    // It counts texts, and no interaction, so there is some room for what it adds.
    let texts = tokens_of(&talk()) + schema.chars().count() as u64;
    assert_eq!(counted, texts + texts / 20 + 1_000);

    let services = PretendServices::start().await;
    let google = writer("google", &services.url, PATIENCE);
    let (answer, _) = google.summarize(&talk(), 32_000).await;
    assert!(answer.is_ok(), "{answer:?}");
    let asked = only_one(&services, "x-goog-api-key", SUMMARY_KEY);
    assert_eq!(
        (asked.method.as_str(), &*asked.uri.to_string()),
        ("POST", "/v1/interactions")
    );
    has_only(&asked, headers);
    // It keeps no interaction, and nothing that we have sent is written into a cache.
    let expected = json!({
        "model": "gemini-helium", "system_instruction": SYSTEM, "input": question(&talk()),
        "generation_config": {"max_output_tokens": 32_000, "thinking_level": "medium"},
        "response_format": {
            "type": "text", "mime_type": "application/json", "schema": expected_schema()
        },
        "store": false, "cache_control": {"mode": "off"}
    });
    assert_eq!(asked.json(), expected);
}

/// And not the usual one, neither to count nor to answer.
#[tokio::test]
async fn the_model_of_the_settings_is_asked() {
    for (service, model) in [
        ("anthropic", "claude-sonnet-5-6"),
        ("openai", "gpt-6.3-astra"),
        ("google", "gemini-4-neon"),
    ] {
        let services = PretendServices::start().await;
        let settings = settings("elevenlabs", service, &services.url).summary;
        let mut settings = settings.unwrap();
        settings.model = model.into();
        let writer = Writer::new(&settings).unwrap().with_patience(PATIENCE);
        writer.count(&talk()).await.unwrap();
        let (answer, _) = writer.summarize(&talk(), 32_000).await;
        assert_eq!(answer.unwrap().model, model);
        let asked = services.asked();
        let [counting, summary] = &asked[..] else {
            panic!("{asked:?}");
        };
        match service {
            // There it stands in the address.
            "google" => {
                let address = format!("/v1/models/{model}:countTokens");
                assert_eq!(counting.uri.path(), address);
            }
            _ => assert_eq!(counting.json()["model"], model),
        }
        assert_eq!(summary.json()["model"], model);
    }
}

#[tokio::test]
async fn a_summary_is_worked_out_from_the_lines() {
    let services = PretendServices::start().await;
    for (service, name, usual_model) in MODELS {
        let writer = writer(service, &services.url, PATIENCE);
        assert_eq!((writer.id(), writer.name()), (service, name));
        let (answer, units) = writer.summarize(&talk(), 64_000).await;
        let Answered { draft, model } = answer.unwrap();
        assert_eq!(model, usual_model);
        // What the model has thought is in it, wherever the provider says it.
        let expected = Units(tokens_of(&talk()) + 5 * WRITTEN_TOKENS);
        assert_eq!(units, Some(expected), "{service}");
        let request = services.asked().pop().unwrap().json();
        let max_tokens = match service {
            "anthropic" => &request["max_tokens"],
            "openai" => &request["max_output_tokens"],
            _ => &request["generation_config"]["max_output_tokens"],
        };
        assert_eq!(max_tokens, 64_000);
        let summary = checked(draft, &talk(), UnixMillis(7));
        assert_eq!(summary.overview, "2人が3行を話しました。");
        let topics: Vec<_> = (summary.topics.iter())
            .map(|topic| (&*topic.title, &*topic.text, topic.start_ms))
            .collect();
        let expected = [
            ("参加者Aの話", "こんばんは。", Some(3_000)),
            ("参加者Bの話", "本を読みました。", Some(5_000)),
            ("どこにもない話", "その行はありません。", None),
        ];
        assert_eq!(topics, expected);
        let actions: Vec<_> = (summary.actions.iter())
            .map(|action| (action.who.as_deref(), action.start_ms))
            .collect();
        assert_eq!(
            actions,
            [(Some("参加者A"), Some(9_000)), (None, Some(9_000))]
        );
    }
}

const OF_OPENAI: &str = include_str!("answers/openai-summary.json");
const OF_GOOGLE: &str = include_str!("answers/google-summary.json");

/// What a model has thought and what it says on the way are no part of it.
#[tokio::test]
async fn the_answers_of_openai_and_google_are_read() {
    let services = PretendServices::start().await;
    for (service, answer, model, expected) in [
        (
            "openai",
            OF_OPENAI,
            "gpt-6.2-sol",
            Tokens {
                read: 535,
                written: 264,
            },
        ),
        // Here the thinking and what tools have read are numbers of their own.
        (
            "google",
            OF_GOOGLE,
            "gemini-helium",
            Tokens {
                read: 530 + 5,
                written: 84 + 180,
            },
        ),
    ] {
        let writer = writer(service, &services.url, PATIENCE);
        services.misbehave(says(200, &answer.replace(model, "one-that-has-answered")));
        let (answered, tokens) = writer.ask(&talk(), 32_000).await;
        let answered = answered.unwrap();
        assert_eq!(answered.model, "one-that-has-answered");
        assert_eq!(answered.draft.overview, "本の話をしました。");
        assert_eq!(answered.draft.topics[0].title, "田んぼの本");
        assert_eq!(tokens, Some(expected), "{service}");
        assert_eq!(expected.units(), Units(535 + 5 * 264));

        // Nobody knows then what is billed, so what was reserved goes on to count.
        services.misbehave(says(200, &answer.replace("\"usage\"", "\"other\"")));
        let (answered, tokens) = writer.ask(&talk(), 32_000).await;
        assert_eq!((answered.is_ok(), tokens), (true, None), "{service}");
    }
}

/// Each of them has the whole text of a summary, and it counts for nothing.
#[tokio::test]
async fn only_an_answer_that_the_model_has_ended_counts() {
    let services = PretendServices::start().await;
    let claude = claude(&services.url, PATIENCE);
    let billed = Some(Units(
        claude.count(&talk()).await.unwrap() + 5 * WRITTEN_TOKENS,
    ));
    for (how, expected) in [
        (Misbehaviour::Refusal, SummaryFailure::Declined),
        (Misbehaviour::MaxTokens, SummaryFailure::TooShort),
        (
            Misbehaviour::SchemaEnforcementFailed,
            SummaryFailure::Unusable("schema_enforcement_failed"),
        ),
    ] {
        let before = services.asked().len();
        services.misbehave([how]);
        let answer = claude.summarize(&talk(), 32_000).await;
        // It was billed all the same.
        assert_eq!(answer, (Err(expected), billed));
        assert_eq!(services.asked().len(), before + 1);
    }

    let fine = include_str!("answers/claude-summary.sse");
    for reason in [
        "null",
        "\"stop_sequence\"",
        "\"tool_use\"",
        "\"pause_turn\"",
        "\"model_context_window_exceeded\"",
        "\"something_new\"",
    ] {
        services.misbehave(says(200, &fine.replace("\"end_turn\"", reason)));
        let (answer, units) = claude.summarize(&talk(), 32_000).await;
        let expected = Err(SummaryFailure::Unusable("another stop reason"));
        assert_eq!(answer, expected, "{reason}");
        assert_eq!(units, Some(Units(535 + 5 * 264)), "{reason}");
    }
    // Ended, and in another form.
    services.misbehave(says(200, &fine.replace("overview", "summary")));
    let (answer, units) = claude.summarize(&talk(), 32_000).await;
    assert_eq!(
        answer,
        Err(SummaryFailure::Unusable("not in the form of the schema"))
    );
    assert_eq!(units, Some(Units(535 + 5 * 264)));
}

/// The same for the other two. What has completed is an answer, and everything else has a reason of its own.
#[tokio::test]
async fn only_what_openai_and_google_have_completed_counts() {
    use SummaryFailure::{Declined, TooShort, Unusable};
    let services = PretendServices::start().await;
    for service in ["openai", "google"] {
        let writer = writer(service, &services.url, PATIENCE);
        let billed = Some(Units(tokens_of(&talk()) + 5 * WRITTEN_TOKENS));
        for (how, expected) in [
            (Misbehaviour::Refusal, Declined),
            (Misbehaviour::MaxTokens, TooShort),
        ] {
            let before = services.asked().len();
            services.misbehave([how]);
            let answer = writer.summarize(&talk(), 32_000).await;
            assert_eq!(answer, (Err(expected), billed), "{service}");
            assert_eq!(services.asked().len(), before + 1);
        }
    }

    let other_status = || Err(Unusable("another status"));
    let not_the_form = || Err(Unusable("not in the form of the schema"));
    let billed = Some(Units(535 + 5 * 264));
    let openai = writer("openai", &services.url, PATIENCE);
    let with = |status: &str, reason: &str| {
        // The first one is that of the whole answer.
        let answer = OF_OPENAI.replacen("completed\",", &format!("{status}\","), 1);
        let reason = format!("\"incomplete_details\": {reason}");
        answer.replace("\"incomplete_details\": null", &reason)
    };
    for (answer, expected) in [
        (
            with("incomplete", "{\"reason\": \"max_output_tokens\"}"),
            Err(TooShort),
        ),
        (
            with("incomplete", "{\"reason\": \"content_filter\"}"),
            Err(Declined),
        ),
        (
            with("incomplete", "{\"reason\": \"something_new\"}"),
            other_status(),
        ),
        (with("incomplete", "null"), other_status()),
        (with("in_progress", "null"), other_status()),
        (with("cancelled", "null"), other_status()),
        (with("something_new", "null"), other_status()),
        // Its page does not promise that there is one.
        (
            OF_OPENAI.replacen("\"status\"", "\"other\"", 1),
            other_status(),
        ),
        (OF_OPENAI.replace("overview", "summary"), not_the_form()),
        (OF_OPENAI.replace("output_text", "new_text"), not_the_form()),
        (
            OF_OPENAI.replace("final_answer", "commentary"),
            not_the_form(),
        ),
    ] {
        services.misbehave(says(200, &answer));
        let answered = openai.summarize(&talk(), 32_000).await;
        assert_eq!(answered, (expected, billed), "{answer}");
    }

    let google = writer("google", &services.url, PATIENCE);
    let with = |status: &str| OF_GOOGLE.replace("completed", status);
    for (answer, expected) in [
        (with("incomplete"), Err(TooShort)),
        // It has written as much as fits into one answer of this model.
        (with("requires_continuation"), Err(TooShort)),
        (with("requires_action"), other_status()),
        (with("in_progress"), other_status()),
        (with("cancelled"), other_status()),
        (with("something_new"), other_status()),
        (OF_GOOGLE.replace("overview", "summary"), not_the_form()),
        (
            OF_GOOGLE.replace("model_output", "new_output"),
            not_the_form(),
        ),
    ] {
        services.misbehave(says(200, &answer));
        let answered = google.summarize(&talk(), 32_000).await;
        assert_eq!(answered, (expected, billed), "{answer}");
    }
}

/// Then it is the talk, and to try it again would change nothing. Or it is something else, and has the end that it has with
/// a status of its own.
#[tokio::test]
async fn openai_and_google_say_in_an_answer_why_they_have_failed() {
    let services = PretendServices::start().await;
    let of_openai = |code: &str| {
        let error = format!("\"error\": {{\"code\": \"{code}\", \"message\": \"秘密\"}}");
        let answer = OF_OPENAI.replacen("completed\",", "failed\",", 1);
        answer.replace("\"error\": null", &error)
    };
    let of_google = |status: &str, code: &str| {
        let errors =
            format!("\"errors\": [{{\"code\": \"{code}\", \"message\": \"秘密\"}}], \"steps\"");
        let answer = OF_GOOGLE.replace("completed", status);
        answer.replace("\"steps\"", &errors)
    };
    let billed = Some(Units(535 + 5 * 264));
    for (service, answer, expected) in [
        ("openai", of_openai("server_error"), Kind::Later(None)),
        (
            "openai",
            of_openai("rate_limit_exceeded"),
            Kind::Later(None),
        ),
        ("openai", of_openai("something_new"), Kind::Later(None)),
        ("openai", of_openai("insufficient_quota"), Kind::Limit),
        (
            "openai",
            of_openai("data_residency_mismatch"),
            Kind::Refused,
        ),
        (
            "google",
            of_google("failed", "api_error"),
            Kind::Later(None),
        ),
        ("google", of_google("failed", ""), Kind::Later(None)),
        ("google", of_google("failed", "quota_exceeded"), Kind::Limit),
    ] {
        services.misbehave(says(200, &answer));
        let writer = writer(service, &services.url, PATIENCE);
        let (failure, units) = failure_of(writer.summarize(&talk(), 32_000).await);
        assert_eq!((kind(&failure), units), (expected, billed), "{answer}");
        assert!(said(&failure).contains("秘密"), "{}", said(&failure));
    }

    let error = |code: &str| {
        let code = code.to_owned();
        [Misbehaviour::Says {
            status: 400,
            body: json!({"error": {"code": code, "message": "a"}}).to_string(),
        }]
    };
    for (service, how, units) in [
        ("openai", says(200, &of_openai("invalid_prompt")), billed),
        ("openai", says(200, &of_openai("bio_policy")), billed),
        ("openai", error("invalid_prompt"), None),
        ("openai", error("misalignment_policy_violation"), None),
        (
            "google",
            says(200, &of_google("failed", "prohibited_content")),
            billed,
        ),
        // One page has an address there, and none says which status stands beside it.
        (
            "google",
            says(
                200,
                &of_google("incomplete", "https://example.com/errors/safety"),
            ),
            billed,
        ),
        ("google", error("content_blocked"), Some(Units(0))),
        ("google", error("jailbreak"), Some(Units(0))),
    ] {
        services.misbehave(how.clone());
        let writer = writer(service, &services.url, PATIENCE);
        let answer = writer.summarize(&talk(), 32_000).await;
        assert_eq!(answer, (Err(SummaryFailure::Declined), units), "{how:?}");
    }
}

#[tokio::test]
async fn whoever_answers_for_another_one_is_named_and_both_are_paid() {
    let services = PretendServices::start().await;
    let claude = claude(&services.url, PATIENCE);
    let tokens = claude.count(&talk()).await.unwrap();
    services.misbehave([Misbehaviour::AnotherModel]);
    let (answer, units) = claude.summarize(&talk(), 32_000).await;
    assert_eq!(answer.unwrap().model, ANOTHER_MODEL);
    assert_eq!(units, Some(Units(2 * (tokens + 5 * WRITTEN_TOKENS))));

    // The first one had begun to write, and what it wrote is no part of the answer.
    services.misbehave(says(
        200,
        include_str!("answers/claude-fallback-partway.sse"),
    ));
    let (answer, used) = claude.ask(&talk(), 32_000).await;
    let answer = answer.unwrap();
    assert_eq!(
        (&*answer.model, &*answer.draft.overview),
        (ANOTHER_MODEL, "本の話をしました。")
    );
    let expected = Tokens {
        read: 535 + 3 + 4 + 412,
        written: 12 + 264,
    };
    assert_eq!(used, Some(expected));
    assert_eq!(expected.units(), Units(954 + 5 * 276));
}

/// The answer began with 200, so the model has worked on it, and nothing is given back.
#[tokio::test]
async fn an_error_in_the_middle_of_an_answer_is_none_of_the_beginning() {
    let services = PretendServices::start().await;
    let claude = claude(&services.url, PATIENCE);
    let overloaded = include_str!("answers/claude-overloaded.sse");
    for (error, expected) in [
        ("overloaded_error", Kind::Later(None)),
        ("api_error", Kind::Later(None)),
        ("rate_limit_error", Kind::Later(None)),
        ("something_new", Kind::Later(None)),
        ("billing_error", Kind::Limit),
        ("invalid_request_error", Kind::Never),
    ] {
        let before = services.asked().len();
        services.misbehave(says(200, &overloaded.replace("overloaded_error", error)));
        let (failure, units) = failure_of(claude.summarize(&talk(), 32_000).await);
        assert_eq!((kind(&failure), units), (expected, None), "{error}");
        assert_eq!(services.asked().len(), before + 1, "{error}");
    }
}

/// Without that a mistake in a request would be found by the first operator who pays.
#[tokio::test]
async fn the_pretend_services_are_strict() {
    let services = PretendServices::start().await;
    let client = reqwest::Client::new();
    let speech = format!("{}/v1/speech-to-text", services.url);
    let messages = format!("{}/v1/messages", services.url);
    let form = || reqwest::multipart::Form::new().text("model_id", "scribe_v3");
    let requests = [
        client.post(&speech).multipart(form()),
        client
            .post(&speech)
            .header("xi-api-key", "key")
            .multipart(form()),
        client
            .post(&speech)
            .header("authorization", "key")
            .multipart(form()),
        client
            .post(&messages)
            .header("x-api-key", "key")
            .json(&json!({"model": "claude-opus-5-6"})),
        client.get(&messages),
    ];
    for (request, expected) in requests.into_iter().zip([
        "no key in xi-api-key",
        "file_format is not pcm_s16le_16, once",
        "no key in xi-api-key",
        "no anthropic-version",
        "no such address",
    ]) {
        assert_eq!(request.send().await.unwrap().status(), 400);
        let asked = services.asked().pop().unwrap();
        assert_eq!(asked.complaint.as_deref(), Some(expected));
    }

    // One thing is wrong in each of these, and everything else as we send it.
    let openai = json!({
        "model": "gpt-6.2-sol", "instructions": "a", "input": question(&talk()),
        "reasoning": {"effort": "medium"},
        "text": {"format": {
            "type": "json_schema", "name": "summary", "strict": true, "schema": expected_schema()
        }},
        "max_output_tokens": 32_000, "store": false, "prompt_cache_options": {"mode": "explicit"}
    });
    let google = json!({
        "model": "gemini-helium", "system_instruction": "a", "input": question(&talk()),
        "generation_config": {"max_output_tokens": 32_000, "thinking_level": "medium"},
        "response_format": {
            "type": "text", "mime_type": "application/json", "schema": expected_schema()
        },
        "store": false, "cache_control": {"mode": "off"}
    });
    let bearer = ("authorization", "Bearer key");
    let goog = ("x-goog-api-key", "key");
    let responses = ("/v1/responses", bearer, &openai);
    let interactions = ("/v1/interactions", goog, &google);
    let with = |request: &Value, name: &str, value: Value| {
        let mut request = request.clone();
        request[name] = value;
        request
    };
    for ((path, (header, key), request), name, value, expected) in [
        (responses, "", Value::Null, None),
        (
            ("/v1/responses", goog, &openai),
            "",
            Value::Null,
            Some("no key in authorization"),
        ),
        (
            ("/v1/responses", ("authorization", "key"), &openai),
            "",
            Value::Null,
            Some("a key without Bearer"),
        ),
        (responses, "store", json!(true), Some("store is not false")),
        (
            responses,
            "temperature",
            json!(1),
            Some("an unknown field: [\"temperature\"]"),
        ),
        // To count it is another request.
        (
            ("/v1/responses/input_tokens", bearer, &openai),
            "",
            Value::Null,
            Some("an unknown field: [\"max_output_tokens\", \"prompt_cache_options\", \"store\"]"),
        ),
        (interactions, "", Value::Null, None),
        (
            ("/v1/interactions", bearer, &google),
            "",
            Value::Null,
            Some("no key in x-goog-api-key"),
        ),
        (
            ("/v1/interactions?key=key", goog, &google),
            "",
            Value::Null,
            Some("something behind the address"),
        ),
        (
            interactions,
            "store",
            json!(true),
            Some("store is not false"),
        ),
        (
            interactions,
            "stream",
            json!(true),
            Some("an unknown field: [\"stream\"]"),
        ),
        (
            ("/v1beta/interactions", goog, &google),
            "",
            Value::Null,
            Some("no such address"),
        ),
        (
            ("/v1/models/gemini-helium:countTokens", goog, &google),
            "",
            Value::Null,
            Some("no contents"),
        ),
    ] {
        let request = match name {
            "" => request.clone(),
            name => with(request, name, value),
        };
        let asked = client.post(format!("{}{path}", services.url));
        let asked = asked.header(header, key).json(&request);
        let is_ok = asked.send().await.unwrap().status().is_success();
        let complaint = services.asked().pop().unwrap().complaint;
        assert_eq!(complaint.as_deref(), expected, "{path} {name}");
        assert_eq!(is_ok, expected.is_none(), "{path} {name}");
    }
}

/// A recording of the first person: three seconds, a pause, and two more.
fn recording(folder: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(folder.join("participant-1.wav"), spec).unwrap();
    for sample in VOICES[0].speaks(12., &[(1.5, 4.5), (8.5, 10.5)]) {
        wav.write_sample(sample).unwrap();
    }
    wav.finalize().unwrap();
}

fn variables(service: &str, services: &PretendServices) -> [(&'static str, String); 5] {
    [
        ("SPEECH_SERVICE", service.to_owned()),
        ("SPEECH_KEY", SPEECH_KEY.to_owned()),
        ("SPEECH_URL", services.url.clone()),
        ("SUMMARY_KEY", SUMMARY_KEY.to_owned()),
        ("SUMMARY_URL", services.url.clone()),
    ]
}

/// With a summary by this one. Without the setting, as before there was one, it is Anthropic.
fn with_summary_by(
    service: &str,
    variables: &[(&'static str, String)],
) -> Vec<(&'static str, String)> {
    [variables, &[("SUMMARY_SERVICE", service.to_owned())]].concat()
}

/// In this folder, with nothing in the environment but these variables. It has no database.
async fn run(folder: &Path, arguments: &[&str], variables: &[(&str, String)]) -> Output {
    let mut program = program_in(folder);
    program.env_clear().args(arguments);
    program.envs(variables.iter().map(|(name, value)| (*name, value)));
    program.output().await.unwrap()
}

fn told(output: &Output) -> (bool, String, String) {
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    let (out, error) = (text(&output.stdout), text(&output.stderr));
    for key in [SPEECH_KEY, SUMMARY_KEY] {
        assert!(!out.contains(key) && !error.contains(key), "{out}{error}");
    }
    (output.status.success(), out, error)
}

const TRANSCRIPT: &str = "0:00:01-0:00:04 いち、に、さん。\n0:00:08-0:00:10 いち、に。\n";

#[tokio::test]
async fn speech_test_prints_what_was_said_and_leaves_nothing_there() {
    let folder = tempfile::tempdir().unwrap();
    recording(folder.path());
    for (service, name) in [("elevenlabs", "ElevenLabs"), ("azure", "Microsoft Azure")] {
        let services = PretendServices::start().await;
        let arguments = ["speech-test", "participant-1.wav"];
        let variables = variables(service, &services);
        let (went_well, out, error) = told(&run(folder.path(), &arguments, &variables).await);
        assert!(went_well, "{service}: {out}{error}");
        let rest = out.strip_prefix(TRANSCRIPT).expect(&out);
        assert!(
            rest.contains(&format!("1 request to {name} with 0:00:0")),
            "{out}"
        );
        let end = format!("look into the account at {name} for what this has cost\n");
        assert!(out.ends_with(&end), "{out}");
        assert_eq!(services.kept(), [""; 0]);
        let wanted: Vec<Wanted> = services.asked().iter().map(|asked| asked.wanted).collect();
        match service {
            "elevenlabs" => {
                assert_eq!(wanted, [Wanted::Transcript, Wanted::Deleting]);
                assert!(
                    out.contains("ElevenLabs has deleted what it had kept of this"),
                    "{out}"
                );
            }
            _ => assert_eq!(wanted, [Wanted::AzureTranscript]),
        }
    }
}

#[tokio::test]
async fn speech_test_can_send_terms_along() {
    let folder = tempfile::tempdir().unwrap();
    recording(folder.path());
    let write = |text: &str| std::fs::write(folder.path().join("terms.txt"), text).unwrap();
    let arguments = ["speech-test", "--terms", "terms.txt", "participant-1.wav"];
    for service in ["elevenlabs", "azure"] {
        let services = PretendServices::start().await;
        let variables = variables(service, &services);
        write("参加者A\n\n 田んぼの生き物図鑑\n");
        let output = run(folder.path(), &arguments, &variables).await;
        assert!(told(&output).0, "{output:?}");
        let asked = services.asked().remove(0);
        let fields = asked.fields();
        let sent: Vec<String> = match service {
            "elevenlabs" => (fields.iter())
                .filter(|field| field.name == "keyterms")
                .map(|field| field.text().to_owned())
                .collect(),
            _ => {
                let definition: Value = serde_json::from_slice(&fields[1].body).unwrap();
                serde_json::from_value(definition["phraseList"]["phrases"].clone()).unwrap()
            }
        };
        assert_eq!(sent, terms(), "{service}");

        // A service would refuse it, and whoever has asked it would pay for nothing.
        let before = services.asked().len();
        write("参加者<A>");
        let (went_well, _, error) = told(&run(folder.path(), &arguments, &variables).await);
        assert!(
            !went_well && error.contains("terms.txt does not work"),
            "{error}"
        );
        assert_eq!(services.asked().len(), before, "{service}");
    }
}

#[tokio::test]
async fn speech_test_can_leave_out_the_language() {
    let folder = tempfile::tempdir().unwrap();
    recording(folder.path());
    let services = PretendServices::start().await;
    let arguments = ["speech-test", "--no-language", "participant-1.wav"];
    let output = run(folder.path(), &arguments, &variables("azure", &services)).await;
    assert!(told(&output).0, "{output:?}");
    let definition = services.asked().pop().unwrap().fields().pop().unwrap();
    assert!(
        !definition.text().contains("locales"),
        "{}",
        definition.text()
    );

    // The other one always says it, and whoever wanted something else pays for nothing.
    let services = PretendServices::start().await;
    let output = run(
        folder.path(),
        &arguments,
        &variables("elevenlabs", &services),
    )
    .await;
    let (went_well, _, error) = told(&output);
    assert!(
        !went_well && error.contains("--no-language is there for SPEECH_SERVICE=azure alone"),
        "{error}"
    );
    assert_eq!(services.asked().len(), 0);
}

#[tokio::test]
async fn speech_test_says_what_went_wrong() {
    let folder = tempfile::tempdir().unwrap();
    recording(folder.path());
    let services = PretendServices::start().await;
    let variables = variables("elevenlabs", &services);
    let test = async |file| told(&run(folder.path(), &["speech-test", file], &variables).await);
    for (number, expected) in [
        (
            401,
            "ElevenLabs: it does not take the key or the address. 401",
        ),
        (402, "ElevenLabs: no money or no quota is left there. 402"),
        (
            429,
            "ElevenLabs: it cannot be reached or takes nothing at the moment. 429",
        ),
        (500, "ElevenLabs: something went wrong there. 500"),
        (400, "ElevenLabs: it does not take this request. 400"),
    ] {
        let before = services.asked().len();
        services.misbehave(status(number, None));
        let (went_well, out, error) = test("participant-1.wav").await;
        assert!(!went_well && error.contains(expected), "{number}: {error}");
        assert!(out.contains("for what this has cost"), "{out}");
        assert_eq!(services.asked().len(), before + 1, "{number}");
    }

    // What it has kept stays there if it refuses, and somebody has to know.
    services.misbehave_at(Wanted::Deleting, status(500, None));
    let (went_well, out, error) = test("participant-1.wav").await;
    assert!(!went_well && out.starts_with(TRANSCRIPT), "{out}");
    assert!(
        error.contains("ElevenLabs still has the text of this test"),
        "{error}"
    );

    let before = services.asked().len();
    let silence = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(folder.path().join("silence.wav"), silence).unwrap();
    (0..48_000).for_each(|_| wav.write_sample(0i16).unwrap());
    wav.finalize().unwrap();
    std::fs::write(folder.path().join("letter.txt"), "good evening").unwrap();
    for (file, expected) in [
        (
            "silence.wav",
            "nobody speaks in silence.wav, so nothing was sent",
        ),
        ("letter.txt", "cannot read letter.txt"),
        ("nowhere.wav", "cannot read nowhere.wav"),
    ] {
        let (went_well, _, error) = test(file).await;
        assert!(!went_well && error.contains(expected), "{error}");
    }
    assert_eq!(services.asked().len(), before);
}

#[tokio::test]
async fn summary_test_prints_a_summary_with_its_tokens() {
    let folder = tempfile::tempdir().unwrap();
    let services = PretendServices::start().await;
    let variables = variables("azure", &services);
    let (went_well, out, error) = told(&run(folder.path(), &["summary-test"], &variables).await);
    assert!(went_well, "{out}{error}");
    let asked = services.asked();
    let wanted: Vec<Wanted> = asked.iter().map(|asked| asked.wanted).collect();
    assert_eq!(wanted, [Wanted::CountingTokens, Wanted::Summary]);
    let request = asked[1].json();
    let content = &request["messages"][0]["content"];
    let question = content.as_str().or(content[0]["text"].as_str()).unwrap();
    let tokens = question.chars().count() + SYSTEM.chars().count();
    for expected in [
        "\n要約\n2人が12行を話しました。\n",
        "\n話したこと\n0:00:02 参加者Aの話\n",
        "-:--:-- どこにもない話\n",
        "\n話に出てきたもの\n0:00:02 参加者A: はじめの用語。\n",
        "\n次のアクション\n0:01:04 参加者A: また話す。\n0:01:04 だれかが調べる。\n",
        "\nclaude-opus-5-6 has answered in ",
        &format!("\n{tokens} tokens in, {WRITTEN_TOKENS} tokens out\n"),
        "\nlook into the account at Anthropic for what this has cost\n",
    ] {
        assert!(out.contains(expected), "{expected}: {out}");
    }
    assert!(!out.contains("決定事項"), "{out}");

    // One that somebody has saved.
    let saved = "\u{feff}定例\n2026年12月28日 21:05（1分3秒）\nAI\n\n■ 発言録\n[00:05] 参加者C：図鑑を読みました。\n";
    std::fs::write(folder.path().join("saved.txt"), saved).unwrap();
    services.misbehave_at(Wanted::Summary, [Misbehaviour::AnotherModel]);
    let arguments = ["summary-test", "saved.txt"];
    let (went_well, out, error) = told(&run(folder.path(), &arguments, &variables).await);
    assert!(went_well, "{out}{error}");
    assert!(
        out.contains("0:00:05 参加者Cの話\n図鑑を読みました。\n"),
        "{out}"
    );
    assert!(
        out.contains(&format!("\n{ANOTHER_MODEL} has answered in ")),
        "{out}"
    );
    assert!(
        out.contains(&format!(" tokens in, {} tokens out\n", 2 * WRITTEN_TOKENS)),
        "{out}"
    );

    // Whoever else makes it, it looks the same.
    for (service, name, model) in MODELS {
        let services = PretendServices::start().await;
        let variables = with_summary_by(service, &self::variables("azure", &services));
        let (went_well, out, error) =
            told(&run(folder.path(), &["summary-test"], &variables).await);
        assert!(went_well, "{service}: {out}{error}");
        for expected in [
            "\n要約\n2人が12行を話しました。\n",
            &format!("\n{model} has answered in "),
            &format!("\n{tokens} tokens in, {WRITTEN_TOKENS} tokens out\n"),
        ] {
            assert!(out.contains(expected), "{expected}: {out}");
        }
        let end = format!("look into the account at {name} for what this has cost\n");
        assert!(out.ends_with(&end), "{out}");
        assert_eq!(services.asked().len(), 2);
    }
}

#[tokio::test]
async fn summary_test_says_what_went_wrong() {
    let folder = tempfile::tempdir().unwrap();
    let services = PretendServices::start().await;
    let mut variables = variables("azure", &services).to_vec();
    for (how, expected, was_billed) in [
        (
            Misbehaviour::Refusal,
            "Anthropic: the model has declined",
            true,
        ),
        (
            Misbehaviour::MaxTokens,
            "Anthropic: the answer was cut off at 32000 tokens",
            true,
        ),
        (
            Misbehaviour::SchemaEnforcementFailed,
            "the answer cannot be used, schema_enforcement_failed",
            true,
        ),
        (
            Misbehaviour::OutOfMoney,
            "Anthropic: no money or no quota is left there. ",
            false,
        ),
    ] {
        let before = services.asked().len();
        services.misbehave_at(Wanted::Summary, [how]);
        let (went_well, out, error) =
            told(&run(folder.path(), &["summary-test"], &variables).await);
        assert!(!went_well && error.contains(expected), "{error}");
        assert_eq!(
            out.contains(" tokens in, 500 tokens out"),
            was_billed,
            "{out}"
        );
        assert_eq!(services.asked().len(), before + 2);
    }

    for (service, how, expected) in [
        (
            "openai",
            Misbehaviour::Refusal,
            "OpenAI: the model has declined",
        ),
        (
            "google",
            Misbehaviour::MaxTokens,
            "Google: the answer was cut off at 32000 tokens",
        ),
        (
            "openai",
            Misbehaviour::OutOfMoney,
            "OpenAI: no money or no quota is left there. 429",
        ),
        (
            "google",
            Misbehaviour::OutOfMoney,
            "Google: no money or no quota is left there. 429",
        ),
        // Such as a model that it does not have.
        (
            "openai",
            Misbehaviour::Status {
                status: 404,
                retry_after: None,
            },
            "OpenAI: it does not take the key, the address or the model. 404",
        ),
    ] {
        services.misbehave_at(Wanted::Summary, [how]);
        let variables = with_summary_by(service, &variables);
        let (went_well, _, error) = told(&run(folder.path(), &["summary-test"], &variables).await);
        assert!(!went_well && error.contains(expected), "{error}");
    }

    // It would cost more than any order of a server can.
    let line = format!("[00:05] 参加者C：{}\n", "あ".repeat(400));
    let saved = format!(
        "定例\n2026年12月28日 21:05（1分3秒）\nAI\n\n■ 発言録\n{}",
        line.repeat(1_000)
    );
    std::fs::write(folder.path().join("long.txt"), saved).unwrap();
    std::fs::write(folder.path().join("letter.txt"), "good evening").unwrap();
    let before = services.asked().len();
    for (file, expected) in [
        ("long.txt", " tokens, and no more than 400000 are sent"),
        (
            "letter.txt",
            "cannot read letter.txt: the file has no part 発言録",
        ),
        ("nowhere.txt", "cannot read nowhere.txt"),
    ] {
        let output = run(folder.path(), &["summary-test", file], &variables).await;
        let (went_well, _, error) = told(&output);
        // A cause stands on a line of its own.
        let error = error.replace("\n\nCaused by:\n    ", ": ");
        assert!(!went_well && error.contains(expected), "{error}");
    }
    let asked = services.asked().split_off(before);
    let wanted: Vec<Wanted> = asked.iter().map(|asked| asked.wanted).collect();
    assert_eq!(wanted, [Wanted::CountingTokens]);

    variables.retain(|(name, _)| *name != "SUMMARY_KEY");
    let (went_well, _, error) = told(&run(folder.path(), &["summary-test"], &variables).await);
    assert!(
        !went_well && error.contains("SUMMARY_KEY is not set"),
        "{error}"
    );
}

/// The key for one service never goes to another one, and nobody pays twice.
#[tokio::test]
async fn a_file_of_settings_takes_the_place_of_everything_else() {
    let folder = tempfile::tempdir().unwrap();
    recording(folder.path());
    let (first, second) = (
        PretendServices::start().await,
        PretendServices::start().await,
    );
    let as_file = |variables: &[(&str, String)]| -> String {
        let lines = variables
            .iter()
            .map(|(name, value)| format!("{name}={value}\n"));
        lines.collect()
    };
    let of_first = variables("elevenlabs", &first);
    // The first one has a summary by Anthropic, and that is nothing for this one.
    let of_second = with_summary_by("openai", &variables("azure", &second));
    let of_second: Vec<(&str, String)> = (of_second.into_iter())
        .map(|(name, value)| (name, value.replace("letmein", "other")))
        .collect();
    let path = folder.path().join(".env.azure");
    std::fs::write(&path, as_file(&of_second)).unwrap();
    for from_env_file in [true, false] {
        for (command, file) in [
            ("speech-test", Some("participant-1.wav")),
            ("summary-test", None),
        ] {
            let mut program = program_in(folder.path());
            program
                .env_clear()
                .args([command, "--settings", ".env.azure"])
                .args(file);
            match from_env_file {
                // program_in has made an empty one.
                true => std::fs::write(folder.path().join(".env"), as_file(&of_first)).unwrap(),
                false => {
                    program.envs(of_first.iter().map(|(name, value)| (*name, value)));
                }
            }
            let (went_well, out, error) = told(&program.output().await.unwrap());
            assert!(went_well, "{command}: {out}{error}");
        }
    }
    assert_eq!(first.asked().len(), 0);
    let asked = second.asked();
    assert_eq!(asked.len(), 6);
    let providers: Vec<Provider> = asked.iter().filter_map(|asked| asked.provider).collect();
    assert_eq!(providers, [Provider::OpenAi; 4]);
    for asked in &asked {
        let key = asked
            .headers
            .get("ocp-apim-subscription-key")
            .or(asked.headers.get("authorization"));
        assert!(
            key.unwrap().to_str().unwrap().contains("other-s"),
            "{asked:?}"
        );
    }

    // Without a file the other ones count.
    let mut program = program_in(folder.path());
    std::fs::write(folder.path().join(".env"), as_file(&of_first)).unwrap();
    let output = program
        .env_clear()
        .arg("summary-test")
        .output()
        .await
        .unwrap();
    assert!(told(&output).0, "{output:?}");
    assert_eq!((first.asked().len(), second.asked().len()), (2, 6));

    // What is missing in it is missing, although the server has it.
    std::fs::write(&path, as_file(&of_second[..3])).unwrap();
    let arguments = ["summary-test", "--settings", ".env.azure"];
    let (went_well, _, error) = told(&run(folder.path(), &arguments, &of_first).await);
    assert!(
        !went_well && error.contains("SUMMARY_KEY is not set"),
        "{error}"
    );
    std::fs::write(&path, as_file(&of_second) + "MAIL_HOST=letmein-mail\n").unwrap();
    let (went_well, _, error) = told(&run(folder.path(), &arguments, &of_first).await);
    assert!(
        !went_well && error.contains("nothing else may stand there"),
        "{error}"
    );
    assert!(!error.contains("letmein"), "{error}");
    assert_eq!((first.asked().len(), second.asked().len()), (2, 6));
}

/// An operator can have a proxy for all programs. There is no https on the way to a service on this computer, so the
/// proxy would read the keys and everything that people have said.
#[tokio::test]
async fn no_proxy_gets_what_is_for_a_service_on_this_computer() {
    let folder = tempfile::tempdir().unwrap();
    recording(folder.path());
    let proxy = PretendServices::start().await;
    let proxies = ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"];
    let proxies = proxies.map(|name| (name, proxy.url.clone()));
    for (service, summary, count) in [
        ("elevenlabs", "anthropic", 2),
        ("azure", "openai", 1),
        ("azure", "google", 1),
    ] {
        let services = PretendServices::start().await;
        let variables = with_summary_by(summary, &variables(service, &services));
        let variables = [&variables[..], &proxies].concat();
        for (arguments, count) in [
            (&["speech-test", "participant-1.wav"][..], count),
            (&["summary-test"], count + 2),
        ] {
            let (went_well, out, error) = told(&run(folder.path(), arguments, &variables).await);
            assert!(went_well, "{service}: {out}{error}");
            assert_eq!(proxy.asked().len(), 0, "{service} {arguments:?}");
            assert_eq!(services.asked().len(), count, "{service} {arguments:?}");
        }
    }
}

/// They need nothing of what the server holds.
#[tokio::test]
async fn both_commands_work_beside_a_server_that_runs() {
    let folder = tempfile::tempdir().unwrap();
    recording(folder.path());
    let services = PretendServices::start().await;
    let variables = variables("elevenlabs", &services);
    let of_server: Vec<(&str, &str)> = variables
        .iter()
        .map(|(name, value)| (*name, &**value))
        .collect();
    let mut server = running_server(folder.path(), &of_server).await;
    until_it_says(server.stdout.take().unwrap(), "listening on http://").await;
    for (arguments, expected) in [
        (&["speech-test", "participant-1.wav"][..], TRANSCRIPT),
        (&["summary-test"], "\n要約\n2人が12行を話しました。\n"),
    ] {
        let (went_well, out, error) = told(&run(folder.path(), arguments, &variables).await);
        assert!(went_well && out.starts_with(expected), "{out}{error}");
    }
    assert_eq!(server.try_wait().unwrap(), None, "it still runs");
    server.kill().await.unwrap();
    assert_eq!(services.kept(), [""; 0]);
}
