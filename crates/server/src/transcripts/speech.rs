//! The seam to whatever makes words out of speech.

pub mod azure;
pub mod elevenlabs;

use std::collections::HashSet;
use std::fmt;
use std::time::Duration;

use axum::body::Bytes;
use clowdermeet_protocol::clean_terms;
use futures_util::future::BoxFuture;
use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::{Client, RequestBuilder, Response, StatusCode, redirect, retry};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tracing::warn;

use super::settings::is_here;

/// One person's speech: 16 kHz, one channel, 16 bit, little endian.
#[derive(Clone, PartialEq, Eq)]
pub struct Sound(pub Bytes);

/// Nobody needs to see the samples.
impl fmt::Debug for Sound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sound({} bytes)", self.0.len())
    }
}

/// A word, or a sign or a space between two. All texts one after the other are what was said. The times are
/// milliseconds from the beginning of the sound.
#[derive(Clone, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub start_ms: u32,
    pub end_ms: u32,
}

/// What was said stays out of every log.
impl fmt::Debug for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Word({} to {} ms)", self.start_ms, self.end_ms)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub words: Vec<Word>,
    /// By which the service knows what it still keeps of this. `forget` takes it.
    pub kept: Option<String>,
}

/// How one request has ended badly. The worker decides what follows. The words are what the service has said. They can
/// repeat what it was sent, so they are for the commands alone, and never for the log or for a client.
#[derive(Clone, PartialEq, Eq)]
pub enum ServiceFailure {
    /// It does not take our setting: 401, 403, 404.
    Refused(String),
    /// No money or no quota left: 402, and some 400, 401 and 429.
    Limit(String),
    /// Not now, and it has not worked on it: no connection, 429.
    Busy {
        said: String,
        after: Option<Duration>,
    },
    /// Not now, and nobody knows whether it has worked on it: no answer in time, 408, 5xx, an answer that cannot be
    /// read.
    Later {
        said: String,
        after: Option<Duration>,
        timed_out: bool,
    },
    /// Never for this request: 400, 413, 415, 422.
    Never(String),
}

/// Without the words of the service.
impl fmt::Debug for ServiceFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(_) => f.write_str("Refused"),
            Self::Limit(_) => f.write_str("Limit"),
            Self::Busy { after, .. } => write!(f, "Busy(after {after:?})"),
            Self::Later {
                after, timed_out, ..
            } => write!(f, "Later(after {after:?}, timed out: {timed_out})"),
            Self::Never(_) => f.write_str("Never"),
        }
    }
}

pub trait Speech: Send + Sync {
    /// In the database: "elevenlabs".
    fn id(&self) -> &'static str;

    /// For people: "ElevenLabs".
    fn name(&self) -> &'static str;

    /// Whether the audio leaves this server. Only then are people told, and only then does the limit of the day count.
    fn outside(&self) -> bool;

    /// How many parcels it may have at the same moment.
    fn at_once(&self) -> usize;

    /// How long one parcel may take.
    fn patience(&self) -> Duration;

    /// One request, and no second try.
    fn write<'a>(
        &'a self,
        sound: Sound,
        terms: &'a [String],
    ) -> BoxFuture<'a, Result<Written, ServiceFailure>>;

    /// Has the service delete what it still keeps. Also well if it has nothing.
    fn forget<'a>(&'a self, kept: &'a str) -> BoxFuture<'a, Result<(), ServiceFailure>>;
}

/// Whoever has not taken the connection by then is not there.
const TO_CONNECT: Duration = Duration::from_secs(10);
/// A service can answer with a whole page.
const MAX_SAID: usize = 2_000;
/// In bytes. What a service writes of five minutes is far below that, and an answer without an end would fill the memory
/// of the whole server.
pub(super) const MAX_ANSWER: usize = 8 << 20;

/// For the service with this address. It sends everything once: the worker counts each request and does all waiting. And
/// it follows nobody to another address, because whoever sends us there would get the key and what people have said.
fn client(url: &str) -> reqwest::Result<Client> {
    let client = Client::builder().connect_timeout(TO_CONNECT);
    let client = client.redirect(redirect::Policy::none());
    let client = client.retry(retry::never());
    let client = match is_here(url) {
        true => client.no_proxy(),
        false => client,
    };
    client.build()
}

/// What an adapter knows of the errors of its service.
struct Errors {
    /// Like `Speech::id`.
    service: &'static str,
    /// The names that the service has for an error, out of the body of its answer.
    codes: fn(&Value) -> Vec<&str>,
    /// Those of them that say that the money or a quota is used up.
    used_up: &'static [&'static str],
}

