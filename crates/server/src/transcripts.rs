//! What people have said in a recording, as text, and a summary of it. This server hears nothing itself: it finds where
//! somebody speaks, sends that to a speech service, and has a model write the summary.
//!
//! - `settings` reads which services the operator has chosen.
//! - `speech` and `summary` are the seams to the services. A file for each service is below them, and `asking` is what
//!   those files have in common.
//! - `cutting` finds where somebody speaks and packs it into parcels, `lines` makes lines out of the words that come
//!   back, `file` writes the text file.
//! - `worker` does the work, one recording at a time. It owns all waiting and trying again.
//! - `routes` has the routes, and `store/transcripts.rs` what the database has of all this.
//! - `commands` tries the services out.
//!
//! Three rules hold everywhere here:
//! - Nothing is sent to another service than the one that was asked for, and everybody was told about that one.
//! - No word that was said gets into the log: no line, name, title or term, and nothing that a service says in free text.
//! - Letters are counted and cut as characters and never as bytes.

pub mod asking;
pub mod commands;
pub mod cutting;
pub mod file;
pub mod lines;
mod routes;
pub mod settings;
pub mod speech;
pub mod summary;
mod worker;

use std::sync::Arc;
use std::time::Duration;

use clowdermeet_protocol::{TextService, TextServices};

pub(crate) use routes::routes;
pub use settings::TextSettings;
pub(crate) use worker::Worker;

use settings::SpeechService;
use speech::Speech;
use speech::azure::Azure;
use speech::elevenlabs::ElevenLabs;
use summary::{Summarizer, Writer};

/// What `Config::texts` describes. Empty on a server without a setting.
#[derive(Clone, Default)]
pub struct Services {
    pub speech: Option<Arc<dyn Speech>>,
    pub summarizer: Option<Arc<dyn Summarizer>>,
}

impl Services {
    pub fn new(settings: &TextSettings) -> anyhow::Result<Self> {
        let speech: Arc<dyn Speech> = match settings.service {
            SpeechService::ElevenLabs => Arc::new(ElevenLabs::new(settings)?),
            SpeechService::Azure => Arc::new(Azure::new(settings, true)?),
        };
        let writer = settings.summary.as_ref().map(Writer::new).transpose()?;
        Ok(Self {
            speech: Some(speech),
            summarizer: writer.map(|writer| Arc::new(writer) as Arc<dyn Summarizer>),
        })
    }

    /// What people are told. None if this server makes no transcripts, and then it makes no summaries either.
    pub fn offered(&self) -> Option<TextServices> {
        let speech = self.speech.as_ref()?;
        let summarizer = self.summarizer.as_ref();
        Some(TextServices {
            speech: TextService {
                name: speech.name().to_owned(),
                outside: speech.outside(),
            },
            summary: summarizer.map(|summarizer| TextService {
                name: summarizer.name().to_owned(),
                outside: summarizer.outside(),
            }),
        })
    }

    /// Whether somebody has seen the names of today before they sent something out. If no summary is wanted, its service
    /// does not count.
    pub fn are_shown(&self, shown: &TextServices, with_summary: bool) -> bool {
        self.offered().is_some_and(|today| {
            today.speech == shown.speech && (!with_summary || today.summary == shown.summary)
        })
    }

    /// The same services as the database has them.
    pub(crate) fn today(&self) -> Today {
        let Some(speech) = &self.speech else {
            return Today::default();
        };
        Today {
            speech: Some(Service {
                id: speech.id(),
                outside: speech.outside(),
            }),
            summary: self.summarizer.as_ref().map(|summarizer| Service {
                id: summarizer.id(),
                outside: summarizer.outside(),
            }),
        }
    }
}

/// The services of this moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Today {
    pub speech: Option<Service>,
    pub summary: Option<Service>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    /// Like `Speech::id`.
    pub id: &'static str,
    pub outside: bool,
}

impl Service {
    /// The id, if people are told about this service. They are if something leaves this server.
    pub fn named(self) -> Option<&'static str> {
        self.outside.then_some(self.id)
    }
}

