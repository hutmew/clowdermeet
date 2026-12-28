//! The variables `SPEECH_…` and `SUMMARY_…`.

use std::fmt;

use anyhow::{Context, bail, ensure};
use axum::http::HeaderValue;
use tracing::warn;
use url::Url;

/// Which services make texts, and how much they may cost in a day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSettings {
    pub service: SpeechService,
    pub key: Key,
    /// Without a slash at the end.
    pub url: String,
    /// How much audio may be sent to a service outside in a day.
    pub hours_per_day: u32,
    /// None: this server makes no summaries.
    pub summary: Option<SummarySettings>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechService {
    ElevenLabs,
    Azure,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummarySettings {
    pub key: Key,
    pub model: String,
    /// Without a slash at the end.
    pub url: String,
    /// How many tokens the summaries of a day may use, those out counted five times.
    pub tokens_per_day: u64,
}

/// What an account with a service is used with. It gets into a header as it is.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// Only for the request to its service.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// It ends up in logs, together with the rest of the configuration.
impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(redacted)")
    }
}

const ELEVENLABS_URL: &str = "https://api.elevenlabs.io";
const CLAUDE_URL: &str = "https://api.anthropic.com";
const CLAUDE_MODEL: &str = "claude-opus-5-6";
const HOURS_PER_DAY: u32 = 20;
const TOKENS_PER_DAY: u64 = 2_500_000;
/// So that one order always fits.
const MIN_TOKENS_PER_DAY: u64 = 1_000_000;

/// What says nothing without `SPEECH_SERVICE`.
const BESIDE_THE_SERVICE: [&str; 7] = [
    "SPEECH_KEY",
    "SPEECH_URL",
    "SPEECH_HOURS_PER_DAY",
    "SUMMARY_KEY",
    "SUMMARY_MODEL",
    "SUMMARY_URL",
    "SUMMARY_TOKENS_PER_DAY",
];
/// What says nothing without `SUMMARY_KEY`.
const BESIDE_THE_SUMMARY_KEY: [&str; 3] =
    ["SUMMARY_MODEL", "SUMMARY_URL", "SUMMARY_TOKENS_PER_DAY"];

/// Whether this is the name of one of these variables.
pub(super) fn is_known(name: &str) -> bool {
    name == "SPEECH_SERVICE" || BESIDE_THE_SERVICE.contains(&name)
}

impl TextSettings {
    /// `var` gives the value of a variable, and None if it is empty. None without `SPEECH_SERVICE`: this server makes
    /// no transcripts. An error names the variable and never its value.
    pub fn read(var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Option<Self>> {
        // To take a variable away is how its part is turned off. But it can be a slip as well.
        let warn_without = |missing: &str, others: &[&str], what: &str| {
            if let Some(name) = others.iter().find(|name| var(name).is_some()) {
                warn!(
                    "{name} is set, but {missing} is not. Without it this server makes no {what}"
                );
            }
        };
        let Some(service) = var("SPEECH_SERVICE") else {
            warn_without("SPEECH_SERVICE", &BESIDE_THE_SERVICE, "transcripts");
            return Ok(None);
        };
        let service = match service.trim() {
            "elevenlabs" => SpeechService::ElevenLabs,
            "azure" => SpeechService::Azure,
            _ => bail!("SPEECH_SERVICE has to be elevenlabs or azure"),
        };
        let key = var("SPEECH_KEY");
        let key = key.context(
            "SPEECH_KEY is not set. With SPEECH_SERVICE it has to be the key of the account there",
        )?;
        let url = match (var("SPEECH_URL"), service) {
            (Some(url), _) => url_of("SPEECH_URL", &url)?,
            (None, SpeechService::ElevenLabs) => ELEVENLABS_URL.to_owned(),
            (None, SpeechService::Azure) => bail!(
                "SPEECH_URL is not set. With SPEECH_SERVICE=azure it has to be the address of the resource, such as \
                 https://NAME.cognitiveservices.azure.com"
            ),
        };
        let summary = match var("SUMMARY_KEY") {
            Some(key) => Some(SummarySettings::read(&key, &var)?),
            None => {
                warn_without("SUMMARY_KEY", &BESIDE_THE_SUMMARY_KEY, "summaries");
                None
            }
        };
        Ok(Some(Self {
            service,
            key: key_of("SPEECH_KEY", &key)?,
            url,
            hours_per_day: match var("SPEECH_HOURS_PER_DAY") {
                Some(hours) => number(&hours)
                    .filter(|hours| (1..=1000).contains(hours))
                    .context("SPEECH_HOURS_PER_DAY has to be a number from 1 to 1000")?,
                None => HOURS_PER_DAY,
            },
            summary,
        }))
    }
}

impl SummarySettings {
    fn read(key: &str, var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let model = var("SUMMARY_MODEL").map(|model| model.trim().to_owned());
        let model = model.unwrap_or_else(|| CLAUDE_MODEL.to_owned());
        ensure!(
            model.chars().all(|letter| letter.is_ascii_graphic()),
            "SUMMARY_MODEL has to be the name of a model, such as {CLAUDE_MODEL}"
        );
        Ok(Self {
            key: key_of("SUMMARY_KEY", key)?,
            model,
            url: match var("SUMMARY_URL") {
                Some(url) => url_of("SUMMARY_URL", &url)?,
                None => CLAUDE_URL.to_owned(),
            },
            tokens_per_day: match var("SUMMARY_TOKENS_PER_DAY") {
                Some(tokens) => number(&tokens)
                    .and_then(|tokens: i64| u64::try_from(tokens).ok())
                    .filter(|tokens| *tokens >= MIN_TOKENS_PER_DAY)
                    .context("SUMMARY_TOKENS_PER_DAY has to be a number from 1000000")?,
                None => TOKENS_PER_DAY,
            },
        })
    }
}

/// For the log, when the server starts.
impl fmt::Display for TextSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let service = match self.service {
            SpeechService::ElevenLabs => "elevenlabs",
            SpeechService::Azure => "azure",
        };
        let hours = self.hours_per_day;
        write!(
            f,
            "transcripts by {service}, up to {hours} hours of audio a day; "
        )?;
        match &self.summary {
            Some(SummarySettings {
                model,
                tokens_per_day,
                ..
            }) => write!(
                f,
                "summaries by {model}, up to {tokens_per_day} tokens a day"
            ),
            None => f.write_str("no summaries, because SUMMARY_KEY is not set"),
        }
    }
}

