//! The variables `SPEECH_…` and `SUMMARY_…`, and what a key, a model and an address have to look like, wherever they are
//! typed.

use std::fmt;

use anyhow::{Context, bail, ensure};
use axum::http::HeaderValue;
use clowdermeet_protocol::{HOURS_PER_DAY, MAX_HOURS_PER_DAY, MIN_TOKENS_PER_DAY, TOKENS_PER_DAY};
pub use clowdermeet_protocol::{SpeechService, SummaryService};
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummarySettings {
    pub service: SummaryService,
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
    /// One that was looked at when somebody saved it.
    pub(super) fn new(key: String) -> Self {
        Self(key)
    }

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
/// Behind the name of a resource.
const AZURE_HOST: &str = ".cognitiveservices.azure.com";

/// What says nothing about speech without `SPEECH_SERVICE`.
const BESIDE_THE_SPEECH_SERVICE: [&str; 3] = ["SPEECH_KEY", "SPEECH_URL", "SPEECH_HOURS_PER_DAY"];
/// All of them but `SPEECH_SERVICE`.
const BESIDE_THE_SERVICE: [&str; 8] = [
    "SPEECH_KEY",
    "SPEECH_URL",
    "SPEECH_HOURS_PER_DAY",
    "SUMMARY_SERVICE",
    "SUMMARY_KEY",
    "SUMMARY_MODEL",
    "SUMMARY_URL",
    "SUMMARY_TOKENS_PER_DAY",
];
/// What says nothing without `SUMMARY_KEY`.
const BESIDE_THE_SUMMARY_KEY: [&str; 4] = [
    "SUMMARY_SERVICE",
    "SUMMARY_MODEL",
    "SUMMARY_URL",
    "SUMMARY_TOKENS_PER_DAY",
];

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
                    "{name} is set, but {missing} is not. Without it .env sets no service for {what}"
                );
            }
        };
        let Some(service) = var("SPEECH_SERVICE") else {
            warn_without("SPEECH_SERVICE", &BESIDE_THE_SPEECH_SERVICE, "transcripts");
            // `SummarySettings::alone` reads the summaries of such a server, and for them SUMMARY_KEY is enough.
            if var("SUMMARY_KEY").is_none() {
                warn_without("SUMMARY_KEY", &BESIDE_THE_SUMMARY_KEY, "summaries");
            }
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
                    .filter(|hours| (1..=MAX_HOURS_PER_DAY).contains(hours))
                    .context("SPEECH_HOURS_PER_DAY has to be a number from 1 to 1000")?,
                None => HOURS_PER_DAY,
            },
            summary,
        }))
    }
}

/// What this server knows about a service for summaries.
pub(super) trait Known {
    /// Where it is, and the model that is asked there, unless another one is set.
    fn usual(self) -> (&'static str, &'static str);

    /// How its keys begin, and the names of its models.
    fn signs(self) -> (&'static [&'static str], &'static str);
}

impl Known for SummaryService {
    fn usual(self) -> (&'static str, &'static str) {
        match self {
            Self::Anthropic => ("https://api.anthropic.com", "claude-opus-5-6"),
            Self::OpenAi => ("https://api.openai.com", "gpt-6.2-sol"),
            Self::Google => ("https://generativelanguage.googleapis.com", "gemini-helium"),
        }
    }

    /// OpenAI has older keys too, with nothing in them that tells them from those of others.
    fn signs(self) -> (&'static [&'static str], &'static str) {
        match self {
            Self::Anthropic => (&["sk-ant-"], "claude-"),
            Self::OpenAi => (&["sk-proj-", "sk-svcacct-"], "gpt-"),
            Self::Google => (&["AIza", "AQ."], "gemini-"),
        }
    }
}

/// How the keys of a speech service begin. ElevenLabs has older ones too, and those of Azure have no sign at all.
fn signs_of_speech(service: SpeechService) -> &'static [&'static str] {
    match service {
        SpeechService::ElevenLabs => &["sk_"],
        SpeechService::Azure => &[],
    }
}

/// The service whose keys begin like this one, if it is another one than `chosen`. For a key that somebody types on a
/// screen, where all five services are close to each other.
pub(super) fn owner_of_foreign_key(key: &str, chosen: &str) -> Option<&'static str> {
    let speech = SpeechService::ALL.map(|service| (service.id(), signs_of_speech(service)));
    let summary = SummaryService::ALL.map(|service| (service.id(), service.signs().0));
    let mut all = speech.into_iter().chain(summary);
    let is_its = |signs: &[&str]| signs.iter().any(|sign| key.starts_with(sign));
    let owner = all.find(|(_, signs)| is_its(signs))?.0;
    (owner != chosen).then_some(owner)
}

