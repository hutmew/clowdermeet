//! How a service is asked over HTTP, and how one request can end badly. The adapters below `speech` and `summary` have
//! this in common. The one for Claude goes through a crate and shares only the failures.

use std::fmt;
use std::time::Duration;

use reqwest::header::{DATE, HeaderMap, RETRY_AFTER};
use reqwest::{Client, RequestBuilder, Response, StatusCode, redirect, retry};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tracing::warn;

use super::settings::is_here;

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
    /// Not now either, and it wants nobody to try again by themselves: a 429 or 5xx that says so.
    Enough {
        said: String,
        /// It has not worked on it, as with `Busy`.
        is_free: bool,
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
            Self::Enough { is_free, .. } => write!(f, "Enough(free: {is_free})"),
            Self::Never(_) => f.write_str("Never"),
        }
    }
}

/// Whoever has not taken the connection by then is not there.
const TO_CONNECT: Duration = Duration::from_secs(10);
/// A service can answer with a whole page.
const MAX_SAID: usize = 2_000;
/// In bytes. What a service writes of five minutes or about a whole talk is far below that, and an answer without an end
/// would fill the memory of the whole server.
pub(super) const MAX_ANSWER: usize = 8 << 20;

/// For the service with this address. It sends everything once: the worker counts each request and does all waiting. And
/// it follows nobody to another address, because whoever sends us there would get the key and what people have said.
pub(super) fn client(url: &str) -> reqwest::Result<Client> {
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
pub(super) struct Errors {
    /// Like `Speech::id` and `Provider::id`.
    pub service: &'static str,
    /// The names that the service has for an error, out of the body of its answer. The last one says the most.
    pub codes: fn(&Value) -> Vec<&str>,
    /// Those of them that say that the money or a quota is used up.
    pub used_up: &'static [&'static str],
    /// Those that say that it does not take the key or the account as it is, whatever the status is.
    pub refused: &'static [&'static str],
}

/// What came back, whatever it says.
pub(super) struct Reply {
    pub status: StatusCode,
    after: Option<Duration>,
    is_enough: bool,
    body: Vec<u8>,
}

