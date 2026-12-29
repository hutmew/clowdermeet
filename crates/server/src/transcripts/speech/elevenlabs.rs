//! Scribe v3 of ElevenLabs. It keeps what it has written until it is told to delete it.

use std::time::Duration;

use anyhow::Context;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use reqwest::multipart::{Form, Part};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use super::{KeyMark, Sound, Speech, Word, Written, mark_of};
use crate::transcripts::asking::{Errors, ServiceFailure, client};
use crate::transcripts::settings::{Key, TextSettings};

const PATIENCE: Duration = Duration::from_secs(3 * 60);
const KEY: &str = "xi-api-key";
const ERRORS: Errors = Errors {
    service: "elevenlabs",
    codes,
    used_up: &["payment_required", "insufficient_credits", "quota_exceeded"],
    refused: &[],
};

pub struct ElevenLabs {
    client: Client,
    url: Url,
    key: Key,
    patience: Duration,
}

impl ElevenLabs {
    pub fn new(settings: &TextSettings) -> anyhow::Result<Self> {
        Ok(Self {
            client: client(&settings.url)?,
            url: Url::parse(&settings.url).context("SPEECH_URL is no address")?,
            key: settings.key.clone(),
            patience: PATIENCE,
        })
    }

    /// For the tests, which cannot wait that long.
    pub fn with_patience(self, patience: Duration) -> Self {
        Self { patience, ..self }
    }

    /// The parts are encoded, so what a service has called something cannot lead to another place.
    fn address(&self, parts: &[&str]) -> Url {
        let mut url = self.url.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty()
                .extend(["v1", "speech-to-text"])
                .extend(parts);
        }
        url
    }

    async fn transcript(&self, sound: Sound, terms: &[String]) -> Result<Written, ServiceFailure> {
        let length = sound.0.len() as u64;
        let mut form = Form::new()
            .text("model_id", "scribe_v3")
            .text("file_format", "pcm_s16le_16")
            .text("language_code", "ja")
            .text("secondary_language_codes", "en")
            .text("timestamps_granularity", "word")
            .text("tag_audio_events", "false")
            .text("diarize", "false");
        for term in terms {
            form = form.text("keyterms", term.clone());
        }
        let form = form.part(
            "file",
            Part::stream_with_length(sound.0, length).file_name("speech.pcm"),
        );
        let request = self.client.post(self.address(&[]));
        let request = request.header(KEY, self.key.expose());
        let request = request.timeout(self.patience).multipart(form);
        let body = ERRORS.body(ERRORS.sent(request).await?)?;
        let answer: Answer = ERRORS.read(&body)?;
        Ok(Written {
            words: words(answer.words),
            kept: answer.transcription_id.filter(|id| !id.is_empty()),
        })
    }

    async fn delete(&self, kept: &str) -> Result<(), ServiceFailure> {
        let request = self.client.delete(self.address(&["transcripts", kept]));
        let request = request.header(KEY, self.key.expose());
        let reply = ERRORS.sent(request.timeout(self.patience)).await?;
        match reply.status {
            // It has nothing of that, and that is all we want.
            StatusCode::NOT_FOUND => Ok(()),
            _ => ERRORS.body(reply).map(drop),
        }
    }
}

/// Nobody has a transcript with this id.
const NO_TRANSCRIPT: &str = "none";

impl ElevenLabs {
    /// Asks for a transcript that is not there. Its page about keys names another request, the list of the models, but a
    /// key can be made for speech alone, and that list says nothing about speech.
    async fn key_works(&self) -> Result<(), ServiceFailure> {
        let request = (self.client).get(self.address(&["transcripts", NO_TRANSCRIPT]));
        let request = request.header(KEY, self.key.expose());
        let reply = ERRORS.sent(request.timeout(self.patience)).await?;
        match reply.status {
            StatusCode::NOT_FOUND => Ok(()),
            _ => ERRORS.body(reply).map(drop),
        }
    }
}

/// Out of `{"detail": {"type": …, "code": …}}`. Its page about 400 and 401 has errors with nothing but a `status`, and a
/// quota that is used up is one of them. For a form that does not fit, `detail` is a list.
fn codes(error: &Value) -> Vec<&str> {
    let detail = &error["detail"];
    let detail = detail.get(0).unwrap_or(detail);
    let codes = ["type", "status", "code"].map(|name| detail[name].as_str());
    codes.into_iter().flatten().collect()
}

