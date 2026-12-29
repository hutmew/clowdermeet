//! The speech services and the one for summaries as a small HTTP server of our own on 127.0.0.1. `SPEECH_URL` and
//! `SUMMARY_URL` lead here, and so does `Addresses` for what is set on a page. It passes nothing on.
//!
//! - It is strict: what the page of a service asks for and is not there, or is there and wrong, is 400 with a complaint for
//!   the test.
//! - It hears: everybody in the tests is a tone with pauses, and `VOICES` says who has which. It answers with a word for each
//!   second in which it finds one. A summary is worked out from the lines that it gets, and it is the same one from each of
//!   the providers of models.
//! - It can misbehave. Its messages repeat what it was sent then, as those of a real service can.

use std::collections::{BTreeMap, VecDeque};
use std::convert::Infallible;
use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use clowdermeet_server::transcripts::Addresses;
use futures_util::stream::{self, StreamExt};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

/// Somebody in the tests: a tone of this pitch, and what is heard in its first second, its second one and so on.
pub struct Voice {
    pub hertz: f64,
    pub words: [&'static str; 10],
}

pub const VOICES: [Voice; 4] = [
    Voice {
        hertz: 660.,
        words: [
            "いち",
            "に",
            "さん",
            "し",
            "ご",
            "ろく",
            "しち",
            "はち",
            "きゅう",
            "じゅう",
        ],
    },
    Voice {
        hertz: 1000.,
        words: [
            "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        ],
    },
    Voice {
        hertz: 820.,
        words: [
            "ひとつ",
            "ふたつ",
            "みっつ",
            "よっつ",
            "いつつ",
            "むっつ",
            "ななつ",
            "やっつ",
            "ここのつ",
            "とお",
        ],
    },
    Voice {
        hertz: 440.,
        words: [
            "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix",
        ],
    },
];

impl Voice {
    /// A recording at 48 kHz of so many seconds, in which this one speaks from second to second and nobody else does.
    pub fn speaks(&self, seconds: f64, stretches: &[(f64, f64)]) -> Vec<i16> {
        let samples = 0..(seconds * 48_000.) as u64;
        let sample = |number: u64| {
            let second = number as f64 / 48_000.;
            let speaks = stretches
                .iter()
                .any(|(from, to)| (*from..*to).contains(&second));
            match speaks {
                true => (8_000. * (TAU * self.hertz * second).sin()) as i16,
                false => 0,
            }
        };
        samples.map(sample).collect()
    }

    /// What is written of a stretch of so many seconds.
    pub fn sentence(&self, seconds: usize) -> String {
        let words: Vec<&str> = self.words.iter().copied().cycle().take(seconds).collect();
        match self.has_spaces() {
            true => words.join(", ") + ".",
            false => words.join("、") + "。",
        }
    }

    fn has_spaces(&self) -> bool {
        self.words[0].is_ascii()
    }
}

/// What a request was about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// Of ElevenLabs.
    Transcript,
    /// Of ElevenLabs too.
    Deleting,
    /// Of Azure.
    AzureTranscript,
    /// Whether a key works: ElevenLabs is asked for a transcript that is not there.
    Trying,
    /// The same, and Azure is asked for a list.
    AzureTrying,
    /// Of whoever has a model, and so is the next one.
    CountingTokens,
    Summary,
    /// An address that none of them has.
    Nothing,
}

/// Whose model is asked. Each has addresses of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
    Google,
}

/// A request as it came.
#[derive(Clone, Debug)]
pub struct Asked {
    pub wanted: Wanted,
    /// Of `CountingTokens` and `Summary`.
    pub provider: Option<Provider>,
    pub method: Method,
    pub uri: Uri,
    pub headers: HeaderMap,
    pub body: Bytes,
    /// What was wrong with it. It got 400 then.
    pub complaint: Option<String>,
}

impl Asked {
    /// The fields of a form, in their order. The one with the audio is the last one or the first one.
    pub fn fields(&self) -> Vec<Field> {
        fields(&self.headers, &self.body).unwrap()
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    /// The one that it was sent with, in whichever header.
    pub fn key(&self) -> String {
        let key = KEYS.iter().find_map(|name| self.headers.get(*name));
        let key = key.unwrap().to_str().unwrap();
        key.trim_start_matches("Bearer ").to_owned()
    }
}

/// What the service does with one request in place of its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Misbehaviour {
    /// Such as 401, 402, 422, 429, 500 or 529. With 307 it sends whoever asks to another address.
    Status {
        status: u16,
        retry_after: Option<Duration>,
    },
    /// A status with headers of its own.
    With {
        status: u16,
        headers: Vec<(&'static str, &'static str)>,
    },
    /// 429 because a limit of spending is reached, in the words of the service.
    OutOfMoney,
    /// Exactly this. If it begins like a stream it is one.
    Says {
        status: u16,
        body: String,
    },
    /// Takes the request and never answers.
    Silence,
    /// Its answer, but only after so long.
    Late(Duration),
    /// Begins to answer, and something comes all the time, and never the end.
    Endless,
    /// Breaks off in the middle.
    HalfAnAnswer,
    NoJson,
    /// These five are ends of a summary. The last two are there for Claude alone. This one began well, and says further
    /// down that it has failed.
    Failed,
    Refusal,
    MaxTokens,
    SchemaEnforcementFailed,
    /// Another model answers after the first one has declined, and both are billed.
    AnotherModel,
}

/// The one that answers then.
pub const ANOTHER_MODEL: &str = "claude-opus-4-8";
/// What the summaries here say that they have written, for each attempt, with what the model has thought.
pub const WRITTEN_TOKENS: u64 = 500;
/// So many of them it has thought.
const THOUGHT_TOKENS: u64 = 300;

#[derive(Default)]
struct Notes {
    asked: Mutex<Vec<Asked>>,
    /// Some for a certain kind of request, others for whatever comes.
    next: Mutex<VecDeque<(Option<Wanted>, Misbehaviour)>>,
    /// The transcripts that nobody has had deleted, each with the key that it was made with.
    kept: Mutex<BTreeMap<String, String>>,
}

pub struct PretendServices {
    /// For `SPEECH_URL` and `SUMMARY_URL`.
    pub url: String,
    notes: Arc<Notes>,
    serving: JoinHandle<()>,
}

impl Drop for PretendServices {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

/// For what is set on a page, in a test without these services: nobody is there. So a made-up key and the sound of a test
/// go to no real service, whatever a test forgets.
pub fn nowhere() -> Addresses {
    Addresses::read(|_| Some(NOWHERE.to_owned())).unwrap()
}

pub const NOWHERE: &str = "http://127.0.0.1:1";

impl PretendServices {
    pub async fn start() -> Self {
        let notes = Arc::new(Notes::default());
        // Five minutes of audio are 10 MB.
        let router = Router::new()
            .fallback(answer)
            .layer(DefaultBodyLimit::max(64 << 20))
            .with_state(notes.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let serving = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            url,
            notes,
            serving,
        }
    }