fn number<T: std::str::FromStr>(typed: &str) -> Option<T> {
    typed.trim().parse().ok()
}

/// One that no header could have would only fail in the first transcript.
fn key_of(name: &str, typed: &str) -> anyhow::Result<Key> {
    let key = typed.trim();
    // Not with the error, which could show it.
    let fits =
        HeaderValue::from_str(key).is_ok() && key.is_ascii() && !key.contains(char::is_whitespace);
    ensure!(fits, "{name} has a character in it that no key has");
    Ok(Key(key.to_owned()))
}

/// Whether a service with this address runs on this computer. There is no https on the way to it, so no proxy may stand
/// there: it would get the key and everything that people have said.
pub(super) fn is_here(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| crate::is_this_computer(&url))
}

/// The key and what people have said go there. So it is https, or this computer.
fn url_of(name: &str, typed: &str) -> anyhow::Result<String> {
    let url = Url::parse(typed.trim()).ok().filter(|url| {
        url.scheme() == "https" || (url.scheme() == "http" && crate::is_this_computer(url))
    });
    let url =
        url.with_context(|| format!("{name} has to be an address that begins with https://"))?;
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "{name} can have no user name, no ? and no # in it"
    );
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    type Variables<'a> = Vec<(&'a str, &'a str)>;

    fn read(variables: &[(&str, &str)]) -> anyhow::Result<Option<TextSettings>> {
        TextSettings::read(|name| {
            let found = variables.iter().rev().find(|(var, _)| *var == name);
            found.map(|(_, value)| (*value).to_owned())
        })
    }

    fn elevenlabs() -> Variables<'static> {
        vec![("SPEECH_SERVICE", "elevenlabs"), ("SPEECH_KEY", "one")]
    }

    /// The last one counts, so a test can add one that is wrong.
    fn with_summary() -> Variables<'static> {
        [elevenlabs(), vec![("SUMMARY_KEY", "two")]].concat()
    }

    #[test]
    fn a_setting_needs_a_service_and_a_key() {
        assert_eq!(read(&[]).unwrap(), None);
        let settings = read(&elevenlabs()).unwrap().unwrap();
        assert_eq!(settings.service, SpeechService::ElevenLabs);
        assert_eq!(settings.key.expose(), "one");
        assert_eq!(settings.url, "https://api.elevenlabs.io");
        assert_eq!(settings.hours_per_day, 20);
        assert_eq!(settings.summary, None);
        let summary = read(&with_summary()).unwrap().unwrap().summary.unwrap();
        assert_eq!(summary.key.expose(), "two");
        assert_eq!(summary.model, "claude-opus-5-6");
        assert_eq!(summary.url, "https://api.anthropic.com");
        assert_eq!(summary.tokens_per_day, 2_500_000);
        let settings = read(&[
            ("SPEECH_SERVICE", "azure"),
            ("SPEECH_KEY", " one "),
            ("SPEECH_URL", "https://Name.cognitiveservices.azure.com/"),
            ("SPEECH_HOURS_PER_DAY", "1000"),
            ("SUMMARY_KEY", "two"),
            ("SUMMARY_MODEL", "claude-sonnet-5-6"),
            ("SUMMARY_URL", "http://127.0.0.1:9/below"),
            ("SUMMARY_TOKENS_PER_DAY", "1000000"),
        ]);
        let settings = settings.unwrap().unwrap();
        assert_eq!(settings.service, SpeechService::Azure);
        assert_eq!(settings.key.expose(), "one");
        assert_eq!(settings.url, "https://name.cognitiveservices.azure.com");
        assert_eq!(settings.hours_per_day, 1000);
        let summary = settings.summary.unwrap();
        assert_eq!(summary.model, "claude-sonnet-5-6");
        assert_eq!(summary.url, "http://127.0.0.1:9/below");
        assert_eq!(summary.tokens_per_day, 1_000_000);
    }

    /// To take the first variable of a part away turns it off, whatever stands in the others.
    #[test]
    fn what_is_left_over_keeps_nothing_from_starting() {
        for name in BESIDE_THE_SERVICE {
            assert_eq!(read(&[(name, "wrong everywhere")]).unwrap(), None, "{name}");
        }
        for name in BESIDE_THE_SUMMARY_KEY {
            let left = [elevenlabs(), vec![(name, "wrong everywhere")]].concat();
            assert_eq!(read(&left).unwrap().unwrap().summary, None, "{name}");
        }
    }

    #[test]
    fn a_setting_that_cannot_work_is_named_without_its_value() {
        const WRONG: [(&str, &[&str]); 8] = [
            (
                "SPEECH_SERVICE",
                &["letmein", "ElevenLabs", "azure,elevenlabs"],
            ),
            (
                "SPEECH_KEY",
                &["letmein letmein", "letmein\n2", "letmeinキー"],
            ),
            (
                "SUMMARY_KEY",
                &["letmein letmein", "letmein\n2", "letmeinキー"],
            ),
            (
                "SPEECH_URL",
                &[
                    "letmein",
                    "http://letmein.example.com",
                    "http://192.0.2.1",
                    "ftp://127.0.0.1",
                    "https://letmein@example.com",
                    "https://example.com/?key=letmein",
                    "https://example.com/#letmein",
                ],
            ),
            (
                "SUMMARY_URL",
                &[
                    "letmein",
                    "http://letmein.example.com",
                    "https://a:b@example.com",
                ],
            ),
            (
                "SPEECH_HOURS_PER_DAY",
                &["letmein", "0", "1001", "-1", "1.5", "1,000"],
            ),
            (
                "SUMMARY_TOKENS_PER_DAY",
                &["letmein", "999999", "-1000000", "99999999999999999999"],
            ),
            ("SUMMARY_MODEL", &["letmein letmein", "モデル"]),
        ];
        for (name, values) in WRONG {
            for value in values {
                let wrong = [with_summary(), vec![(name, value)]].concat();
                let error = format!("{:#}", read(&wrong).expect_err(value));
                assert!(error.starts_with(name), "{value}: {error}");
                assert!(!error.contains("letmein"), "{error}");
                assert!(value.len() < 2 || !error.contains(value), "{error}");
            }
        }
        let error = |variables: &[(&str, &str)]| read(variables).unwrap_err().to_string();
        assert!(error(&[("SPEECH_SERVICE", "azure")]).starts_with("SPEECH_KEY"));
        let without_address = [("SPEECH_SERVICE", "azure"), ("SPEECH_KEY", "letmein")];
        assert!(error(&without_address).starts_with("SPEECH_URL"));
    }

    #[test]
    fn nobody_sees_a_key_in_the_log() {
        let settings = [
            ("SPEECH_SERVICE", "elevenlabs"),
            ("SPEECH_KEY", "letmein-one"),
            ("SUMMARY_KEY", "letmein-two"),
        ];
        let settings = read(&settings).unwrap().unwrap();
        let debug = format!("{settings:?}");
        assert!(!debug.contains("letmein"), "{debug}");
        assert_eq!(
            settings.to_string(),
            "transcripts by elevenlabs, up to 20 hours of audio a day; summaries by claude-opus-5-6, up to 2500000 \
             tokens a day"
        );
        let settings = read(&elevenlabs()).unwrap().unwrap().to_string();
        assert!(settings.ends_with("no summaries, because SUMMARY_KEY is not set"));
    }
}