#[derive(Deserialize)]
struct Answer {
    words: Vec<Piece>,
    transcription_id: Option<String>,
}

/// Its page says of both times that they can be missing.
#[derive(Deserialize)]
struct Piece {
    text: String,
    #[serde(rename = "type")]
    kind: String,
    start: Option<f64>,
    end: Option<f64>,
}

/// Without the sounds that it has a name for, such as laughter.
fn words(pieces: Vec<Piece>) -> Vec<Word> {
    // What is below 0 becomes 0.
    let ms = |seconds: f64| (seconds * 1_000.).round() as u32;
    let mut last_ms = 0;
    let said = pieces
        .into_iter()
        .filter(|piece| matches!(&*piece.kind, "word" | "spacing"));
    said.map(|piece| {
        let start_ms = piece.start.map_or(last_ms, ms);
        let end_ms = piece.end.map_or(start_ms, ms);
        last_ms = end_ms;
        Word {
            text: piece.text,
            start_ms,
            end_ms,
        }
    })
    .collect()
}

impl Speech for ElevenLabs {
    fn id(&self) -> &'static str {
        ERRORS.service
    }

    fn name(&self) -> &'static str {
        "ElevenLabs"
    }

    fn outside(&self) -> bool {
        true
    }

    fn at_once(&self) -> usize {
        4
    }

    fn patience(&self) -> Duration {
        self.patience
    }

    fn write<'a>(
        &'a self,
        sound: Sound,
        terms: &'a [String],
    ) -> BoxFuture<'a, Result<Written, ServiceFailure>> {
        self.transcript(sound, terms).boxed()
    }

    fn forget<'a>(&'a self, kept: &'a str) -> BoxFuture<'a, Result<(), ServiceFailure>> {
        self.delete(kept).boxed()
    }

    fn try_key(&self) -> BoxFuture<'_, Result<(), ServiceFailure>> {
        self.key_works().boxed()
    }

    fn mark(&self, kept: &str) -> KeyMark {
        mark_of(&self.key, kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start_ms: u32, end_ms: u32) -> Word {
        Word {
            text: text.into(),
            start_ms,
            end_ms,
        }
    }

    #[test]
    fn a_word_without_a_time_stands_where_the_last_one_has_ended() {
        let answer = r#"{"words": [
            {"text": "はい", "type": "word", "start": null, "end": 0.5},
            {"text": "、", "type": "spacing", "start": null, "end": null},
            {"text": "(笑い)", "type": "audio_event", "start": 0.5, "end": 9},
            {"text": "ええ", "type": "word"},
            {"text": "👨‍👩‍👧", "type": "word", "start": 1.2345, "end": 2}
        ]}"#;
        let answer: Answer = serde_json::from_str(answer).unwrap();
        let expected = [
            word("はい", 0, 500),
            word("、", 500, 500),
            word("ええ", 500, 500),
            word("👨‍👩‍👧", 1_235, 2_000),
        ];
        assert_eq!(words(answer.words), expected);
        assert_eq!(answer.transcription_id, None);
    }

    /// Whoever gives a transcript its id decides about nothing but that.
    #[test]
    fn an_id_leads_to_no_other_place() {
        let settings = |name: &str| match name {
            "SPEECH_SERVICE" => Some("elevenlabs".to_owned()),
            "SPEECH_KEY" => Some("key".to_owned()),
            "SPEECH_URL" => Some("https://example.com/below/".to_owned()),
            _ => None,
        };
        let settings = TextSettings::read(settings).unwrap().unwrap();
        let service = ElevenLabs::new(&settings).unwrap();
        for (id, expected) in [
            ("abc", "/abc"),
            ("a/b?c#d", "/a%2Fb%3Fc%23d"),
            ("..", ""),
            ("../voices", "/..%2Fvoices"),
        ] {
            let address = service.address(&["transcripts", id]);
            let expected =
                format!("https://example.com/below/v1/speech-to-text/transcripts{expected}");
            assert_eq!(address.as_str(), expected);
        }
        let address = service.address(&[]);
        assert_eq!(
            address.as_str(),
            "https://example.com/below/v1/speech-to-text"
        );
    }
}