    /// For the next request that nothing else was said about, in this order. One that is wrong gets 400 all the same.
    pub fn misbehave(&self, how: impl IntoIterator<Item = Misbehaviour>) {
        let how = how.into_iter().map(|how| (None, how));
        self.notes.next.lock().unwrap().extend(how);
    }

    /// The same for the next requests of this kind alone.
    pub fn misbehave_at(&self, wanted: Wanted, how: impl IntoIterator<Item = Misbehaviour>) {
        let how = how.into_iter().map(|how| (Some(wanted), how));
        self.notes.next.lock().unwrap().extend(how);
    }

    /// Everything that has come until now.
    pub fn asked(&self) -> Vec<Asked> {
        self.notes.asked.lock().unwrap().clone()
    }

    /// The keys of all requests of this kind, in the order in which they came.
    pub fn keys(&self, wanted: Wanted) -> Vec<String> {
        let asked = self.asked().into_iter();
        let these = asked.filter(|asked| asked.wanted == wanted);
        these.map(|asked| asked.key()).collect()
    }

    /// The ids of the transcripts that ElevenLabs would still have.
    pub fn kept(&self) -> Vec<String> {
        self.notes.kept.lock().unwrap().keys().cloned().collect()
    }
}

/// A request that is as it should be.
enum Order {
    Speech {
        heard: Vec<Stretch>,
        length_ms: usize,
        terms: Vec<String>,
    },
    Deleting(String),
    Reading(String),
    Listing,
    Model {
        model: String,
        /// How many tokens it has. Here each letter is one.
        tokens: u64,
        question: Question,
    },
}

impl Order {
    /// What a service can repeat of it.
    fn echo(&self) -> String {
        match self {
            Self::Speech { terms, .. } => terms.join(" "),
            Self::Deleting(id) | Self::Reading(id) => id.clone(),
            Self::Listing => "the list".into(),
            Self::Model { question, .. } => question.words(),
        }
    }
}

async fn answer(
    State(notes): State<Arc<Notes>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    const TRANSCRIPTS: &str = "/v1/speech-to-text/transcripts/";
    use Provider::{Anthropic, Google, OpenAi};
    let path = uri.path();
    let (wanted, provider) = match (method.as_str(), path) {
        ("POST", "/v1/speech-to-text") => (Wanted::Transcript, None),
        ("DELETE", _) if path.starts_with(TRANSCRIPTS) => (Wanted::Deleting, None),
        ("GET", _) if path.starts_with(TRANSCRIPTS) => (Wanted::Trying, None),
        ("GET", "/speechtotext/transcriptions") => (Wanted::AzureTrying, None),
        ("POST", "/speechtotext/transcriptions:transcribe") => (Wanted::AzureTranscript, None),
        ("POST", "/v1/messages/count_tokens") => (Wanted::CountingTokens, Some(Anthropic)),
        ("POST", "/v1/messages") => (Wanted::Summary, Some(Anthropic)),
        ("POST", "/v1/responses/input_tokens") => (Wanted::CountingTokens, Some(OpenAi)),
        ("POST", "/v1/responses") => (Wanted::Summary, Some(OpenAi)),
        ("POST", "/v1/interactions") => (Wanted::Summary, Some(Google)),
        ("POST", _) if model_to_count(path).is_some() => (Wanted::CountingTokens, Some(Google)),
        _ => (Wanted::Nothing, None),
    };
    let asked = Asked {
        wanted,
        provider,
        method,
        uri: uri.clone(),
        headers: headers.clone(),
        body: body.clone(),
        complaint: None,
    };
    let number = {
        let mut all = notes.asked.lock().unwrap();
        all.push(asked);
        all.len() - 1
    };
    // To hear takes a while.
    let order = tokio::task::spawn_blocking(move || match wanted {
        Wanted::Transcript => for_elevenlabs(&headers, &body),
        Wanted::Deleting => {
            let id = uri.path().strip_prefix(TRANSCRIPTS).unwrap_or_default();
            has_key(&headers, "xi-api-key").map(|()| Order::Deleting(id.to_owned()))
        }
        Wanted::AzureTranscript => for_azure(&uri, &headers, &body),
        Wanted::Trying => {
            let id = uri.path().strip_prefix(TRANSCRIPTS).unwrap_or_default();
            // Nobody has to read a real one to know whether a key works.
            let has_key = |()| has_key(&headers, "xi-api-key");
            let asked = is(id == "none", "a transcript that could be there").and_then(has_key);
            asked.map(|()| Order::Reading(id.to_owned()))
        }
        Wanted::AzureTrying => {
            let is_short = uri.query() == Some("top=1&api-version=2025-10-15");
            let has_key = |()| has_key(&headers, "ocp-apim-subscription-key");
            let listed = is(is_short, "another list").and_then(has_key);
            listed.map(|()| Order::Listing)
        }
        Wanted::CountingTokens | Wanted::Summary => {
            let counts = wanted == Wanted::CountingTokens;
            match provider.unwrap() {
                Anthropic => for_claude(&headers, &body, counts),
                OpenAi => for_openai(&headers, &body, counts),
                Google if counts => counts_for_google(&uri, &headers, &body),
                Google => for_google(&uri, &headers, &body),
            }
        }
        Wanted::Nothing => Err("no such address".to_owned()),
    });
    let order = match order.await.unwrap() {
        Ok(order) => order,
        Err(complaint) => {
            let answer = refusal(wanted, provider, 400, None, &complaint);
            notes.asked.lock().unwrap()[number].complaint = Some(complaint);
            return answer;
        }
    };
    let misbehaviour = {
        let mut next = notes.next.lock().unwrap();
        let fits = |of: &Option<Wanted>| of.is_none_or(|of| of == wanted);
        let place = next.iter().position(|(of, _)| fits(of));
        place
            .and_then(|place| next.remove(place))
            .map(|(_, how)| how)
    };
    let echo = order.echo();
    let how = match misbehaviour {
        Some(Misbehaviour::Status {
            status,
            retry_after,
        }) => {
            let said = format!("{status} for {echo}");
            let mut answer = refusal(wanted, provider, status, None, &said);
            if let Some(after) = retry_after {
                let seconds = after.as_secs().into();
                answer.headers_mut().insert(header::RETRY_AFTER, seconds);
            }
            if (300..400).contains(&status) {
                let elsewhere = "/elsewhere".parse().unwrap();
                answer.headers_mut().insert(header::LOCATION, elsewhere);
            }
            return answer;
        }
        Some(Misbehaviour::With { status, headers }) => {
            let said = format!("{status} for {echo}");
            let mut answer = refusal(wanted, provider, status, None, &said);
            for (name, value) in headers {
                answer.headers_mut().insert(name, value.parse().unwrap());
            }
            return answer;
        }
        Some(Misbehaviour::OutOfMoney) => {
            let code = match (wanted, provider) {
                (Wanted::Transcript | Wanted::Deleting | Wanted::Trying, _) => {
                    "insufficient_credits"
                }
                (Wanted::AzureTranscript | Wanted::AzureTrying, _) => "QuotaViolation",
                (_, Some(OpenAi)) => "credit_balance_exhausted",
                (_, Some(Google)) => "quota_exceeded",
                _ => "enforced_spend_limit_reached",
            };
            let said = format!("no money for {echo}");
            return refusal(wanted, provider, 429, Some(code), &said);
        }
        Some(Misbehaviour::Says { status, body }) => {
            let kind = match body.starts_with("event:") {
                true => "text/event-stream",
                false => "application/json",
            };
            let status = StatusCode::from_u16(status).unwrap();
            return (status, [(header::CONTENT_TYPE, kind)], body).into_response();
        }
        Some(Misbehaviour::Silence) => std::future::pending().await,
        Some(Misbehaviour::Late(after)) => {
            tokio::time::sleep(after).await;
            None
        }
        how => how,
    };
    let text = match &order {
        Order::Speech {
            heard, length_ms, ..
        } if wanted == Wanted::Transcript => {
            let id = format!("transcription-{number}");
            let key = notes.asked.lock().unwrap()[number].key();
            notes.kept.lock().unwrap().insert(id.clone(), key);
            of_elevenlabs(heard, *length_ms, &id).to_string()
        }
        Order::Speech {
            heard, length_ms, ..
        } => of_azure(heard, *length_ms).to_string(),
        Order::Deleting(id) => {
            let key = notes.asked.lock().unwrap()[number].key();
            let mut kept = notes.kept.lock().unwrap();
            // For another account it looks as if there were none.
            if kept.get(id) != Some(&key) {
                let code = Some("transcript_not_found");
                return refusal(wanted, provider, 404, code, &echo);
            }
            kept.remove(id);
            json!({"message": "Delete completed successfully."}).to_string()
        }
        Order::Reading(_) => {
            return refusal(wanted, provider, 404, Some("transcript_not_found"), &echo);
        }
        Order::Listing => json!({ "values": [] }).to_string(),
        Order::Model { tokens, .. } if wanted == Wanted::CountingTokens => {
            let counted = match provider.unwrap() {
                Anthropic => json!({ "input_tokens": tokens }),
                OpenAi => json!({"object": "response.input_tokens", "input_tokens": tokens}),
                Google => {
                    let details = json!([{"modality": "TEXT", "tokenCount": tokens}]);
                    json!({"totalTokens": tokens, "promptTokensDetails": details})
                }
            };
            counted.to_string()
        }
        Order::Model {
            model,
            tokens,
            question,
        } => match provider.unwrap() {
            Anthropic => summary(question, model, *tokens, how.as_ref()),
            OpenAi => of_openai(question, model, *tokens, how.as_ref()).to_string(),
            Google => of_google(question, model, *tokens, how.as_ref()).to_string(),
        },
    };
    let is_stream = wanted == Wanted::Summary && provider == Some(Anthropic);
    let kind = match is_stream {
        true => "text/event-stream",
        false => "application/json",
    };
    let begin = |text: &str| {
        let half = text.floor_char_boundary(text.len() / 2);
        Bytes::copy_from_slice(&text.as_bytes()[..half])
    };
    let body = match how {
        Some(Misbehaviour::NoJson) => {
            let page = "<html><body>good evening</body></html>";
            return ([(header::CONTENT_TYPE, "text/html")], page).into_response();
        }
        Some(Misbehaviour::HalfAnAnswer) => {
            let broken = stream::once(async {
                // The first half has to be on its way before the connection ends.
                tokio::time::sleep(Duration::from_millis(50)).await;
                Err(std::io::Error::other("broken off"))
            });
            Body::from_stream(stream::iter([Ok(begin(&text))]).chain(broken))
        }
        Some(Misbehaviour::Endless) => {
            // White space may stand anywhere between two values of JSON. A stream has its own sign of life.
            let (first, sign) = match is_stream {
                true => {
                    let start = text.find("\n\n").unwrap() + 2;
                    let first = Bytes::copy_from_slice(&text.as_bytes()[..start]);
                    (first, "event: ping\ndata: {\"type\": \"ping\"}\n\n")
                }
                false => (Bytes::from_static(b" "), " "),
            };
            let more = stream::unfold((), move |()| async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                Some((Ok::<_, Infallible>(Bytes::from_static(sign.as_bytes())), ()))
            });
            Body::from_stream(stream::iter([Ok(first)]).chain(more))
        }
        _ => text.into(),
    };
    ([(header::CONTENT_TYPE, kind)], body).into_response()
}