/// The other service whose models are called like this one.
pub(super) fn owner_of_foreign_model(
    model: &str,
    chosen: SummaryService,
) -> Option<SummaryService> {
    let mut others = SummaryService::ALL.into_iter();
    others.find(|other| *other != chosen && model.starts_with(other.signs().1))
}

/// Where the services are for a setting that somebody has saved on a screen. Nobody can type an address there, because
/// whoever could would have the server send keys and voices to a place of theirs. But an operator can put something of
/// their own in between, and so do the tests: a variable for each service, and one that is not set is the usual address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Addresses {
    speech: [Option<String>; 2],
    summary: [Option<String>; 3],
}

impl Addresses {
    const SPEECH: [&str; 2] = ["SPEECH_URL_ELEVENLABS", "SPEECH_URL_AZURE"];
    const SUMMARY: [&str; 3] = [
        "SUMMARY_URL_ANTHROPIC",
        "SUMMARY_URL_OPENAI",
        "SUMMARY_URL_GOOGLE",
    ];

    /// `var` as in `TextSettings::read`. The checks are those of `SPEECH_URL` and `SUMMARY_URL`.
    pub fn read(var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let one = |name: &str, service: &str| {
            let Some(typed) = var(name) else {
                return Ok(None);
            };
            let url = url_of(name, &typed)?;
            if let Some(other) = owner_of(&url).filter(|other| *other != service) {
                bail!("{name} looks like the address of {other}, but it is for {service}");
            }
            Ok(Some(url))
        };
        let mut addresses = Self::default();
        for (place, service) in SpeechService::ALL.into_iter().enumerate() {
            addresses.speech[place] = one(Self::SPEECH[place], service.id())?;
        }
        for (place, service) in SummaryService::ALL.into_iter().enumerate() {
            addresses.summary[place] = one(Self::SUMMARY[place], service.id())?;
        }
        Ok(addresses)
    }

    /// Without a slash at the end. An address from `.env` counts for every resource of Azure.
    pub(super) fn of_speech(&self, service: SpeechService, resource: Option<&str>) -> String {
        let place = SpeechService::ALL.iter().position(|one| *one == service);
        let set = place.and_then(|place| self.speech[place].clone());
        set.unwrap_or_else(|| match service {
            SpeechService::ElevenLabs => ELEVENLABS_URL.to_owned(),
            // The name was looked at when it was saved.
            SpeechService::Azure => format!("https://{}{AZURE_HOST}", resource.unwrap_or_default()),
        })
    }

    pub(super) fn of_summary(&self, service: SummaryService) -> String {
        let place = SummaryService::ALL.iter().position(|one| *one == service);
        let set = place.and_then(|place| self.summary[place].clone());
        set.unwrap_or_else(|| service.usual().0.to_owned())
    }
}

/// The service that usually has this address.
fn owner_of(url: &str) -> Option<&'static str> {
    let host = |url: &str| Url::parse(url).ok()?.host_str().map(str::to_owned);
    let this = host(url)?;
    let mut summary = SummaryService::ALL.into_iter();
    if host(ELEVENLABS_URL).as_deref() == Some(&*this) {
        Some(SpeechService::ElevenLabs.id())
    } else if this.ends_with(AZURE_HOST) {
        Some(SpeechService::Azure.id())
    } else {
        let service = summary.find(|service| host(service.usual().0).as_deref() == Some(&*this));
        service.map(SummaryService::id)
    }
}