/// What came back, whatever it says.
struct Reply {
    status: StatusCode,
    after: Option<Duration>,
    body: Vec<u8>,
}

impl Errors {
    async fn sent(&self, request: RequestBuilder) -> Result<Reply, ServiceFailure> {
        let mut answer = request.send().await.map_err(|error| self.broken(error))?;
        let (status, after) = (answer.status(), after(answer.headers()));
        let mut body = Vec::new();
        let taken = self.take(&mut answer, &mut body).await;
        // What the service did is known by any other status, whatever becomes of the rest.
        if status.is_success() {
            taken?;
        }
        Ok(Reply {
            status,
            after,
            body,
        })
    }

    /// Everything that comes, up to `MAX_ANSWER`.
    async fn take(&self, answer: &mut Response, body: &mut Vec<u8>) -> Result<(), ServiceFailure> {
        while let Some(part) = answer.chunk().await.map_err(|error| self.broken(error))? {
            if body.len() + part.len() > MAX_ANSWER {
                let said = format!("an answer of more than {MAX_ANSWER} bytes");
                return Err(ServiceFailure::unanswered(self.service, said, false, false));
            }
            body.extend_from_slice(&part);
        }
        Ok(())
    }

    /// What stands in an answer that says that all went well.
    fn body(&self, reply: Reply) -> Result<Vec<u8>, ServiceFailure> {
        let Reply {
            status,
            after,
            body,
        } = reply;
        if status.is_success() {
            return Ok(body);
        }
        let error = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let codes = (self.codes)(&error);
        note(self.service, status.as_u16(), codes.last().copied(), None);
        let used_up = codes.iter().any(|code| self.used_up.contains(code));
        let said = said(status, &String::from_utf8_lossy(&body));
        Err(ServiceFailure::of(status.as_u16(), said, after, used_up))
    }

    fn read<T: DeserializeOwned>(&self, body: &[u8]) -> Result<T, ServiceFailure> {
        serde_json::from_slice(body).map_err(|error| {
            let said = format!("an answer that cannot be read: {error}");
            ServiceFailure::unanswered(self.service, said, false, false)
        })
    }

    /// There is no answer, or only a part of it.
    fn broken(&self, error: reqwest::Error) -> ServiceFailure {
        let (is_connect, timed_out) = (error.is_connect(), error.is_timeout());
        let said = format!("{:#}", anyhow::Error::from(error));
        ServiceFailure::unanswered(self.service, said, is_connect, timed_out)
    }
}

impl ServiceFailure {
    /// After an answer with this status. `used_up`: it says that the money or a quota is.
    pub(super) fn of(status: u16, said: String, after: Option<Duration>, used_up: bool) -> Self {
        match status {
            402 => Self::Limit(said),
            400 | 401 | 429 if used_up => Self::Limit(said),
            429 => Self::Busy { said, after },
            // Whoever wants to send us somewhere else is not the service, so the address in the setting is wrong.
            300..=399 | 401 | 403 | 404 => Self::Refused(said),
            408 | 500..=599 => Self::Later {
                said,
                after,
                timed_out: false,
            },
            _ => Self::Never(said),
        }
    }

    /// Without a whole answer that can be read. Only who was never reached has not worked on it for sure.
    pub(super) fn unanswered(
        service: &str,
        said: String,
        is_connect: bool,
        timed_out: bool,
    ) -> Self {
        warn!(
            service,
            is_connect, timed_out, "a service has given no answer"
        );
        match is_connect {
            true => Self::Busy { said, after: None },
            false => Self::Later {
                said,
                after: None,
                timed_out,
            },
        }
    }
}

/// For whoever runs a command.
fn said(status: StatusCode, body: &str) -> String {
    let body: String = body.trim().chars().take(MAX_SAID).collect();
    match &*body {
        "" => status.to_string(),
        body => format!("{status}: {body}"),
    }
}

/// How long the service wants us to wait. The other form of this header, a date, is not one that these services use.
fn after(headers: &HeaderMap) -> Option<Duration> {
    let seconds = headers.get(RETRY_AFTER)?.to_str().ok()?;
    seconds.trim().parse().ok().map(Duration::from_secs)
}

/// All that the log gets to know of what a service has said. Its message can repeat what people have said.
pub(super) fn note(service: &str, status: u16, kind: Option<&str>, request_id: Option<&str>) {
    let (kind, request_id) = (kind.filter(is_a_name), request_id.filter(is_a_name));
    warn!(
        service,
        status, kind, request_id, "a service has refused a request"
    );
}

