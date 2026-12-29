//! A speech service and a model that send nothing anywhere: the two seams themselves. The test says what each request is
//! answered with, and can hold the answers back.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

use clowdermeet_server::transcripts::asking::ServiceFailure;
use clowdermeet_server::transcripts::settings::{SpeechService, SummaryService};
use clowdermeet_server::transcripts::speech::{KeyMark, Sound, Speech, Word, Written};
use clowdermeet_server::transcripts::summary::{
    Answered, Draft, DraftTopic, Summarizer, SummaryFailure, Talk, Units,
};
use clowdermeet_server::transcripts::{SummarySettings, TextSettings};
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use tokio::sync::watch;

/// For `Config::texts`, never from the environment. `service` is "elevenlabs" or "azure". Nothing is ever sent there.
pub fn text_settings(service: &str, with_summary: bool) -> TextSettings {
    settings_of(service, with_summary.then_some("anthropic"))
}

/// The same, with a summary by "anthropic", "openai" or "google".
pub fn settings_of(speech: &str, summary: Option<&str>) -> TextSettings {
    let settings = TextSettings::read(|name| {
        let value = match name {
            "SPEECH_SERVICE" => speech,
            "SPEECH_KEY" => "speech key of the tests",
            "SPEECH_URL" => "http://127.0.0.1:1",
            "SUMMARY_SERVICE" => summary?,
            "SUMMARY_KEY" if summary.is_some() => "summary key of the tests",
            "SUMMARY_URL" if summary.is_some() => "http://127.0.0.1:1",
            _ => return None,
        };
        Some(value.replace(' ', "-"))
    });
    settings.unwrap().unwrap()
}

/// Lets requests through or holds them back.
pub struct Gate {
    came: AtomicUsize,
    /// How many of all that ever come may pass.
    open_for: watch::Sender<usize>,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            came: AtomicUsize::new(0),
            open_for: watch::Sender::new(usize::MAX),
        }
    }
}

impl Gate {
    /// Every request that comes from now on waits.
    pub fn hold(&self) {
        self.open_for.send_replace(self.came());
    }

    /// So many of those that wait go on, the oldest first, or the next ones to come.
    pub fn let_through(&self, count: usize) {
        self.open_for.send_modify(|open_for| *open_for += count);
    }

    /// All of them go on, and nothing is held back any more.
    pub fn let_go(&self) {
        self.open_for.send_replace(usize::MAX);
    }

    /// How many requests have come, also those that wait.
    pub fn came(&self) -> usize {
        self.came.load(SeqCst)
    }

    /// Returns which request it is, from 0 on.
    async fn pass(&self) -> usize {
        let number = self.came.fetch_add(1, SeqCst);
        let mut open_for = self.open_for.subscribe();
        let is_open = open_for.wait_for(|open_for| number < *open_for).await;
        is_open.expect("the gate is there as long as its service");
        number
    }
}

type SpeechAnswer = dyn Fn(usize, &Sound) -> Result<Written, ServiceFailure> + Send + Sync;

/// The service that the settings name. It answers with one word for each request, unless a test says something else.
pub struct FakeSpeech {
    service: SpeechService,
    pub gate: Gate,
    /// Everything that was sent, in the order in which it came.
    pub sent: Mutex<Vec<(Sound, Vec<String>)>>,
    answer: Mutex<Box<SpeechAnswer>>,
    /// What it still has. Each answer has something that it keeps.
    pub kept: Mutex<BTreeSet<String>>,
    /// Besides, it never forgets anything whose id begins with "stuck".
    pub refuses_to_forget: AtomicBool,
    /// How often it was asked to forget something.
    pub asked_to_forget: AtomicUsize,
}

impl FakeSpeech {
    pub fn instead_of(settings: Option<&TextSettings>) -> Self {
        Self {
            service: settings.map_or(SpeechService::ElevenLabs, |settings| settings.service),
            gate: Gate::default(),
            sent: Mutex::default(),
            answer: Mutex::new(Box::new(|number, sound| {
                Ok(Written {
                    words: vec![Word {
                        text: format!("言葉{number}"),
                        start_ms: 0,
                        end_ms: (sound.0.len() / 32) as u32,
                    }],
                    kept: Some(format!("kept-{number}")),
                })
            })),
            kept: Mutex::default(),
            refuses_to_forget: AtomicBool::new(false),
            asked_to_forget: AtomicUsize::new(0),
        }
    }

    /// The first request has the number 0. A panic in here is one of the task that has sent it.
    pub fn answers(
        &self,
        answer: impl Fn(usize, &Sound) -> Result<Written, ServiceFailure> + Send + Sync + 'static,
    ) {
        *self
            .answer
            .lock()
            .unwrap_or_else(|broken| broken.into_inner()) = Box::new(answer);
    }
}