impl SummarySettings {
    /// What `.env` says about summaries on a server where it says nothing about speech. That one can come from a screen.
    pub fn alone(var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Option<Self>> {
        let key = var("SUMMARY_KEY").filter(|_| var("SPEECH_SERVICE").is_none());
        key.map(|key| Self::read(&key, var)).transpose()
    }

    fn read(key: &str, var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let service = match var("SUMMARY_SERVICE").as_deref().map(str::trim) {
            // Settings from before there was a second one do not say it.
            None | Some("anthropic") => SummaryService::Anthropic,
            Some("openai") => SummaryService::OpenAi,
            Some("google") => SummaryService::Google,
            Some(_) => bail!("SUMMARY_SERVICE has to be anthropic, openai or google"),
        };
        let (usual_url, usual_model) = service.usual();
        let model = var("SUMMARY_MODEL").map(|model| model.trim().to_owned());
        let model = model.unwrap_or_else(|| usual_model.to_owned());
        ensure!(
            model.chars().all(|letter| letter.is_ascii_graphic()),
            "SUMMARY_MODEL has to be the name of a model, such as {usual_model}"
        );
        let settings = Self {
            service,
            key: key_of("SUMMARY_KEY", key)?,
            model,
            url: match var("SUMMARY_URL") {
                Some(url) => url_of("SUMMARY_URL", &url)?,
                None => usual_url.to_owned(),
            },
            tokens_per_day: match var("SUMMARY_TOKENS_PER_DAY") {
                Some(tokens) => number(&tokens)
                    .and_then(|tokens: i64| u64::try_from(tokens).ok())
                    .filter(|tokens| *tokens >= MIN_TOKENS_PER_DAY)
                    .context("SUMMARY_TOKENS_PER_DAY has to be a number from 1000000")?,
                None => TOKENS_PER_DAY,
            },
        };
        for (name, other) in settings.left_over() {
            let (service, other) = (service.id(), other.id());
            let said = format!(
                "{name} looks like one for {other}, but the summaries are made by {service}. SUMMARY_SERVICE says by whom"
            );
            // The first summary would give the key for one service to another. With its address, what people have said
            // would go there too, and they are told the name of the service that is set.
            ensure!(name == "SUMMARY_MODEL", said);
            warn!("{said}");
        }
        Ok(settings)
    }

    /// The variables that look as if they were for another service, and for which. Whoever changes the service has to
    /// change each of them.
    fn left_over(&self) -> Vec<(&'static str, SummaryService)> {
        let others = SummaryService::ALL.into_iter();
        let others: Vec<_> = others.filter(|other| *other != self.service).collect();
        let host = |url: &str| Url::parse(url).ok()?.host_str().map(str::to_owned);
        let host_of = |service: SummaryService| host(service.usual().0);
        let its_host = host(&self.url);
        let find = |is_for: &dyn Fn(SummaryService) -> bool| {
            others.iter().copied().find(|other| is_for(*other))
        };
        let has_key = |other: SummaryService| {
            let begins = |begin: &&str| self.key.expose().starts_with(begin);
            other.signs().0.iter().any(begins)
        };
        let has_model = |other: SummaryService| self.model.starts_with(other.signs().1);
        // With an address of their own, operators can have something there that takes any key and any model.
        let is_usual = its_host == host_of(self.service);
        let found = [
            ("SUMMARY_KEY", find(&has_key).filter(|_| is_usual)),
            ("SUMMARY_MODEL", find(&has_model).filter(|_| is_usual)),
            ("SUMMARY_URL", find(&|other| its_host == host_of(other))),
        ];
        let found = found.into_iter();
        found
            .filter_map(|(name, other)| Some((name, other?)))
            .collect()
    }
}

/// For the log, when the server starts.
impl fmt::Display for TextSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let service = self.service.id();
        let hours = self.hours_per_day;
        write!(
            f,
            "transcripts by {service}, up to {hours} hours of audio a day; "
        )?;
        match &self.summary {
            Some(summary) => summary.fmt(f),
            None => f.write_str("no service for summaries in .env, because SUMMARY_KEY is not set"),
        }
    }
}