/// How long the worker waits. The tests shorten it.
#[derive(Clone, Copy, Debug)]
pub struct TextTiming {
    /// Before the second try of a request, the third and so on. After the last one it is given up.
    pub again: [Duration; 4],
    /// Takes the place of what `Speech::patience` and `Summarizer::patience` say.
    pub patience: Option<Duration>,
}

impl Default for TextTiming {
    fn default() -> Self {
        Self {
            again: [2, 10, 60, 300].map(Duration::from_secs),
            patience: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn services(variables: &[(&str, &str)]) -> Services {
        let settings = TextSettings::read(|name| {
            let found = variables.iter().find(|(variable, _)| *variable == name);
            found.map(|(_, value)| (*value).to_owned())
        });
        let settings = settings.unwrap();
        settings.map_or_else(Services::default, |settings| {
            Services::new(&settings).unwrap()
        })
    }

    const ELEVENLABS: [(&str, &str); 2] = [("SPEECH_SERVICE", "elevenlabs"), ("SPEECH_KEY", "key")];
    const AZURE: [(&str, &str); 3] = [
        ("SPEECH_SERVICE", "azure"),
        ("SPEECH_KEY", "key"),
        ("SPEECH_URL", "https://name.cognitiveservices.azure.com"),
    ];
    const CLAUDE: (&str, &str) = ("SUMMARY_KEY", "key");

    fn outside(name: &str) -> TextService {
        TextService {
            name: name.to_owned(),
            outside: true,
        }
    }

    #[test]
    fn people_are_told_the_names_of_the_services_that_are_set() {
        assert_eq!(services(&[]).offered(), None);
        // Without transcripts there is nothing to summarize.
        assert_eq!(services(&[CLAUDE]).offered(), None);
        assert_eq!(services(&[CLAUDE]).today(), Today::default());
        let told = services(&ELEVENLABS).offered().unwrap();
        assert_eq!((told.speech, told.summary), (outside("ElevenLabs"), None));
        let both = [&AZURE[..], &[CLAUDE]].concat();
        let told = services(&both).offered().unwrap();
        assert_eq!(told.speech, outside("Microsoft Azure"));
        assert_eq!(told.summary, Some(outside("Anthropic")));
        let today = services(&both).today();
        let id = |service: Option<Service>| service.unwrap().named().unwrap();
        assert_eq!(
            (id(today.speech), id(today.summary)),
            ("azure", "anthropic")
        );
        // Whoever else makes the summaries.
        for (service, name) in [("openai", "OpenAI"), ("google", "Google")] {
            let both = [&both[..], &[("SUMMARY_SERVICE", service)]].concat();
            let told = services(&both).offered().unwrap();
            assert_eq!(told.summary, Some(outside(name)));
            assert_eq!(id(services(&both).today().summary), service);
        }
        // Of what stays on this server nobody is told.
        let inside = Service {
            id: "own",
            outside: false,
        };
        assert_eq!(inside.named(), None);
    }

    #[test]
    fn whoever_has_seen_another_name_sends_nothing_out() {
        let none = services(&[]);
        let old = services(&AZURE);
        let today = services(&ELEVENLABS);
        let both = services(&[&ELEVENLABS[..], &[CLAUDE]].concat());
        let shown = |services: &Services| services.offered().unwrap();
        for with_summary in [true, false] {
            assert!(today.are_shown(&shown(&today), with_summary));
            assert!(both.are_shown(&shown(&both), with_summary));
            assert!(!today.are_shown(&shown(&old), with_summary));
            assert!(!none.are_shown(&shown(&today), with_summary));
            // The service for summaries counts only for whoever wants one.
            assert_eq!(both.are_shown(&shown(&today), with_summary), !with_summary);
            assert_eq!(today.are_shown(&shown(&both), with_summary), !with_summary);
            let another = [&ELEVENLABS[..], &[CLAUDE, ("SUMMARY_SERVICE", "openai")]].concat();
            let another = services(&another);
            assert_eq!(
                both.are_shown(&shown(&another), with_summary),
                !with_summary
            );
        }
        // Whether something leaves the server is part of what they have seen.
        let mut inside = shown(&today);
        inside.speech.outside = false;
        assert!(!today.are_shown(&inside, false));
    }
}
