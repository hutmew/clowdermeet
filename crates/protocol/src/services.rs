//! Which services make the texts of recordings, and the keys that they are used with.
//!
//! There are two kinds, speech and summary, and each is set on its own: for the whole server, by `.env` or by an
//! administrator, or else by each account for the meetings that it hosts. A key goes to the server and never comes back:
//! all that a client gets of it are its last characters ([`Ending`]).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{DeviceMark, Password, ServiceKey};

/// How many hours of audio a setting for the whole server sends in a day, unless another number is set.
pub const HOURS_PER_DAY: u32 = 20;
pub const MAX_HOURS_PER_DAY: u32 = 1_000;
/// How many tokens its summaries use in a day, those out counted five times.
pub const TOKENS_PER_DAY: u64 = 2_500_000;
/// So that one order always fits.
pub const MIN_TOKENS_PER_DAY: u64 = 1_000_000;
pub const MAX_TOKENS_PER_DAY: u64 = 1_000_000_000;
/// How long a key can be. In a shorter one the characters that people see would say too much about the rest.
pub const KEY_LENGTH: std::ops::RangeInclusive<usize> = 16..=512;
pub const MAX_MODEL_LENGTH: usize = 100;

/// Who writes down what was said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export_to = "protocol.ts")]
pub enum SpeechService {
    ElevenLabs,
    Azure,
}

/// Whose model writes the summaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export_to = "protocol.ts")]
pub enum SummaryService {
    Anthropic,
    OpenAi,
    Google,
}

impl SpeechService {
    pub const ALL: [Self; 2] = [Self::ElevenLabs, Self::Azure];

    /// Its name in settings, in the database and in JSON.
    pub fn id(self) -> &'static str {
        match self {
            Self::ElevenLabs => "elevenlabs",
            Self::Azure => "azure",
        }
    }

    /// By which people know it.
    pub fn name(self) -> &'static str {
        match self {
            Self::ElevenLabs => "ElevenLabs",
            Self::Azure => "Microsoft Azure",
        }
    }
}

impl SummaryService {
    pub const ALL: [Self; 3] = [Self::Anthropic, Self::OpenAi, Self::Google];

    /// Its name in settings, in the database and in JSON.
    pub fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::Google => "google",
        }
    }

    /// By which people know it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "OpenAI",
            Self::Google => "Google",
        }
    }
}