impl fmt::Display for SummarySettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (service, model, tokens) = (self.service.id(), &self.model, self.tokens_per_day);
        write!(
            f,
            "summaries by {service} with {model}, up to {tokens} tokens a day"
        )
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
        assert_eq!(summary.service, SummaryService::Anthropic);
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

    /// What is set for one of them besides its key is no matter of the others.
    #[test]
    fn each_summary_service_has_its_own_address_and_model() {
        let summary = |more: &[(&'static str, &'static str)]| {
            let settings = [with_summary(), more.to_vec()].concat();
            read(&settings).unwrap().unwrap().summary.unwrap()
        };
        for (name, service, url, model) in [
            (
                " anthropic ",
                SummaryService::Anthropic,
                "https://api.anthropic.com",
                "claude-opus-5-6",
            ),
            (
                "openai",
                SummaryService::OpenAi,
                "https://api.openai.com",
                "gpt-6.2-sol",
            ),
            (
                "google",
                SummaryService::Google,
                "https://generativelanguage.googleapis.com",
                "gemini-helium",
            ),
        ] {
            let usual = summary(&[("SUMMARY_SERVICE", name)]);
            assert_eq!((usual.service, &*usual.url), (service, url));
            assert_eq!((&*usual.model, usual.key.expose()), (model, "two"));
            assert_eq!(usual.tokens_per_day, 2_500_000);
            let other = summary(&[
                ("SUMMARY_SERVICE", name),
                ("SUMMARY_MODEL", "another-one"),
                ("SUMMARY_URL", "https://example.com/below/"),
            ]);
            assert_eq!(other.service, service);
            assert_eq!(
                (&*other.url, &*other.model),
                ("https://example.com/below", "another-one")
            );
            let settings = [with_summary(), vec![("SUMMARY_SERVICE", name)]].concat();
            let line = read(&settings).unwrap().unwrap().to_string();
            let expected = format!("summaries by {} with {model}, up to", name.trim());
            assert!(line.contains(&expected), "{line}");
        }
        assert_eq!(summary(&[]), summary(&[("SUMMARY_SERVICE", "anthropic")]));
    }

    /// Whoever changes the service can forget a part of it.
    #[test]
    fn what_is_left_from_another_service_is_noticed() {
        use SummaryService::{Anthropic, Google, OpenAi};
        let left_over = |service, [key, model, url]: [&str; 3]| {
            let settings = SummarySettings {
                service,
                key: Key(key.to_owned()),
                model: model.to_owned(),
                url: url.to_owned(),
                tokens_per_day: TOKENS_PER_DAY,
            };
            settings.left_over()
        };
        let (key, model, url) = ("SUMMARY_KEY", "SUMMARY_MODEL", "SUMMARY_URL");
        let all = [
            (Anthropic, "sk-ant-one", "claude-sonnet-5-6"),
            (OpenAi, "sk-proj-one", "gpt-6.3-astra"),
            (Google, "AQ.one", "gemini-4-neon"),
        ];
        for (service, its_key, its_model) in all {
            let its_url = service.usual().0;
            let own = [its_key, its_model, its_url];
            assert_eq!(left_over(service, own), []);
            // Nobody can tell whose these are.
            assert_eq!(left_over(service, ["sk-one", "o9", its_url]), []);
            for (other, other_key, other_model) in all.iter().filter(|(of, ..)| *of != service) {
                let found = left_over(service, [other_key, its_model, its_url]);
                assert_eq!(found, [(key, *other)]);
                let found = left_over(service, [its_key, other_model, its_url]);
                assert_eq!(found, [(model, *other)]);
                let below = format!("{}/below", other.usual().0);
                let found = left_over(service, [other_key, other_model, &below]);
                assert_eq!(found, [(url, *other)]);
                // Something of the operator that knows more than one of them.
                let between = [*other_key, *other_model, "https://models.example.com"];
                assert_eq!(left_over(service, between), []);
            }
        }
        for (service, value) in [("openai", "sk-ant-letmein"), ("google", "sk-ant-letmein")] {
            let left = [("SUMMARY_SERVICE", service), (key, value)];
            let error = read(&[elevenlabs(), left.to_vec()].concat()).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!(
                    "SUMMARY_KEY looks like one for anthropic, but the summaries are made by {service}. SUMMARY_SERVICE \
                     says by whom"
                )
            );
        }
        for (service, other) in [
            ("openai", Anthropic),
            ("anthropic", Google),
            ("google", OpenAi),
        ] {
            let left = [("SUMMARY_SERVICE", service), (url, other.usual().0)];
            let error = read(&[with_summary(), left.to_vec()].concat()).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!(
                    "SUMMARY_URL looks like one for {}, but the summaries are made by {service}. SUMMARY_SERVICE says by \
                     whom",
                    other.id()
                )
            );
        }
        // What only cannot work is said, and keeps nothing from starting.
        let left = [("SUMMARY_SERVICE", "openai"), (model, "claude-sonnet-5-6")];
        let settings = read(&[with_summary(), left.to_vec()].concat()).unwrap();
        assert_eq!(settings.unwrap().summary.unwrap().service, OpenAi);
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
        const WRONG: [(&str, &[&str]); 9] = [
            (
                "SPEECH_SERVICE",
                &["letmein", "ElevenLabs", "azure,elevenlabs"],
            ),
            (
                "SUMMARY_SERVICE",
                &["letmein", "OpenAI", "claude", "openai,google"],
            ),
            (
                "SPEECH_KEY",
                &["letmein letmein", "letmein\n2", "letmeinキー"],
            ),
            (
                "SUMMARY_KEY",
                &[
                    "letmein letmein",
                    "letmein\n2",
                    "letmeinキー",
                    "sk-proj-letmein",
                    "sk-svcacct-letmein",
                    "AIza-letmein",
                    "AQ.letmein",
                ],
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
                    "https://api.openai.com",
                    "https://generativelanguage.googleapis.com/letmein",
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
            "transcripts by elevenlabs, up to 20 hours of audio a day; summaries by anthropic with claude-opus-5-6, up to \
             2500000 tokens a day"
        );
        let settings = read(&elevenlabs()).unwrap().unwrap().to_string();
        assert!(
            settings.ends_with("no service for summaries in .env, because SUMMARY_KEY is not set")
        );
    }
}