/// An error in the form of the service that was asked.
fn refusal(
    wanted: Wanted,
    provider: Option<Provider>,
    status: u16,
    code: Option<&str>,
    message: &str,
) -> Response {
    let body = match wanted {
        _ if provider == Some(Provider::OpenAi) => {
            let (kind, of_kind) = match status {
                401 => ("invalid_request_error", Some("invalid_api_key")),
                404 => ("invalid_request_error", Some("model_not_found")),
                429 if code.is_some() => ("insufficient_quota", code),
                429 => ("rate_limit_error", Some("rate_limit_exceeded")),
                503 => ("service_unavailable_error", Some("server_is_overloaded")),
                500.. => ("server_error", None),
                _ => ("invalid_request_error", None),
            };
            json!({"error": {"message": message, "type": kind, "param": null, "code": of_kind}})
        }
        // The counting is older, and has the errors of its time.
        Wanted::CountingTokens if provider == Some(Provider::Google) && code.is_none() => {
            let of_status = match status {
                401 => "UNAUTHENTICATED",
                403 => "PERMISSION_DENIED",
                404 => "NOT_FOUND",
                429 => "RESOURCE_EXHAUSTED",
                503 => "UNAVAILABLE",
                500.. => "INTERNAL",
                _ => "INVALID_ARGUMENT",
            };
            json!({"error": {"code": status, "message": message, "status": of_status}})
        }
        _ if provider == Some(Provider::Google) => {
            let of_status = match status {
                401 => "authentication",
                402 => "payment_required",
                403 => "permission_denied",
                404 => "model_not_found",
                429 => "rate_limit_exceeded",
                503 => "service_unavailable",
                504 => "deadline_exceeded",
                500.. => "api_error",
                _ => "invalid_request",
            };
            json!({"error": {"code": code.unwrap_or(of_status), "message": message}})
        }
        Wanted::Transcript | Wanted::Deleting if status == 422 => {
            json!({"detail": [{"loc": ["body", "file"], "msg": message, "type": "value_error"}]})
        }
        Wanted::Transcript | Wanted::Deleting | Wanted::Trying => {
            let (kind, of_kind) = match status {
                401 => ("authentication_error", "invalid_api_key"),
                402 => ("payment_required", "insufficient_credits"),
                403 => ("authorization_error", "insufficient_permissions"),
                404 => ("not_found", "transcript_not_found"),
                429 => ("rate_limit_error", "rate_limit_exceeded"),
                500.. => ("internal_error", "internal_error"),
                _ => ("invalid_request", "invalid_parameters"),
            };
            let code = code.unwrap_or(of_kind);
            json!({"detail": {
                "type": kind, "code": code, "message": message, "status": code, "request_id": "request-1",
                "param": null
            }})
        }
        Wanted::AzureTranscript | Wanted::AzureTrying | Wanted::Nothing => {
            let of_status = match status {
                401 => "Unauthorized",
                403 => "Forbidden",
                404 => "NotFound",
                429 => "TooManyRequests",
                500.. => "InternalServerError",
                _ => "InvalidRequest",
            };
            let inner = json!({"code": code.unwrap_or("Unknown"), "message": message});
            json!({"error": {"code": of_status, "message": message, "innerError": inner}})
        }
        Wanted::CountingTokens | Wanted::Summary => {
            let kind = match status {
                401 => "authentication_error",
                402 => "billing_error",
                403 => "permission_error",
                404 => "not_found_error",
                413 => "request_too_large",
                429 => "rate_limit_error",
                504 => "timeout_error",
                529 => "overloaded_error",
                500.. => "api_error",
                _ => "invalid_request_error",
            };
            let details = code.map(|code| json!({ "error_code": code }));
            json!({
                "type": "error",
                "error": {"type": kind, "message": message, "details": details},
                "request_id": "request-1"
            })
        }
    };
    let status = StatusCode::from_u16(status).unwrap();
    (status, axum::Json(body)).into_response()
}

