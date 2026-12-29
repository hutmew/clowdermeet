//! MAI-Transcribe-2.5 of Microsoft. It keeps nothing after its answer.

use std::ops::Range;
use std::time::Duration;

use axum::body::Bytes;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use reqwest::Client;
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{KeyMark, Sound, Speech, Word, Written, mark_of};
use crate::transcripts::asking::{Errors, ServiceFailure, client};
use crate::transcripts::settings::{Key, TextSettings};

const PATIENCE: Duration = Duration::from_secs(3 * 60);
const ERRORS: Errors = Errors {
    service: "azure",
    codes,
    used_up: &["QuotaViolation"],
    refused: &[],
};

pub struct Azure {
    client: Client,
    url: String,
    key: Key,
    /// Whether the request says that Japanese is spoken.
    says_language: bool,
    patience: Duration,
}

impl Azure {
    pub fn new(settings: &TextSettings, says_language: bool) -> anyhow::Result<Self> {
        Ok(Self {
            client: client(&settings.url)?,
            url: settings.url.clone(),
            key: settings.key.clone(),
            says_language,
            patience: PATIENCE,
        })
    }

    /// For the tests, which cannot wait that long.
    pub fn with_patience(self, patience: Duration) -> Self {
        Self { patience, ..self }
    }

    async fn transcript(&self, sound: Sound, terms: &[String]) -> Result<Written, ServiceFailure> {
        let wav = wav(&sound);
        let length = wav.len() as u64;
        let audio = Part::stream_with_length(wav, length).file_name("speech.wav");
        let form = Form::new()
            .part("audio", audio)
            .text("definition", self.definition(terms).to_string());
        let url = format!(
            "{}/speechtotext/transcriptions:transcribe?api-version=2025-10-15",
            self.url
        );
        let request = self.client.post(url).timeout(self.patience);
        let request = request.header("Ocp-Apim-Subscription-Key", self.key.expose());
        let body = ERRORS.body(ERRORS.sent(request.multipart(form)).await?)?;
        let answer: Answer = ERRORS.read(&body)?;
        Ok(Written {
            words: words(answer.phrases),
            kept: None,
        })
    }

    /// Asks for the list of what was transcribed as a file, which this server never does. What stands in it is nobody's
    /// business here.
    async fn key_works(&self) -> Result<(), ServiceFailure> {
        let url = format!(
            "{}/speechtotext/transcriptions?top=1&api-version=2025-10-15",
            self.url
        );
        let request = self.client.get(url).timeout(self.patience);
        let request = request.header("Ocp-Apim-Subscription-Key", self.key.expose());
        ERRORS.body(ERRORS.sent(request).await?).map(drop)
    }

    fn definition(&self, terms: &[String]) -> Value {
        let mut definition = json!({
            "enhancedMode": {
                "enabled": true,
                "model": "MAI-Transcribe-2.5",
                "modelOptions": {"timestamps": "word", "transcribeStyle": "verbatim"}
            }
        });
        if !terms.is_empty() {
            definition["phraseList"] = json!({ "phrases": terms });
        }
        if self.says_language {
            // More than one is refused.
            definition["locales"] = json!(["ja"]);
        }
        definition
    }
}