/// Whether it is a name out of a program, such as rate_limit_error, and nothing that somebody could have said.
pub(super) fn is_a_name(text: &&str) -> bool {
    let fits = |letter: char| letter.is_ascii_alphanumeric() || "_-.".contains(letter);
    text.len() <= 64 && text.chars().all(fits)
}

/// More of them make one of the services bill at least 20 seconds for each request.
const MAX_SENT_TERMS: usize = 100;
/// They mean something to the services, or are refused by one of them.
const SIGNS: [char; 7] = ['<', '>', '{', '}', '[', ']', '\\'];

/// What goes along with the audio of a recording: the names of its people, the title of the meeting, and what the host
/// has typed, in this order and each once.
///
/// Nobody wrote the names and the title for this. So signs that a service does not take are cut out of them, and what is
/// too long or has too many words then is left out.
pub fn terms<'a>(
    names: impl IntoIterator<Item = &'a str>,
    title: &'a str,
    typed: &'a [String],
) -> Vec<String> {
    let found = names.into_iter().chain([title]);
    let without_signs = found.map(|text| text.replace(SIGNS, " "));
    let that_fit = without_signs.filter_map(|text| clean_terms(&[text]).ok());
    let mut seen = HashSet::new();
    let all = that_fit.flatten().chain(typed.iter().cloned());
    all.filter(|term| seen.insert(term.clone()))
        .take(MAX_SENT_TERMS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::cutting::{Piece, place};
    use super::super::summary::SummaryFailure;
    use super::*;

    #[test]
    fn names_come_first_then_the_title_then_what_the_host_has_typed() {
        let typed = ["田んぼ", "参加者B"].map(String::from);
        assert_eq!(
            terms(["参加者A", "参加者B", "参加者A"], "定例 <公開>", &typed),
            ["参加者A", "参加者B", "定例 公開", "田んぼ"]
        );
    }

    #[test]
    fn a_title_that_no_service_takes_is_left_out() {
        let typed = ["田んぼ".to_owned()];
        for title in ["", "[]", &"あ".repeat(51), "one two three four five six"] {
            assert_eq!(terms(["参加者A"], title, &typed), ["参加者A", "田んぼ"]);
        }
        let long = "あ".repeat(50);
        assert_eq!(terms([], &long, &[]), std::slice::from_ref(&long));
    }

    #[test]
    fn no_more_than_a_hundred_go_along() {
        let names: Vec<String> = (0..60).map(|number| format!("参加者{number}")).collect();
        let typed: Vec<String> = (0..80).map(|number| format!("言葉{number}")).collect();
        let sent = terms(names.iter().map(String::as_str), "定例", &typed);
        assert_eq!(sent.len(), 100);
        assert_eq!(
            (&*sent[59], &*sent[60], &*sent[99]),
            ("参加者59", "定例", "言葉38")
        );
    }

    #[test]
    fn only_names_get_into_the_log() {
        for name in [
            "rate_limit_error",
            "InvalidArgument",
            "req_011CSHoEeqs5C35K",
        ] {
            assert!(is_a_name(&name), "{name}");
        }
        let long = "a".repeat(65);
        for text in [
            "good evening",
            "こんばんは",
            "sanka.a@example.com",
            "a\nb",
            &long,
        ] {
            assert!(!is_a_name(&text), "{text}");
        }
    }

    #[test]
    fn nobody_sees_the_samples_in_debug_output() {
        let sound = Sound(Bytes::from_static(&[1, 2, 3, 4]));
        assert_eq!(format!("{sound:?}"), "Sound(4 bytes)");
    }

    #[test]
    fn nobody_sees_what_was_said_in_debug_output() {
        let written = Written {
            words: vec![Word {
                text: "カエル".into(),
                start_ms: 100,
                end_ms: 900,
            }],
            kept: None,
        };
        let placed = place(written.words.clone(), &[Piece::from((0, 48_000))]);
        assert_eq!(
            format!("{written:?} {placed:?}"),
            "Written { words: [Word(100 to 900 ms)], kept: None } [Placed(100 to 900 ms)]"
        );
        // A service can repeat it.
        let said = || "カエル".to_owned();
        for failure in [
            ServiceFailure::Refused(said()),
            ServiceFailure::Limit(said()),
            ServiceFailure::of(429, said(), Some(Duration::from_secs(7)), false),
            ServiceFailure::of(500, said(), None, false),
            ServiceFailure::Never(said()),
        ] {
            let shown = format!("{:?}", SummaryFailure::Service(failure));
            assert!(!shown.contains("カエル"), "{shown}");
        }
    }
}