fn is(right: bool, complaint: impl Into<String>) -> Result<(), String> {
    match right {
        true => Ok(()),
        false => Err(complaint.into()),
    }
}

/// The headers in which the services want a key, each in one of them.
const KEYS: [&str; 5] = [
    "xi-api-key",
    "ocp-apim-subscription-key",
    "authorization",
    "x-api-key",
    "x-goog-api-key",
];

/// The key stands in this header and in no other one.
fn has_key(headers: &HeaderMap, name: &str) -> Result<(), String> {
    let key = headers.get(name).and_then(|key| key.to_str().ok());
    is(
        key.is_some_and(|key| !key.is_empty()),
        format!("no key in {name}"),
    )?;
    let other = KEYS
        .iter()
        .find(|other| **other != name && headers.contains_key(**other));
    is(other.is_none(), format!("a key in {other:?}"))
}

/// One part of a form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub file_name: Option<String>,
    pub body: Bytes,
}

impl Field {
    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.body).unwrap()
    }
}

fn find(body: &[u8], what: &[u8]) -> Option<usize> {
    // Much faster than to compare everywhere, and there is a lot of audio.
    let first = what[0];
    let mut from = 0;
    loop {
        from += body[from..].iter().position(|byte| *byte == first)?;
        if body[from..].starts_with(what) {
            return Some(from);
        }
        from += 1;
    }
}

fn fields(headers: &HeaderMap, body: &Bytes) -> Result<Vec<Field>, String> {
    let kind = headers
        .get(header::CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok());
    let boundary = kind.and_then(|kind| kind.strip_prefix("multipart/form-data; boundary="));
    let boundary = format!("--{}", boundary.ok_or("not a form")?);
    let mut rest = body.clone();
    is(
        rest.starts_with(boundary.as_bytes()),
        "a form without its boundary",
    )?;
    let _ = rest.split_to(boundary.len());
    let border = format!("\r\n{boundary}");
    let mut fields = Vec::new();
    while !rest.starts_with(b"--") {
        is(rest.starts_with(b"\r\n"), "a form with a broken boundary")?;
        let head = find(&rest, b"\r\n\r\n").ok_or("a field without an end of its headers")?;
        let head = rest.split_to(head + 4);
        let head = std::str::from_utf8(&head).map_err(|_| "headers of a field that are no text")?;
        let of = |what: &str| {
            let (_, behind) = head.split_once(&format!("; {what}=\""))?;
            Some(behind.split_once('"')?.0.to_owned())
        };
        let end = find(&rest, border.as_bytes()).ok_or("a field without an end")?;
        fields.push(Field {
            name: of("name").ok_or("a field without a name")?,
            file_name: of("filename"),
            body: rest.split_to(end),
        });
        let _ = rest.split_to(border.len());
    }
    Ok(fields)
}

/// As its page has it, with what we want of it: https://elevenlabs.io/docs/api-reference/speech-to-text/convert
fn for_elevenlabs(headers: &HeaderMap, body: &Bytes) -> Result<Order, String> {
    const EXPECTED: [(&str, &str); 7] = [
        ("model_id", "scribe_v3"),
        ("file_format", "pcm_s16le_16"),
        ("language_code", "ja"),
        ("secondary_language_codes", "en"),
        ("timestamps_granularity", "word"),
        ("tag_audio_events", "false"),
        ("diarize", "false"),
    ];
    has_key(headers, "xi-api-key")?;
    let fields = fields(headers, body)?;
    let all =
        |name: &str| -> Vec<&Field> { fields.iter().filter(|field| field.name == name).collect() };
    for (name, expected) in EXPECTED {
        let right = matches!(all(name)[..], [field] if field.body == expected.as_bytes());
        is(right, format!("{name} is not {expected}, once"))?;
    }
    let known = |name: &str| {
        name == "keyterms" || name == "file" || EXPECTED.iter().any(|(known, _)| *known == name)
    };
    let unknown = fields.iter().find(|field| !known(&field.name));
    is(unknown.is_none(), format!("an unknown field: {unknown:?}"))?;
    let terms: Vec<String> = all("keyterms")
        .iter()
        .map(|field| field.text().to_owned())
        .collect();
    is(terms.len() <= 1_000, "too many terms")?;
    for term in &terms {
        let right = !term.trim().is_empty()
            && term.chars().count() <= 50
            && term.split_whitespace().count() <= 5
            && !term.contains(['<', '>', '{', '}', '[', ']', '\\']);
        is(right, format!("a term that it does not take: {term}"))?;
    }
    let [file] = all("file")[..] else {
        return Err("not one file".to_owned());
    };
    is(file.file_name.is_some(), "a file without a name")?;
    let length_ms = file.body.len() / 32;
    is(length_ms >= 100, "less than 100 ms of audio")?;
    is(file.body.len().is_multiple_of(2), "half a sample")?;
    Ok(Order::Speech {
        heard: hear(&file.body),
        length_ms,
        terms,
    })
}