impl Speech for FakeSpeech {
    fn id(&self) -> &'static str {
        match self.service {
            SpeechService::ElevenLabs => "elevenlabs",
            SpeechService::Azure => "azure",
        }
    }

    fn name(&self) -> &'static str {
        match self.service {
            SpeechService::ElevenLabs => "ElevenLabs",
            SpeechService::Azure => "Microsoft Azure",
        }
    }

    fn outside(&self) -> bool {
        true
    }

    fn at_once(&self) -> usize {
        4
    }

    fn patience(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn write<'a>(
        &'a self,
        sound: Sound,
        terms: &'a [String],
    ) -> BoxFuture<'a, Result<Written, ServiceFailure>> {
        async move {
            self.sent
                .lock()
                .unwrap()
                .push((sound.clone(), terms.to_vec()));
            let number = self.gate.pass().await;
            let answer =
                self.answer
                    .lock()
                    .unwrap_or_else(|broken| broken.into_inner())(number, &sound);
            if let Ok(Written {
                kept: Some(kept), ..
            }) = &answer
            {
                self.kept.lock().unwrap().insert(kept.clone());
            }
            answer
        }
        .boxed()
    }

    fn forget<'a>(&'a self, kept: &'a str) -> BoxFuture<'a, Result<(), ServiceFailure>> {
        async move {
            self.asked_to_forget.fetch_add(1, SeqCst);
            if self.refuses_to_forget.load(SeqCst) || kept.starts_with("stuck") {
                return Err(ServiceFailure::Later {
                    said: "not now".into(),
                    after: None,
                    timed_out: false,
                });
            }
            self.kept.lock().unwrap().remove(kept);
            Ok(())
        }
        .boxed()
    }

    fn try_key(&self) -> BoxFuture<'_, Result<(), ServiceFailure>> {
        async { Ok(()) }.boxed()
    }

    fn mark(&self, _kept: &str) -> KeyMark {
        [0; 32]
    }
}

type SummaryAnswer =
    dyn Fn(usize, &Talk) -> (Result<Answered, SummaryFailure>, Option<Units>) + Send + Sync;

/// The service that the settings name. Its summary has one topic, at the first line, unless a test says something else.
pub struct FakeSummarizer {
    service: SummaryService,
    pub gate: Gate,
    /// How many tokens it counts for every talk.
    pub tokens: AtomicU64,
    /// Everything that was sent, with `max_tokens`. Counting is not in it.
    pub sent: Mutex<Vec<(Talk, u32)>>,
    answer: Mutex<Box<SummaryAnswer>>,
}

impl FakeSummarizer {
    pub fn instead_of(settings: Option<&SummarySettings>) -> Self {
        Self {
            service: settings.map_or(SummaryService::Anthropic, |settings| settings.service),
            gate: Gate::default(),
            tokens: AtomicU64::new(1_000),
            sent: Mutex::default(),
            answer: Mutex::new(Box::new(|number, _| {
                let topic = DraftTopic {
                    title: "話題".into(),
                    text: "話していた。".into(),
                    line: 1,
                };
                let draft = Draft {
                    overview: format!("要約{number}"),
                    topics: vec![topic],
                    ..Draft::default()
                };
                let model = "model-of-the-tests".into();
                (Ok(Answered { draft, model }), Some(Units(6_000)))
            })),
        }
    }

    pub fn answers(
        &self,
        answer: impl Fn(usize, &Talk) -> (Result<Answered, SummaryFailure>, Option<Units>)
        + Send
        + Sync
        + 'static,
    ) {
        *self
            .answer
            .lock()
            .unwrap_or_else(|broken| broken.into_inner()) = Box::new(answer);
    }
}

impl Summarizer for FakeSummarizer {
    fn id(&self) -> &'static str {
        match self.service {
            SummaryService::Anthropic => "anthropic",
            SummaryService::OpenAi => "openai",
            SummaryService::Google => "google",
        }
    }

    fn name(&self) -> &'static str {
        match self.service {
            SummaryService::Anthropic => "Anthropic",
            SummaryService::OpenAi => "OpenAI",
            SummaryService::Google => "Google",
        }
    }

    fn outside(&self) -> bool {
        true
    }

    fn patience(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn count<'a>(&'a self, _talk: &'a Talk) -> BoxFuture<'a, Result<u64, ServiceFailure>> {
        async { Ok(self.tokens.load(SeqCst)) }.boxed()
    }

    fn summarize<'a>(
        &'a self,
        talk: &'a Talk,
        max_tokens: u32,
    ) -> BoxFuture<'a, (Result<Answered, SummaryFailure>, Option<Units>)> {
        async move {
            self.sent.lock().unwrap().push((talk.clone(), max_tokens));
            let number = self.gate.pass().await;
            self.answer
                .lock()
                .unwrap_or_else(|broken| broken.into_inner())(number, talk)
        }
        .boxed()
    }
}