/// The samples as they are, behind the header of a WAV file.
fn wav(Sound(samples): &Sound) -> Bytes {
    const RATE: u32 = 16_000;
    const BYTES: u16 = 2;
    let length = samples.len() as u32;
    let mut wav = Vec::with_capacity(44 + samples.len());
    wav.extend(b"RIFF");
    wav.extend((36 + length).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    // Plain samples of one channel.
    wav.extend([1u16, 1].map(u16::to_le_bytes).concat());
    wav.extend(
        [RATE, RATE * u32::from(BYTES)]
            .map(u32::to_le_bytes)
            .concat(),
    );
    wav.extend([BYTES, 8 * BYTES].map(u16::to_le_bytes).concat());
    wav.extend(b"data");
    wav.extend(length.to_le_bytes());
    wav.extend(&samples[..]);
    wav.into()
}

/// From the general to the exact one. The reference shows an error by itself, and another page one below `error`.
fn codes(answer: &Value) -> Vec<&str> {
    let mut codes = Vec::new();
    let mut error = answer.get("error").or(Some(answer));
    while let Some(inner) = error {
        codes.extend(inner["code"].as_str());
        let details = inner["details"].as_array().into_iter().flatten();
        codes.extend(details.filter_map(|detail| detail["code"].as_str()));
        error = inner.get("innerError").filter(|inner| inner.is_object());
    }
    codes
}

#[derive(Deserialize)]
struct Answer {
    phrases: Vec<Phrase>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Phrase {
    text: String,
    offset_milliseconds: u32,
    duration_milliseconds: u32,
    #[serde(default)]
    words: Vec<Timed>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Timed {
    text: String,
    offset_milliseconds: u32,
    duration_milliseconds: u32,
}

/// The reference says that a word has its signs with it, and the examples show words without them. So the signs come
/// from the phrase, wherever they are.
fn words(phrases: Vec<Phrase>) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    for phrase in phrases {
        // Two phrases have nothing between them. In a language with spaces they would run into each other.
        if let Some(last) = words.last_mut()
            && last
                .text
                .ends_with(|letter: char| letter.is_ascii_graphic())
            && phrase
                .text
                .starts_with(|letter: char| letter.is_ascii_graphic())
        {
            last.text.push(' ');
        }
        words.extend(words_of(phrase));
    }
    words
}

/// The phrase says what was said, and its words when. All texts that come out of here are the text of the phrase, one
/// after the other: nothing is lost, and nothing is said twice. A word can be written in another way there, such as 十個
/// for 10個. What the phrase has between two words that are found is what those between them have said, all together.
fn words_of(phrase: Phrase) -> Vec<Word> {
    let timed = |text: &str, offset: u32, duration: u32| Word {
        text: text.to_owned(),
        start_ms: offset,
        end_ms: offset.saturating_add(duration),
    };
    if phrase.text.trim().is_empty() {
        let words = phrase.words.iter();
        return words
            .map(|word| {
                timed(
                    &word.text,
                    word.offset_milliseconds,
                    word.duration_milliseconds,
                )
            })
            .collect();
    }
    let mut words: Vec<Word> = Vec::with_capacity(phrase.words.len());
    // Those that were not found since the last one that was, as one word.
    let mut unknown: Option<Word> = None;
    let mut rest = &*phrase.text;
    let that_say_something = |word: &&Timed| !word.text.trim().is_empty();
    for word in phrase.words.iter().filter(that_say_something) {
        let mut this = timed("", word.offset_milliseconds, word.duration_milliseconds);
        let Some(place) = place_of(word.text.trim(), rest) else {
            match &mut unknown {
                Some(unknown) => unknown.end_ms = unknown.end_ms.max(this.end_ms),
                None => unknown = Some(this),
            }
            continue;
        };
        this.text += give(&rest[..place.start], unknown.take(), &mut words);
        // As the phrase has it, where a sentence begins with a capital.
        this.text += &rest[place.clone()];
        words.push(this);
        rest = &rest[place.end..];
    }
    let left = give(rest, unknown, &mut words);
    if !left.is_empty() {
        // Nothing of it was found.
        let (offset, duration) = (phrase.offset_milliseconds, phrase.duration_milliseconds);
        words.push(timed(left, offset, duration));
    }
    words
}

/// Gives this text to the words that were not found in it, and the signs before it to the last word that was. Returns
/// signs that nobody has taken because they are the first of all, such as a bracket that is opened.
fn give<'a>(text: &'a str, unknown: Option<Word>, words: &mut Vec<Word>) -> &'a str {
    let letters = unknown
        .as_ref()
        .and_then(|_| text.find(char::is_alphanumeric));
    let (mut signs, letters) = text.split_at(letters.unwrap_or(text.len()));
    if let Some(last) = words.last_mut() {
        last.text += signs;
        signs = "";
    }
    match unknown {
        Some(word) if !letters.is_empty() => {
            words.push(Word {
                text: format!("{signs}{letters}"),
                ..word
            });
            ""
        }
        _ => signs,
    }
}

/// Where a word stands for the first time, with small and capital letters being the same.
fn place_of(word: &str, text: &str) -> Option<Range<usize>> {
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let mut starts = text.char_indices().map(|(start, _)| start);
    starts.find_map(|start| {
        let mut rest = text[start..].chars();
        let is_here =
            (word.chars()).all(|letter| rest.next().is_some_and(|other| same(letter, other)));
        is_here.then(|| start..text.len() - rest.as_str().len())
    })
}