/// As its page has it, with what we want of it:
/// https://learn.microsoft.com/azure/ai-services/speech-service/mai-transcribe
fn for_azure(uri: &Uri, headers: &HeaderMap, body: &Bytes) -> Result<Order, String> {
    is(
        uri.query() == Some("api-version=2025-10-15"),
        "another api-version",
    )?;
    has_key(headers, "ocp-apim-subscription-key")?;
    let fields = fields(headers, body)?;
    let [audio, definition] = &fields[..] else {
        return Err(format!("{} fields in place of two", fields.len()));
    };
    is(
        audio.name == "audio" && audio.file_name.is_some(),
        "no file audio",
    )?;
    is(definition.name == "definition", "no definition")?;
    let definition: Value =
        serde_json::from_slice(&definition.body).map_err(|error| error.to_string())?;
    let names: Vec<&String> = definition
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, _)| name)
        .collect();
    let known = names
        .iter()
        .all(|name| ["enhancedMode", "phraseList", "locales"].contains(&&***name));
    is(
        known,
        format!("an unknown part of the definition: {names:?}"),
    )?;
    let expected = json!({
        "enabled": true, "model": "MAI-Transcribe-2.5",
        "modelOptions": {"timestamps": "word", "transcribeStyle": "verbatim"}
    });
    is(
        definition["enhancedMode"] == expected,
        "another model or other options",
    )?;
    if let Some(locales) = definition.get("locales") {
        is(*locales == json!(["ja"]), "not one language")?;
    }
    let mut terms = Vec::new();
    if let Some(list) = definition.get("phraseList") {
        let phrases = list["phrases"].as_array().ok_or("no phrases")?;
        for phrase in phrases {
            terms.push(
                phrase
                    .as_str()
                    .ok_or("a phrase that is no text")?
                    .to_owned(),
            );
        }
        is(!terms.is_empty(), "an empty list of phrases")?;
    }
    let samples = samples_of(&audio.body)?;
    Ok(Order::Speech {
        heard: hear(samples),
        length_ms: samples.len() / 32,
        terms,
    })
}

/// Of a WAV file with nothing but plain samples at 16 kHz. All its lengths have to be right.
fn samples_of(wav: &[u8]) -> Result<&[u8], String> {
    is(wav.len() > 44, "no WAV file")?;
    let number = |at: usize| u32::from_le_bytes(wav[at..at + 4].try_into().unwrap()) as usize;
    let names = (&wav[..4], &wav[8..16], &wav[36..40]);
    is(
        names == (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]),
        "no plain WAV file",
    )?;
    let format = [16, 1 | 1 << 16, 16_000, 32_000, 2 | 16 << 16];
    is(
        [16, 20, 24, 28, 32].map(number) == format,
        "not 16 kHz with one channel and 16 bit",
    )?;
    is(
        number(4) == wav.len() - 8,
        "a file of another length than it says",
    )?;
    is(
        number(40) == wav.len() - 44,
        "audio of another length than it says",
    )?;
    Ok(&wav[44..])
}

/// From when to when somebody of `VOICES` was heard.
struct Stretch {
    who: usize,
    from_ms: usize,
    to_ms: usize,
}

impl Stretch {
    /// A word for each second, with its times.
    fn words(&self) -> impl Iterator<Item = (&'static str, usize, usize)> {
        let count = ((self.to_ms - self.from_ms + 500) / 1_000).max(1);
        let (words, from_ms, to_ms) = (VOICES[self.who].words, self.from_ms, self.to_ms);
        (0..count).map(move |number| {
            let start = from_ms + 1_000 * number;
            let end = if number + 1 == count {
                to_ms
            } else {
                start + 1_000
            };
            (words[number % words.len()], start, end)
        })
    }
}

/// Finds in 16 kHz whose tone sounds when, in steps of 20 ms.
fn hear(samples: &[u8]) -> Vec<Stretch> {
    const STEP_MS: usize = 20;
    /// Shorter pauses are none, such as a step in which a tone begins.
    const PAUSE_MS: usize = 100;
    let (samples, _) = samples.as_chunks();
    let samples = samples
        .iter()
        .map(|sample| f64::from(i16::from_le_bytes(*sample)));
    let samples: Vec<f64> = samples.collect();
    let mut stretches: Vec<Stretch> = Vec::new();
    for (number, step) in samples.as_chunks::<{ 16 * STEP_MS }>().0.iter().enumerate() {
        let loudness = |voice: &Voice| {
            let turn = TAU * voice.hertz / 16_000.;
            let (mut cosine, mut sine) = (0., 0.);
            for (n, sample) in step.iter().enumerate() {
                let (s, c) = (turn * n as f64).sin_cos();
                (cosine, sine) = (cosine + sample * c, sine + sample * s);
            }
            2. * f64::hypot(cosine, sine) / step.len() as f64
        };
        let is_quiet = step.iter().all(|sample| sample.abs() < 200.);
        if is_quiet {
            continue;
        }
        let voices = VOICES.iter().map(loudness).enumerate();
        let (who, loudness) = voices.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        if loudness < 200. {
            continue;
        }
        let from_ms = number * STEP_MS;
        match stretches.last_mut() {
            Some(last) if last.who == who && from_ms - last.to_ms < PAUSE_MS => {
                last.to_ms = from_ms + STEP_MS;
            }
            _ => stretches.push(Stretch {
                who,
                from_ms,
                to_ms: from_ms + STEP_MS,
            }),
        }
    }
    stretches
}

/// The signs belong to the words, and a space is an entry of its own.
fn of_elevenlabs(heard: &[Stretch], length_ms: usize, id: &str) -> Value {
    let seconds = |ms: usize| ms as f64 / 1_000.;
    let entry = |text: &str, kind: &str, start: usize, end: usize| {
        json!({
            "text": text, "start": seconds(start), "end": seconds(end), "type": kind,
            "speaker_id": "speaker_0", "logprob": -0.1
        })
    };
    let (mut text, mut entries) = (String::new(), Vec::new());
    for stretch in heard {
        let has_spaces = VOICES[stretch.who].has_spaces();
        let (comma, stop) = if has_spaces {
            (",", ".")
        } else {
            ("、", "。")
        };
        if has_spaces && !entries.is_empty() {
            entries.push(entry(" ", "spacing", stretch.from_ms, stretch.from_ms));
            text.push(' ');
        }
        let words: Vec<_> = stretch.words().collect();
        for (number, (word, start, end)) in words.iter().enumerate() {
            let is_last = number + 1 == words.len();
            let word = format!("{word}{}", if is_last { stop } else { comma });
            entries.push(entry(&word, "word", *start, *end));
            text += &word;
            if has_spaces && !is_last {
                entries.push(entry(" ", "spacing", *end, *end));
                text.push(' ');
            }
        }
    }
    json!({
        "language_code": "ja", "language_probability": 0.98, "text": text, "words": entries,
        "transcription_id": id, "audio_duration_secs": seconds(length_ms)
    })
}

