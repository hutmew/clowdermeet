//! Which services make the texts at the fake server: what an administrator has saved for everybody, and what 参加者A has
//! saved for their own meetings. What `set_text_services` names counts as set by `.env`. No service is asked for anything.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{ServiceChange, ServiceKind, ServicesOf};
use clowdermeet_protocol::{
    Ending, ErrorCode, FixedSpeech, FixedSummary, HOURS_PER_DAY, KeyTestResult, NewSpeech,
    NewSummary, Password, SavedSpeech, SavedSummary, ServiceKey, ServiceSettings, SpeechService,
    SpeechSetting, SummaryService, SummarySetting, TOKENS_PER_DAY, is_key, is_model, is_resource,
};

use super::FakeServer;

/// What is saved in one of the two places.
#[derive(Clone, Default)]
pub struct Saved {
    pub speech: Option<SavedSpeech>,
    pub summary: Option<SavedSummary>,
}

impl Saved {
    /// The end of the key, as long as that opens.
    fn ending(&self, kind: ServiceKind) -> Option<&Ending> {
        match kind {
            ServiceKind::Speech => self.speech.as_ref()?.ending.as_ref(),
            ServiceKind::Summary => self.summary.as_ref()?.ending.as_ref(),
        }
    }
}

/// As somebody has saved it for their own meetings.
pub fn elevenlabs() -> SavedSpeech {
    SavedSpeech {
        service: SpeechService::ElevenLabs,
        resource: None,
        ending: Some(Ending("7f3a".into())),
        hours_per_day: None,
    }
}

pub fn azure() -> SavedSpeech {
    SavedSpeech {
        service: SpeechService::Azure,
        resource: Some("meetings-speech".into()),
        ending: Some(Ending("09bc".into())),
        hours_per_day: None,
    }
}

pub fn anthropic() -> SavedSummary {
    SavedSummary {
        service: SummaryService::Anthropic,
        model: usual_model(SummaryService::Anthropic).into(),
        usual_model: true,
        model_of: None,
        ending: Some(Ending("Q2w8".into())),
        tokens_per_day: None,
    }
}

fn refused(code: ErrorCode) -> Failure {
    Failure::Refused(code)
}

/// The model that this server asks if nobody has chosen one.
fn usual_model(service: SummaryService) -> &'static str {
    match service {
        SummaryService::Anthropic => "claude-opus-5-6",
        SummaryService::OpenAi => "gpt-6.2-sol",
        SummaryService::Google => "gemini-helium",
    }
}

/// By which a key or a model shows whose it is, if it does.
fn owner_of(word: &str) -> Option<SummaryService> {
    let begins = |beginnings: &[&str]| beginnings.iter().any(|one| word.starts_with(one));
    match word {
        _ if begins(&["sk-ant-", "claude-"]) => Some(SummaryService::Anthropic),
        _ if begins(&["sk-", "gpt-"]) => Some(SummaryService::OpenAi),
        _ if begins(&["AIza", "gemini-"]) => Some(SummaryService::Google),
        _ => None,
    }
}

/// The end of a new key, or of the one that stays. None if there is no key at all.
fn ending(
    key: Option<&ServiceKey>,
    kept: Option<Ending>,
    belongs: impl Fn(SummaryService) -> bool,
) -> Result<Option<Ending>, Failure> {
    let Some(ServiceKey(key)) = key else {
        return Ok(kept);
    };
    if !is_key(key) {
        return Err(refused(ErrorCode::InvalidRequest));
    }
    if owner_of(key).is_some_and(|owner| !belongs(owner)) {
        return Err(refused(ErrorCode::KeyOfAnother));
    }
    Ok(Some(Ending(key[key.len() - 4..].to_owned())))
}

impl FakeServer {
    fn saved_for(&self, of: ServicesOf) -> Saved {
        match of {
            ServicesOf::Own => self.own_services.borrow().clone(),
            ServicesOf::Everybody => self.shared_services.borrow().clone(),
        }
    }