impl Speech for Azure {
    fn id(&self) -> &'static str {
        ERRORS.service
    }

    fn name(&self) -> &'static str {
        "Microsoft Azure"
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

    fn forget<'a>(&'a self, _kept: &'a str) -> BoxFuture<'a, Result<(), ServiceFailure>> {
        async { Ok(()) }.boxed()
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

    /// The phrases with these words in them, each 100 ms long. What comes out, one after the other.
    fn written(phrases: &[(&str, &[&str])]) -> Vec<String> {
        let phrases = phrases.iter().map(|(text, words)| Phrase {
            text: (*text).to_owned(),
            offset_milliseconds: 0,
            duration_milliseconds: 100 * words.len() as u32,
            words: (0..)
                .zip(*words)
                .map(|(number, text)| Timed {
                    text: (*text).to_owned(),
                    offset_milliseconds: 100 * number,
                    duration_milliseconds: 100,
                })
                .collect(),
        });
        words(phrases.collect())
            .into_iter()
            .map(|word| word.text)
            .collect()
    }

    #[test]
    fn a_sign_belongs_to_the_word_before_it() {
        for (text, words, expected) in [
            // Beside the words, and in them.
            (
                "はい。そう、です。",
                &["はい", "そう", "です"][..],
                &["はい。", "そう、", "です。"][..],
            ),
            (
                "はい。そう、です。",
                &["はい。", "そう、", "です。"],
                &["はい。", "そう、", "です。"],
            ),
            ("「はい」と", &["はい", "と"], &["「はい」", "と"]),
            (
                "With custom speech, you.",
                &["with", "custom", "speech", "you"],
                &["With ", "custom ", "speech, ", "you."],
            ),
            // Each letter by itself, and more than once.
            ("ははは!", &["は", "は", "は"], &["は", "は", "は!"]),
            ("👨‍👩‍👧と🎉。", &["👨‍👩‍👧", "と", "🎉"], &["👨‍👩‍👧", "と", "🎉。"]),
            // Small and capital letters can have another length.
            ("Ünder, ẞ.", &["ünder", "ß"], &["Ünder, ", "ẞ."]),
        ] {
            assert_eq!(written(&[(text, words)]), expected, "{text}");
        }
    }

    /// The service writes numbers and names in two ways, and people get the one of the phrase.
    #[test]
    fn a_word_that_the_phrase_writes_in_another_way_loses_nothing() {
        for (text, words, expected) in [
            (
                "100円、です。",
                &["百", "円", "です"][..],
                &["100", "円、", "です。"][..],
            ),
            ("はい、10個。", &["はい", "十個"], &["はい、", "10個。"]),
            (
                "ええ。10月3日、田んぼで。",
                &["ええ", "十", "月", "三", "日", "田んぼ", "で"],
                &["ええ。", "10", "月", "3", "日、", "田んぼ", "で。"],
            ),
            ("「10個」と", &["十個", "と"], &["「10個」", "と"]),
            ("「10個」", &["十", "コ"], &["「10個」"]),
            (
                "Dr. Smith, hello.",
                &["doctor", "smith", "hello"],
                &["Dr. ", "Smith, ", "hello."],
            ),
            // The phrase has nothing for the second one.
            ("はい。", &["はい", "ええ"], &["はい。"]),
            ("はい。", &["はい", ""], &["はい。"]),
            ("🎉。", &["パチパチ"], &["🎉。"]),
        ] {
            let written = written(&[(text, words)]);
            assert_eq!(written, expected, "{text}");
            assert_eq!(written.concat(), text);
        }
        // Without a text the words are all that there is.
        assert_eq!(written(&[("", &["はい"])]), ["はい"]);
    }

    #[test]
    fn words_that_are_not_found_share_their_time() {
        let answer = r#"{"phrases": [{
            "text": "はい、2026年。", "offsetMilliseconds": 0, "durationMilliseconds": 2000, "words": [
                {"text": "はい", "offsetMilliseconds": 0, "durationMilliseconds": 400},
                {"text": "二千", "offsetMilliseconds": 500, "durationMilliseconds": 300},
                {"text": "二十六", "offsetMilliseconds": 800, "durationMilliseconds": 700},
                {"text": "年", "offsetMilliseconds": 1500, "durationMilliseconds": 500}
            ]
        }]}"#;
        let answer: Answer = serde_json::from_str(answer).unwrap();
        let words = words(answer.phrases);
        let words: Vec<_> = (words.iter())
            .map(|word| (&*word.text, word.start_ms, word.end_ms))
            .collect();
        let expected = [
            ("はい、", 0, 400),
            ("2026", 500, 1_500),
            ("年。", 1_500, 2_000),
        ];
        assert_eq!(words, expected);
    }

    #[test]
    fn phrases_do_not_run_into_each_other() {
        let phrases: [(&str, &[&str]); 4] = [
            ("Hello.", &["hello"]),
            ("Good evening.", &["good", "evening"]),
            ("こんばんは。", &["こんばんは"]),
            ("はい。", &["はい"]),
        ];
        assert_eq!(
            written(&phrases).concat(),
            "Hello. Good evening.こんばんは。はい。"
        );
    }

    #[test]
    fn a_phrase_without_words_is_one() {
        let answer = r#"{"phrases": [{"text": "はい。", "offsetMilliseconds": 40, "durationMilliseconds": 960}]}"#;
        let answer: Answer = serde_json::from_str(answer).unwrap();
        let expected = Word {
            text: "はい。".into(),
            start_ms: 40,
            end_ms: 1_000,
        };
        assert_eq!(words(answer.phrases), [expected]);
    }

    #[test]
    fn the_header_says_what_follows() {
        let samples = [1i16, -2, 3];
        let sound = Sound(samples.map(i16::to_le_bytes).concat().into());
        let wav = wav(&sound);
        let mut read = hound::WavReader::new(&wav[..]).unwrap();
        let expected = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        assert_eq!((read.spec(), wav.len()), (expected, 50));
        let read: Result<Vec<i16>, _> = read.samples().collect();
        assert_eq!(read.unwrap(), samples);
    }

    #[test]
    fn an_error_is_known_in_both_forms() {
        let error = json!({"code": "InvalidArgument", "innerError": {"code": "QuotaViolation"}});
        let expected = ["InvalidArgument", "QuotaViolation"];
        assert_eq!(codes(&error), expected);
        assert_eq!(codes(&json!({ "error": error })), expected);
        assert_eq!(codes(&json!(["nothing"])), [""; 0]);
    }
}