/// The words stand without signs, and the phrase has them.
fn of_azure(heard: &[Stretch], length_ms: usize) -> Value {
    let phrases: Vec<Value> = heard
        .iter()
        .map(|stretch| {
            let words: Vec<Value> = stretch
                .words()
                .map(|(text, start, end)| {
                    json!({"text": text, "offsetMilliseconds": start, "durationMilliseconds": end - start})
                })
                .collect();
            json!({
                "offsetMilliseconds": stretch.from_ms,
                "durationMilliseconds": stretch.to_ms - stretch.from_ms,
                "text": VOICES[stretch.who].sentence(words.len()),
                "words": words, "locale": "ja", "confidence": 0
            })
        })
        .collect();
    let texts: Vec<&str> = phrases
        .iter()
        .filter_map(|phrase| phrase["text"].as_str())
        .collect();
    json!({
        "durationMilliseconds": length_ms, "combinedPhrases": [{"text": texts.concat()}], "phrases": phrases
    })
}

/// What the model gets to read.
struct Question {
    terms: Vec<String>,
    /// Who and what.
    lines: Vec<(String, String)>,
}

impl Question {
    /// All that was said, and by whom.
    fn words(&self) -> String {
        let lines = (self.lines.iter()).map(|(name, text)| format!("{name} {text}"));
        let words = self.terms.iter().cloned().chain(lines);
        words.collect::<Vec<_>>().join(" ")
    }
}

/// As their pages have it, with what we want of it: https://platform.claude.com/docs/en/api/messages
fn for_claude(headers: &HeaderMap, body: &Bytes, counts: bool) -> Result<Order, String> {
    let key = match headers
        .get(header::AUTHORIZATION)
        .and_then(|key| key.to_str().ok())
    {
        Some(key) => {
            is(
                key.len() > 7 && key.starts_with("Bearer "),
                "a key without Bearer",
            )?;
            "authorization"
        }
        None => "x-api-key",
    };
    has_key(headers, key)?;
    is(
        headers.contains_key("anthropic-version"),
        "no anthropic-version",
    )?;
    let mut request: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
    let mut fields = std::mem::take(request.as_object_mut().ok_or("no object")?);
    let mut take = |name: &str| fields.remove(name).ok_or(format!("no {name}"));
    let model = take("model")?.as_str().unwrap_or_default().to_owned();
    is(model.starts_with("claude-"), "no such model")?;
    let system = take("system")?;
    let system = system
        .as_str()
        .ok_or("a system prompt that is no text")?
        .to_owned();
    let output = take("output_config")?;
    is(output["effort"] == "medium", "another effort")?;
    is(output["format"]["type"] == "json_schema", "no schema")?;
    is(
        output.as_object().map(|output| output.len()) == Some(2),
        "more in output_config",
    )?;
    fits(&output["format"]["schema"])?;
    let messages = take("messages")?;
    let [message] = &messages.as_array().ok_or("no messages")?[..] else {
        return Err("not one message".to_owned());
    };
    is(message["role"] == "user", "a message of somebody else")?;
    let content = &message["content"];
    let content = content
        .as_str()
        .or(content[0]["text"].as_str())
        .ok_or("a message without text")?;
    let beta = headers
        .get_all("anthropic-beta")
        .iter()
        .filter_map(|beta| beta.to_str().ok());
    let has_fallback = beta
        .flat_map(|beta| beta.split(','))
        .any(|beta| beta.trim() == "server-side-fallback-2026-07-01");
    if !counts {
        is(take("stream")? == true, "no stream")?;
        let max_tokens = take("max_tokens")?.as_u64();
        is(
            max_tokens.is_some_and(|tokens| (1..=128_000).contains(&tokens)),
            "no max_tokens",
        )?;
        is(take("fallbacks")? == "default", "other fallbacks")?;
        is(has_fallback, "fallbacks without their beta header")?;
    }
    is(fields.is_empty(), format!("an unknown field: {fields:?}"))?;
    let tokens = system.chars().count() + content.chars().count();
    Ok(Order::Model {
        model,
        tokens: tokens as u64,
        question: question(content)?,
    })
}

/// The fields of a request, of which each is taken out once. What is left then is unknown.
struct Fields(serde_json::Map<String, Value>);

impl Fields {
    fn of(headers: &HeaderMap, body: &Bytes) -> Result<Self, String> {
        let kind = headers.get(header::CONTENT_TYPE);
        is(
            kind.is_some_and(|kind| kind == "application/json"),
            "no JSON",
        )?;
        let fields = serde_json::from_slice(body).map_err(|error| error.to_string())?;
        Ok(Self(fields))
    }

    fn take(&mut self, name: &str) -> Result<Value, String> {
        self.0.remove(name).ok_or(format!("no {name}"))
    }

    fn text(&mut self, name: &str) -> Result<String, String> {
        let text = self.take(name)?;
        let text = text.as_str().filter(|text| !text.is_empty());
        text.map(str::to_owned).ok_or(format!("no text in {name}"))
    }

    fn is(&mut self, name: &str, expected: Value) -> Result<(), String> {
        let value = self.take(name)?;
        is(value == expected, format!("{name} is not {expected}"))
    }

    fn end(self) -> Result<(), String> {
        let mut names: Vec<&String> = self.0.keys().collect();
        names.sort();
        is(names.is_empty(), format!("an unknown field: {names:?}"))
    }
}

/// As its pages have it, with what we want of it:
/// https://developers.openai.com/api/reference/resources/responses/methods/create and
/// https://developers.openai.com/api/reference/resources/responses/subresources/input_tokens/methods/count
fn for_openai(headers: &HeaderMap, body: &Bytes, counts: bool) -> Result<Order, String> {
    has_key(headers, "authorization")?;
    let key = headers[header::AUTHORIZATION].to_str().unwrap_or_default();
    is(
        key.len() > 7 && key.starts_with("Bearer "),
        "a key without Bearer",
    )?;
    let mut fields = Fields::of(headers, body)?;
    let model = fields.text("model")?;
    is(model.starts_with("gpt-"), "no such model")?;
    let system = fields.text("instructions")?;
    let input = fields.text("input")?;
    is(input.chars().count() <= 10_485_760, "too long an input")?;
    fields.is("reasoning", json!({"effort": "medium"}))?;
    let mut text = fields.take("text")?;
    let schema = text["format"]["schema"].take();
    let format = json!({"type": "json_schema", "name": "summary", "strict": true, "schema": null});
    is(text == json!({ "format": format }), "another format")?;
    fits(&schema)?;
    // The counting does not know these.
    if !counts {
        let max_tokens = fields.take("max_output_tokens")?.as_u64();
        is(
            max_tokens.is_some_and(|tokens| (16..=128_000).contains(&tokens)),
            "no max_output_tokens",
        )?;
        fields.is("store", json!(false))?;
        fields.is("prompt_cache_options", json!({"mode": "explicit"}))?;
    }
    fields.end()?;
    let tokens = system.chars().count() + input.chars().count();
    Ok(Order::Model {
        model,
        tokens: tokens as u64,
        question: question(&input)?,
    })
}