    pub(super) fn settings_of(&self, of: ServicesOf) -> ServiceSettings {
        let is_own = of == ServicesOf::Own;
        let env = self.text_services.borrow().clone();
        let shared = self.shared_services.borrow().clone();
        let Saved { speech, summary } = self.saved_for(of);

        let in_env = env.as_ref().and_then(|env| {
            let mut all = SpeechService::ALL.into_iter();
            all.find(|service| service.name() == env.speech.name)
        });
        let for_all = shared.speech.map(|saved| saved.service);
        let speech_for_all = in_env.or(for_all.filter(|_| is_own));
        let in_env = env.as_ref().and_then(|env| {
            let mut all = SummaryService::ALL.into_iter();
            let name = &env.summary.as_ref()?.name;
            all.find(|service| service.name() == name)
        });
        let for_all = shared.summary.map(|saved| saved.service);
        let summary_for_all = in_env.or(for_all.filter(|_| is_own));

        let has_key = |ending: Option<&Ending>| ending.is_some();
        let has_speech = speech_for_all.is_some()
            || has_key(speech.as_ref().and_then(|saved| saved.ending.as_ref()));
        let has_summary = summary_for_all.is_some()
            || has_key(summary.as_ref().and_then(|saved| saved.ending.as_ref()));
        ServiceSettings {
            speech: SpeechSetting {
                fixed: speech_for_all.map(|service| FixedSpeech {
                    service,
                    hours_per_day: (!is_own).then_some(HOURS_PER_DAY),
                }),
                saved: speech,
            },
            summary: SummarySetting {
                fixed: summary_for_all.map(|service| FixedSummary {
                    service,
                    model: (!is_own).then(|| usual_model(service).to_owned()),
                    tokens_per_day: (!is_own).then_some(TOKENS_PER_DAY),
                }),
                saved: summary,
            },
            // With speech alone in `.env` there are transcripts without summaries.
            ready: env.is_some() || has_speech && has_summary,
        }
    }

    pub(super) fn change_service(
        &self,
        of: ServicesOf,
        change: &ServiceChange,
        by: &Password,
    ) -> Result<ServiceSettings, Failure> {
        let mut saved = self.saved_for(of);
        let now = self.settings_of(of);
        let is_fixed = match change {
            ServiceChange::Speech(new) => {
                let new = new.as_ref().map(|new| new_speech(new, of, &saved));
                saved.speech = new.transpose()?;
                now.speech.fixed.is_some()
            }
            ServiceChange::Summary(new) => {
                let new = new.as_ref().map(|new| new_summary(new, of, &saved));
                saved.summary = new.transpose()?;
                now.summary.fixed.is_some()
            }
        };
        if is_fixed && !change.removes() {
            return Err(refused(ErrorCode::Conflict));
        }
        self.check_password(by)?;
        let has_key = match change {
            ServiceChange::Speech(_) => saved.ending(ServiceKind::Speech).is_some(),
            ServiceChange::Summary(_) => saved.ending(ServiceKind::Summary).is_some(),
        };
        if !has_key && !change.removes() {
            return Err(refused(ErrorCode::InvalidRequest));
        }
        match of {
            ServicesOf::Own => self.own_services.replace(saved),
            ServicesOf::Everybody => self.shared_services.replace(saved),
        };
        Ok(self.settings_of(of))
    }

    pub(super) fn try_saved(
        &self,
        of: ServicesOf,
        kind: ServiceKind,
    ) -> Result<KeyTestResult, Failure> {
        match self.saved_for(of).ending(kind) {
            Some(_) => Ok(self.key_answer.get()),
            None => Err(refused(ErrorCode::NotFound)),
        }
    }

    /// The file with the secret is another one, so no key opens any more.
    pub fn loses_secret(&self) {
        for saved in [&self.own_services, &self.shared_services] {
            let mut saved = saved.borrow_mut();
            if let Some(speech) = &mut saved.speech {
                speech.ending = None;
            }
            if let Some(summary) = &mut saved.summary {
                summary.ending = None;
            }
        }
    }
}

fn new_speech(new: &NewSpeech, of: ServicesOf, before: &Saved) -> Result<SavedSpeech, Failure> {
    let service = new.service;
    let resource = new.resource.as_deref().map(str::to_lowercase);
    let fits = match &resource {
        Some(name) => service == SpeechService::Azure && is_resource(name),
        None => service != SpeechService::Azure,
    };
    if !fits {
        return Err(refused(ErrorCode::InvalidRequest));
    }
    let before = before.speech.as_ref();
    let same = before.filter(|one| one.service == service && one.resource == resource);
    let kept = same.and_then(|one| one.ending.clone());
    Ok(SavedSpeech {
        service,
        resource,
        ending: ending(new.key.as_ref(), kept, |_| false)?,
        hours_per_day: (of == ServicesOf::Everybody)
            .then(|| new.hours_per_day.unwrap_or(HOURS_PER_DAY)),
    })
}

fn new_summary(new: &NewSummary, of: ServicesOf, before: &Saved) -> Result<SavedSummary, Failure> {
    let service = new.service;
    if !new.model.as_deref().is_none_or(is_model) {
        return Err(refused(ErrorCode::InvalidRequest));
    }
    let same = before.summary.as_ref().filter(|one| one.service == service);
    let kept = same.and_then(|one| one.ending.clone());
    let model_of = new.model.as_deref().and_then(owner_of);
    Ok(SavedSummary {
        service,
        model: new.model.clone().unwrap_or(usual_model(service).to_owned()),
        usual_model: new.model.is_none(),
        model_of: model_of.filter(|other| *other != service),
        ending: ending(new.key.as_ref(), kept, |owner| owner == service)?,
        tokens_per_day: (of == ServicesOf::Everybody)
            .then(|| new.tokens_per_day.unwrap_or(TOKENS_PER_DAY)),
    })
}