/// What is set, as whoever may change it sees it: `GET /api/account/text-services` for the own meetings, and
/// `GET /api/text-services` for the whole server. Every change answers with it too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct ServiceSettings {
    pub speech: SpeechSetting,
    pub summary: SummarySetting,
    /// Whether recordings get texts with what is set now: those of the own meetings, or those of everybody.
    pub ready: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct SpeechSetting {
    /// What counts in place of `saved`, which is not used as long as this is there. For an account it is what is set for
    /// the whole server, and for administrators what `.env` says.
    pub fixed: Option<FixedSpeech>,
    pub saved: Option<SavedSpeech>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct FixedSpeech {
    pub service: SpeechService,
    /// Only for administrators.
    pub hours_per_day: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct SavedSpeech {
    pub service: SpeechService,
    /// Only with `azure`.
    pub resource: Option<String>,
    /// Null: the server cannot open the key any more, so somebody has to type it again.
    pub ending: Option<Ending>,
    /// Null for an account, whose own key has no limit here.
    pub hours_per_day: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct SummarySetting {
    /// As in [`SpeechSetting`].
    pub fixed: Option<FixedSummary>,
    pub saved: Option<SavedSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct FixedSummary {
    pub service: SummaryService,
    /// Only for administrators.
    pub model: Option<String>,
    /// Only for administrators.
    pub tokens_per_day: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct SavedSummary {
    pub service: SummaryService,
    /// The one that is asked, also if nobody has chosen one.
    pub model: String,
    /// Nobody has chosen one, so it is the one that this server usually asks there.
    pub usual_model: bool,
    /// The model is called like those of this other service. It can hardly work then.
    pub model_of: Option<SummaryService>,
    /// As in [`SavedSpeech`].
    pub ending: Option<Ending>,
    /// As in [`SavedSpeech`].
    pub tokens_per_day: Option<u64>,
}

/// The last four characters of a key, by which its owner knows it again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Ending(pub String);

/// `PUT /api/account/text-services/speech` and `PUT /api/text-services/speech`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct SpeechChange {
    /// Null removes what is saved, with its key.
    pub setting: Option<NewSpeech>,
    /// Of whoever asks.
    pub current_password: Password,
    /// From the app, if it has one. A browser has its cookie.
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct NewSpeech {
    pub service: SpeechService,
    /// The name of the resource, with `azure` and only then: see [`is_resource`].
    pub resource: Option<String>,
    /// Null keeps the one that is saved, if service and resource stay what they are.
    pub key: Option<ServiceKey>,
    /// Only for the whole server. Null: the usual number.
    pub hours_per_day: Option<u32>,
}

/// `PUT /api/account/text-services/summary` and `PUT /api/text-services/summary`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct SummaryChange {
    /// As in [`SpeechChange`].
    pub setting: Option<NewSummary>,
    pub current_password: Password,
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct NewSummary {
    pub service: SummaryService,
    /// Null: the usual one of the service.
    pub model: Option<String>,
    /// Null keeps the one that is saved, if the service stays what it is.
    pub key: Option<ServiceKey>,
    /// Only for the whole server. Null: the usual number.
    pub tokens_per_day: Option<u64>,
}

/// What came of trying a saved key: `POST …/text-services/speech/test` and `POST …/text-services/summary/test`. The
/// service is asked something that it has no price for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct KeyTest {
    pub result: KeyTestResult,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum KeyTestResult {
    Works,
    /// The service does not take the key, or not for this, or it does not know the model or the resource.
    Refused,
    /// It says that the money or a quota is used up.
    UsedUp,
    /// It has not answered, or it cannot answer now.
    Unanswered,
}

/// Whether this can be the name of a resource of Azure, of which the server makes an address: letters, digits, and
/// hyphens that are neither the first nor the last.
pub fn is_resource(name: &str) -> bool {
    let fits = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
    (2..=64).contains(&name.len())
        && name.chars().all(fits)
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// Whether some service could have given this key to somebody. It gets into a header as it is.
pub fn is_key(key: &str) -> bool {
    KEY_LENGTH.contains(&key.len()) && key.chars().all(|letter| letter.is_ascii_graphic())
}

/// Whether some model could be called this.
pub fn is_model(model: &str) -> bool {
    (1..=MAX_MODEL_LENGTH).contains(&model.len())
        && model.chars().all(|letter| letter.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resource_is_one_part_of_a_host_name() {
        for name in ["my-resource", "Speech01", "ab"] {
            assert!(is_resource(name), "{name}");
        }
        let long = "a".repeat(65);
        for name in [
            "",
            "a",
            "-ab",
            "ab-",
            "name.example",
            "name/path",
            "name:80",
            "a@b",
            "a b",
            "a_b",
            "リソース",
            &long,
        ] {
            assert!(!is_resource(name), "{name}");
        }
    }

    #[test]
    fn a_key_has_no_spaces_and_is_not_short() {
        assert!(is_key("sk_0123456789abc"));
        assert!(is_key(&"a".repeat(512)));
        let long = "a".repeat(513);
        for key in [
            "",
            "sk_0123456789ab",
            "sk_0123456 789abc",
            "sk_0123456789abcキー",
            &long,
        ] {
            assert!(!is_key(key), "{key}");
        }
    }

    #[test]
    fn json_has_the_names_that_settings_have() {
        for service in SpeechService::ALL {
            assert_eq!(serde_json::to_value(service).unwrap(), service.id());
        }
        for service in SummaryService::ALL {
            assert_eq!(serde_json::to_value(service).unwrap(), service.id());
        }
    }
}