/// As its page has it, with what we want of it:
/// https://aistudio.google.com/api-reference/interactions-api/create-interaction?api-version=v1
fn for_google(uri: &Uri, headers: &HeaderMap, body: &Bytes) -> Result<Order, String> {
    has_key(headers, "x-goog-api-key")?;
    is(uri.query().is_none(), "something behind the address")?;
    let mut fields = Fields::of(headers, body)?;
    let model = fields.text("model")?;
    is(model.starts_with("gemini-"), "no such model")?;
    let system = fields.text("system_instruction")?;
    let input = fields.text("input")?;
    let mut generation = fields.take("generation_config")?;
    let max_tokens = generation["max_output_tokens"].take().as_u64();
    is(
        max_tokens.is_some_and(|tokens| (1..=65_536).contains(&tokens)),
        "no max_output_tokens, or more than fit into one answer",
    )?;
    is(
        generation == json!({"max_output_tokens": null, "thinking_level": "medium"}),
        "something else in generation_config",
    )?;
    let mut format = fields.take("response_format")?;
    let schema = format["schema"].take();
    let expected = json!({"type": "text", "mime_type": "application/json", "schema": null});
    is(format == expected, "another format")?;
    fits(&schema)?;
    fields.is("store", json!(false))?;
    fields.is("cache_control", json!({"mode": "off"}))?;
    fields.end()?;
    let tokens = system.chars().count() + input.chars().count();
    Ok(Order::Model {
        model,
        tokens: tokens as u64,
        question: question(&input)?,
    })
}

/// The model whose tokens this address counts.
fn model_to_count(path: &str) -> Option<&str> {
    path.strip_prefix("/v1/models/")?
        .strip_suffix(":countTokens")
}

/// As its page has it, with what we want of it:
/// https://aistudio.google.com/api-reference/tokens/count-tokens?api-version=v1
fn counts_for_google(uri: &Uri, headers: &HeaderMap, body: &Bytes) -> Result<Order, String> {
    has_key(headers, "x-goog-api-key")?;
    is(uri.query().is_none(), "something behind the address")?;
    let model = model_to_count(uri.path()).unwrap_or_default().to_owned();
    is(model.starts_with("gemini-"), "no such model")?;
    let mut fields = Fields::of(headers, body)?;
    let contents = fields.take("contents")?;
    fields.end()?;
    let texts = contents[0]["parts"].as_array().ok_or("no parts")?;
    let texts: Option<Vec<&str>> = texts.iter().map(|part| part["text"].as_str()).collect();
    let texts = texts.ok_or("a part that is no text")?;
    let parts: Vec<Value> = texts.iter().map(|text| json!({ "text": text })).collect();
    let expected = json!([{"role": "user", "parts": parts}]);
    is(contents == expected, "not one content of texts")?;
    let [_system, schema, input] = texts[..] else {
        return Err("not three texts".to_owned());
    };
    fits(&serde_json::from_str(schema).map_err(|error| error.to_string())?)?;
    let tokens: usize = texts.iter().map(|text| text.chars().count()).sum();
    Ok(Order::Model {
        model,
        tokens: tokens as u64,
        question: question(input)?,
    })
}

/// The rules for a schema, which are the same for all of them as far as we use it:
/// https://platform.claude.com/docs/en/build-with-claude/structured-outputs
/// https://developers.openai.com/api/docs/guides/structured-outputs
/// https://aistudio.google.com/docs/structured-output
fn fits(schema: &Value) -> Result<(), String> {
    match schema["type"].as_str() {
        Some("object") => {
            is(
                schema["additionalProperties"] == false,
                "an object with additionalProperties",
            )?;
            let properties = schema["properties"]
                .as_object()
                .ok_or("an object without properties")?;
            let required: Vec<&str> = schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            is(properties.keys().eq(required), "not everything is required")?;
            properties.values().try_for_each(fits)
        }
        Some("array") => fits(&schema["items"]),
        Some("string" | "integer") => Ok(()),
        None if schema["type"] == json!(["string", "null"]) => Ok(()),
        _ => Err(format!("an unknown type in the schema: {schema}")),
    }
}

fn question(text: &str) -> Result<Question, String> {
    let text = text.strip_prefix("<terms>\n").ok_or("no terms")?;
    let (terms, text) = text
        .split_once("</terms>\n<transcript title=\"")
        .ok_or("no transcript")?;
    let (head, text) = text.split_once("\">\n").ok_or("no end of the head")?;
    let (title, length) = head.split_once("\" length=\"").ok_or("no length")?;
    is(!title.contains('"'), "a title that ends too early")?;
    is(length.split(':').count() == 3, "a length that is no time")?;
    let (lines, end) = text
        .split_once("</transcript>\n\n")
        .ok_or("no end of the transcript")?;
    is(end == "上の発言録を要約してください。", "another question")?;
    is(
        !format!("{title}{terms}{lines}").contains(['<', '>']),
        "a tag among the words",
    )?;
    let read = |text: &str| {
        text.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
    };
    let line = |(number, line): (usize, &str)| {
        let line = line.strip_prefix(&format!("[{}] ", number + 1))?;
        let (time, line) = line.split_once(' ')?;
        let (name, text) = line.split_once(": ")?;
        (time.split(':').count() == 3).then(|| (read(name), read(text)))
    };
    let lines: Option<Vec<_>> = lines.lines().enumerate().map(line).collect();
    Ok(Question {
        terms: terms.lines().map(read).collect(),
        lines: lines.ok_or("a line that is not [1] 0:00:03 name: text")?,
    })
}

/// The first line of each speaker is a topic, and one topic begins at a line that is not there.
fn draft(question: &Question) -> Value {
    let mut speakers: Vec<&str> = Vec::new();
    let mut topics = Vec::new();
    for (number, (name, text)) in (1..).zip(&question.lines) {
        if !speakers.contains(&&**name) {
            speakers.push(name);
            topics.push(json!({"title": format!("{name}の話"), "text": text, "line": number}));
        }
    }
    let count = question.lines.len();
    topics.push(
        json!({"title": "どこにもない話", "text": "その行はありません。", "line": count + 1}),
    );
    let mentions: Vec<Value> = question
        .terms
        .iter()
        .take(1)
        .map(|term| json!({"name": term, "note": "はじめの用語。", "line": 1}))
        .collect();
    json!({
        "overview": format!("{}人が{count}行を話しました。", speakers.len()),
        "topics": topics,
        "mentions": mentions,
        "decisions": [],
        "actions": [
            {"text": "また話す。", "who": speakers.first(), "line": count},
            {"text": "だれかが調べる。", "who": "どこにもいない人", "line": count}
        ]
    })
}

