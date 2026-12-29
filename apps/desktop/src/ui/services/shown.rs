//! What the card says about a setting, and what of it stays when another one is saved.

use clowdermeet_protocol::{Ending, ServiceSettings};

use crate::backend::ServiceKind;
use crate::ui::words::services as words;

/// What there is to read about a setting, whichever of the two it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    pub service: &'static str,
    /// What else is known of it, such as the end of the key.
    pub details: Vec<String>,
}

/// Something saved, with what there is to do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Saved {
    pub shown: Shown,
    /// The key does not open any more.
    pub is_lost: bool,
    /// The model is called like those of this other service.
    pub model_of: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KindSetting {
    /// What counts in place of `saved`, which is not used then.
    pub fixed: Option<Shown>,
    pub saved: Option<Saved>,
}

pub(super) fn setting_of(settings: &ServiceSettings, kind: ServiceKind) -> KindSetting {
    let ending = |ending: &Option<Ending>| ending.as_ref().map(|end| words::ending(&end.0));
    let hours = |hours: Option<u32>| hours.map(|n| words::hours_per_day(&with_commas(n.into())));
    let tokens = |tokens: Option<u64>| tokens.map(|n| words::tokens_per_day(&with_commas(n)));
    let shown = |service, details: Vec<Option<String>>| Shown {
        service,
        details: details.into_iter().flatten().collect(),
    };
    match kind {
        ServiceKind::Speech => {
            let speech = &settings.speech;
            let fixed = speech.fixed.as_ref();
            KindSetting {
                fixed: fixed.map(|one| shown(one.service.name(), vec![hours(one.hours_per_day)])),
                saved: speech.saved.as_ref().map(|one| Saved {
                    shown: shown(
                        one.service.name(),
                        vec![
                            ending(&one.ending),
                            one.resource.as_deref().map(words::resource_name),
                            hours(one.hours_per_day),
                        ],
                    ),
                    is_lost: one.ending.is_none(),
                    model_of: None,
                }),
            }
        }
        ServiceKind::Summary => {
            let summary = &settings.summary;
            let fixed = summary.fixed.as_ref();
            KindSetting {
                fixed: fixed.map(|one| {
                    let model = one.model.as_deref().map(words::model_name);
                    shown(one.service.name(), vec![model, tokens(one.tokens_per_day)])
                }),
                saved: summary.saved.as_ref().map(|one| Saved {
                    shown: shown(
                        one.service.name(),
                        vec![
                            ending(&one.ending),
                            Some(words::model_name(&one.model)),
                            tokens(one.tokens_per_day),
                        ],
                    ),
                    is_lost: one.ending.is_none(),
                    model_of: one.model_of.map(|other| other.name()),
                }),
            }
        }
    }
}

/// As people read large numbers: 2,500,000.
fn with_commas(count: u64) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_numbers_have_commas() {
        for (count, text) in [
            (1, "1"),
            (999, "999"),
            (1_000, "1,000"),
            (2_500_000, "2,500,000"),
            (1_000_000_000, "1,000,000,000"),
        ] {
            assert_eq!(with_commas(count), text);
        }
    }
}