impl Errors {
    pub(super) async fn sent(&self, request: RequestBuilder) -> Result<Reply, ServiceFailure> {
        let mut answer = request.send().await.map_err(|error| self.broken(error))?;
        let status = answer.status();
        let (after, is_enough) = (after(answer.headers()), is_enough(answer.headers()));
        let mut body = Vec::new();
        let taken = self.take(&mut answer, &mut body).await;
        // What the service did is known by any other status, whatever becomes of the rest.
        if status.is_success() {
            taken?;
        }
        Ok(Reply {
            status,
            after,
            is_enough,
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
    pub(super) fn body(&self, reply: Reply) -> Result<Vec<u8>, ServiceFailure> {
        let Reply {
            status,
            after,
            is_enough,
            body,
        } = reply;
        if status.is_success() {
            return Ok(body);
        }
        let error = error_in(&body);
        let codes = (self.codes)(&error);
        note(self.service, status.as_u16(), codes.last().copied(), None);
        let said = said(status, &String::from_utf8_lossy(&body));
        if has_one(&codes, self.refused) {
            return Err(ServiceFailure::Refused(said));
        }
        let used_up = has_one(&codes, self.used_up);
        let failure = ServiceFailure::of(status.as_u16(), said, after, used_up);
        Err(match failure {
            ServiceFailure::Busy { said, .. } if is_enough => ServiceFailure::Enough {
                said,
                is_free: true,
            },
            ServiceFailure::Later { said, .. } if is_enough => ServiceFailure::Enough {
                said,
                is_free: false,
            },
            failure => failure,
        })
    }

    /// Whether an answer that says that something is wrong has one of these names for it.
    pub(super) fn has(&self, reply: &Reply, names: &[&str]) -> bool {
        !reply.status.is_success() && has_one(&(self.codes)(&error_in(&reply.body)), names)
    }

    /// After an answer that began well and says further down, with these names, that the service has failed. So it has
    /// worked on it, whatever it says now.
    pub(super) fn failed(&self, codes: &[&str], message: &str) -> ServiceFailure {
        note(self.service, 200, codes.last().copied(), None);
        let message = format!("{} {message}", codes.join(" "));
        let said = said(StatusCode::OK, &message);
        if has_one(codes, self.refused) {
            ServiceFailure::Refused(said)
        } else if has_one(codes, self.used_up) {
            ServiceFailure::Limit(said)
        } else {
            ServiceFailure::Later {
                said,
                after: None,
                timed_out: false,
            }
        }
    }

    pub(super) fn read<T: DeserializeOwned>(&self, body: &[u8]) -> Result<T, ServiceFailure> {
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

/// Null if it is no JSON. Between us and the service there can be something that answers in a way of its own.
fn error_in(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap_or(Value::Null)
}

pub(super) fn has_one(codes: &[&str], names: &[&str]) -> bool {
    codes.iter().any(|code| names.contains(code))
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

/// How long the service wants us to wait. OpenAI says it in milliseconds first. `Retry-After` is a number of seconds or a
/// date.
fn after(headers: &HeaderMap) -> Option<Duration> {
    let text = |name: &str| Some(headers.get(name)?.to_str().ok()?.trim());
    let number = |name: &str| text(name)?.parse().ok();
    let until = || {
        // By the clock of the service, because ours can be wrong.
        let now = seconds_at(text(DATE.as_str())?)?;
        let seconds = seconds_at(text(RETRY_AFTER.as_str())?)? - now;
        seconds.try_into().ok()
    };
    let exact = number("retry-after-ms").map(Duration::from_millis);
    exact.or_else(|| {
        let seconds = number(RETRY_AFTER.as_str()).or_else(until);
        seconds.map(Duration::from_secs)
    })
}

/// Out of `Tue, 29 Dec 2026 09:00:00 GMT`, counted from the same moment for every date. HTTP has older forms too, which
/// nobody may send any more.
fn seconds_at(date: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec", "Jan", "Feb",
    ];
    let parts: Vec<&str> = date.split([' ', ':']).collect();
    let [_, day, month, year, hour, minute, second, "GMT"] = parts[..] else {
        return None;
    };
    let number = |text: &str| text.parse::<u16>().ok().map(i64::from);
    // A year begins in March here, so that a 29 February is its last day.
    let month = MONTHS.iter().position(|name| *name == month)? as i64;
    let year = number(year)? - i64::from(month >= 10);
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5;
    let hours = 24 * (days + number(day)?) + number(hour)?;
    Some(60 * (60 * hours + number(minute)?) + number(second)?)
}

/// OpenAI says so in a header of its own, also beside a time to wait: stop then.
fn is_enough(headers: &HeaderMap) -> bool {
    let again = headers.get("x-should-retry");
    again.is_some_and(|again| again.as_bytes().eq_ignore_ascii_case(b"false"))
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn the_exact_time_to_wait_comes_first() {
        let wait = |headers: &[(&'static str, &'static str)]| {
            let headers = headers
                .iter()
                .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()));
            after(&headers.collect())
        };
        let ms = |ms| Some(Duration::from_millis(ms));
        assert_eq!(wait(&[]), None);
        assert_eq!(wait(&[("retry-after", "7")]), ms(7_000));
        let both = [("retry-after", "7"), ("retry-after-ms", "6500")];
        assert_eq!(wait(&both), ms(6_500));
        let unreadable = [("retry-after", " 7 "), ("retry-after-ms", "soon")];
        assert_eq!(wait(&unreadable), ms(7_000));
        // Then the worker waits as long as it would without it.
        for other in ["Tue, 29 Dec 2026 09:00:00 GMT", "-1", ""] {
            assert_eq!(wait(&[("retry-after", other)]), None, "{other}");
        }

        for (now, then, seconds) in [
            (
                "Tue, 29 Dec 2026 08:59:53 GMT",
                "Tue, 29 Dec 2026 09:00:00 GMT",
                Some(7),
            ),
            (
                "Thu, 31 Dec 2026 23:59:30 GMT",
                "Fri, 01 Jan 2027 00:00:30 GMT",
                Some(60),
            ),
            (
                "Mon, 28 Feb 2028 12:00:00 GMT",
                "Wed, 01 Mar 2028 12:00:00 GMT",
                Some(2 * 86_400),
            ),
            (
                "Sun, 28 Feb 2027 12:00:00 GMT",
                "Mon, 01 Mar 2027 12:00:00 GMT",
                Some(86_400),
            ),
            (
                "Fri, 01 Jan 2027 00:00:00 GMT",
                "Sat, 01 Jan 2028 00:00:00 GMT",
                Some(365 * 86_400),
            ),
            (
                "Tue, 29 Dec 2026 09:00:00 GMT",
                "Tue, 29 Dec 2026 09:00:00 GMT",
                Some(0),
            ),
            // It is over, or it is no such date.
            (
                "Tue, 29 Dec 2026 09:00:00 GMT",
                "Tue, 29 Dec 2026 08:59:59 GMT",
                None,
            ),
            (
                "Tue, 29 Dec 2026 09:00:00 GMT",
                "Tuesday, 29-Dec-26 09:00:07 GMT",
                None,
            ),
            (
                "Tue, 29 Dec 2026 09:00:00 GMT",
                "Tue Dec 29 09:00:07 2026",
                None,
            ),
            (
                "Tue, 29 Dec 2026 09:00:00 GMT",
                "Tue, 29 Dez 2026 09:00:07 GMT",
                None,
            ),
            (
                "Tue, 29 Dec 2026 09:00:00 GMT",
                "Tue, 29 Dec 2026 09:00:-7 GMT",
                None,
            ),
        ] {
            let found = wait(&[("date", now), ("retry-after", then)]);
            assert_eq!(found, seconds.map(Duration::from_secs), "{now} {then}");
        }
        let all = [
            ("date", "Tue, 29 Dec 2026 09:00:00 GMT"),
            ("retry-after", "Tue, 29 Dec 2026 09:00:07 GMT"),
            ("retry-after-ms", "6500"),
        ];
        assert_eq!(wait(&all), ms(6_500));
    }
}