/// What the model has thought comes first, and then a message.
fn of_openai(question: &Question, model: &str, tokens: u64, how: Option<&Misbehaviour>) -> Value {
    let draft = draft(question).to_string();
    let text = |text: &str| json!({"type": "output_text", "text": text, "annotations": [], "logprobs": []});
    let (status, reason, content) = match how {
        // As its page has it: it has completed what it says about that.
        Some(Misbehaviour::Refusal) => {
            let refusal =
                json!({"type": "refusal", "refusal": "I'm sorry, I cannot assist with that."});
            ("completed", Value::Null, refusal)
        }
        Some(Misbehaviour::MaxTokens) => {
            let reason = json!({"reason": "max_output_tokens"});
            ("incomplete", reason, text(&draft))
        }
        Some(Misbehaviour::Failed) => ("failed", Value::Null, text(&draft)),
        _ => ("completed", Value::Null, text(&draft)),
    };
    let (of_message, error) = match status {
        "failed" => {
            let error = json!({"code": "server_error", "message": question.words()});
            ("incomplete", error)
        }
        status => (status, Value::Null),
    };
    let message = json!({
        "type": "message", "id": "msg_1", "status": of_message, "role": "assistant", "phase": "final_answer",
        "content": [content]
    });
    json!({
        "id": "resp_1", "object": "response", "created_at": 1_798_500_000, "status": status, "error": error,
        "incomplete_details": reason, "model": model,
        "output": [{"type": "reasoning", "id": "rs_1", "summary": [], "content": null}, message],
        "reasoning": {"effort": "medium", "summary": null}, "store": false,
        "usage": {
            "input_tokens": tokens, "input_tokens_details": {"cached_tokens": 0, "cache_write_tokens": 0},
            "output_tokens": WRITTEN_TOKENS, "output_tokens_details": {"reasoning_tokens": THOUGHT_TOKENS},
            "total_tokens": tokens + WRITTEN_TOKENS
        }
    })
}

/// What the model has thought is a step of its own, and its tokens are not among those of the output.
fn of_google(question: &Question, model: &str, tokens: u64, how: Option<&Misbehaviour>) -> Value {
    let draft = draft(question).to_string();
    let mut steps = vec![
        json!({"type": "thought", "signature": "c2lnbmVk"}),
        json!({"type": "model_output", "content": [{"type": "text", "text": draft}]}),
    ];
    let (status, errors) = match how {
        Some(Misbehaviour::Refusal) => {
            steps.pop();
            let code = "prohibited_content";
            (
                "failed",
                json!([{"code": code, "message": "It would not say."}]),
            )
        }
        Some(Misbehaviour::MaxTokens) => ("incomplete", json!([])),
        Some(Misbehaviour::Failed) => {
            let error = json!({"code": "api_error", "message": question.words()});
            ("failed", json!([error]))
        }
        _ => ("completed", json!([])),
    };
    json!({
        "id": "v1_1", "object": "interaction", "status": status, "model": model, "steps": steps, "errors": errors,
        "created": "2026-12-29T09:00:00Z", "updated": "2026-12-29T09:00:20Z",
        "usage": {
            "total_input_tokens": tokens, "input_tokens_by_modality": [{"modality": "text", "tokens": tokens}],
            "total_cached_tokens": 0, "total_tool_use_tokens": 0,
            "total_output_tokens": WRITTEN_TOKENS - THOUGHT_TOKENS, "total_thought_tokens": THOUGHT_TOKENS,
            "total_tokens": tokens + WRITTEN_TOKENS
        }
    })
}

/// An answer as a stream: https://platform.claude.com/docs/en/build-with-claude/streaming
fn summary(question: &Question, asked: &str, tokens: u64, how: Option<&Misbehaviour>) -> String {
    let has_changed = how == Some(&Misbehaviour::AnotherModel);
    let model = if has_changed { ANOTHER_MODEL } else { asked };
    let (stop_reason, details) = match how {
        Some(Misbehaviour::Refusal) => {
            let details =
                json!({"type": "refusal", "category": "cyber", "explanation": "It would not say."});
            ("refusal", details)
        }
        Some(Misbehaviour::SchemaEnforcementFailed) => ("schema_enforcement_failed", Value::Null),
        Some(Misbehaviour::MaxTokens) => ("max_tokens", Value::Null),
        _ => ("end_turn", Value::Null),
    };
    let attempt = |kind: &str, model: &str| {
        json!({
            "type": kind, "model": model, "input_tokens": tokens, "output_tokens": WRITTEN_TOKENS,
            "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0
        })
    };
    let attempts = match has_changed {
        true => vec![
            attempt("message", asked),
            attempt("fallback_message", model),
        ],
        false => vec![attempt("message", model)],
    };

    let mut events = vec![json!({"type": "message_start", "message": {
        "id": "msg_1", "type": "message", "role": "assistant", "model": model, "content": [], "stop_reason": null,
        "stop_sequence": null, "stop_details": null, "usage": {"input_tokens": tokens, "output_tokens": 1}
    }})];
    let mut index = 0;
    let mut block = |start: Value, deltas: Vec<Value>| {
        events.push(json!({"type": "content_block_start", "index": index, "content_block": start}));
        let deltas = deltas.into_iter();
        events.extend(
            deltas.map(
                |delta| json!({"type": "content_block_delta", "index": index, "delta": delta}),
            ),
        );
        events.push(json!({"type": "content_block_stop", "index": index}));
        index += 1;
    };
    if has_changed {
        let trigger = json!({"type": "refusal", "category": "cyber"});
        let (from, to) = (json!({ "model": asked }), json!({ "model": model }));
        block(
            json!({"type": "fallback", "from": from, "to": to, "trigger": trigger}),
            vec![],
        );
    }
    let thinking = json!({"type": "thinking", "thinking": "", "signature": ""});
    let signature = json!({"type": "signature_delta", "signature": "c2lnbmVk"});
    block(
        thinking,
        vec![json!({"type": "thinking_delta", "thinking": ""}), signature],
    );
    let draft = draft(question).to_string();
    let letters: Vec<char> = draft.chars().collect();
    let pieces = letters.chunks(50).map(|piece| {
        let text: String = piece.iter().collect();
        json!({"type": "text_delta", "text": text})
    });
    // A refusal before anything was said has no text. After the others the whole text is there, and it counts for
    // nothing all the same.
    if stop_reason != "refusal" {
        block(json!({"type": "text", "text": ""}), pieces.collect());
    }
    if how == Some(&Misbehaviour::Failed) {
        // Nothing comes behind it.
        let error = json!({"type": "api_error", "message": question.words()});
        events.push(json!({"type": "error", "error": error}));
        return as_stream(&events);
    }
    events.push(json!({
        "type": "message_delta",
        "delta": {"stop_reason": stop_reason, "stop_sequence": null, "stop_details": details},
        "usage": {"input_tokens": tokens, "output_tokens": WRITTEN_TOKENS, "iterations": attempts}
    }));
    events.push(json!({"type": "message_stop"}));
    as_stream(&events)
}

fn as_stream(events: &[Value]) -> String {
    let events = events.iter().map(|event| {
        let name = event["type"].as_str().unwrap();
        format!("event: {name}\ndata: {event}\n\n")
    });
    events.collect()
}
