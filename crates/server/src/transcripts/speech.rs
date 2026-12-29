//! The seam to whatever makes words out of speech.

pub mod azure;
pub mod elevenlabs;

use std::collections::HashSet;
use std::fmt;
use std::time::Duration;

use axum::body::Bytes;
use clowdermeet_protocol::clean_terms;
use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};

use super::asking::ServiceFailure;
use super::settings::Key;

/// One person's speech: 16 kHz, one channel, 16 bit, little endian.
#[derive(Clone, PartialEq, Eq)]
pub struct Sound(pub Bytes);

/// Nobody needs to see the samples.
impl fmt::Debug for Sound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sound({} bytes)", self.0.len())
    }
}

/// A word, or a sign or a space between two. All texts one after the other are what was said. The times are
/// milliseconds from the beginning of the sound.
#[derive(Clone, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub start_ms: u32,
    pub end_ms: u32,
}

/// What was said stays out of every log.
impl fmt::Debug for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Word({} to {} ms)", self.start_ms, self.end_ms)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub words: Vec<Word>,
    /// By which the service knows what it still keeps of this. `forget` takes it.
    pub kept: Option<String>,
}

pub trait Speech: Send + Sync {
    /// In the database: "elevenlabs".
    fn id(&self) -> &'static str;

    /// For people: "ElevenLabs".
    fn name(&self) -> &'static str;

    /// Whether the audio leaves this server. Only then are people told, and only then does the limit of the day count.
    fn outside(&self) -> bool;

    /// How many parcels it may have at the same moment.
    fn at_once(&self) -> usize;

    /// How long one parcel may take.
    fn patience(&self) -> Duration;

    /// One request, and no second try.
    fn write<'a>(
        &'a self,
        sound: Sound,
        terms: &'a [String],
    ) -> BoxFuture<'a, Result<Written, ServiceFailure>>;

    /// Has the service delete what it still keeps. Also well if it has nothing.
    fn forget<'a>(&'a self, kept: &'a str) -> BoxFuture<'a, Result<(), ServiceFailure>>;

    /// Whether it takes the key for speech, by asking something that it has no price for. Nothing is written down.
    fn try_key(&self) -> BoxFuture<'_, Result<(), ServiceFailure>>;

    /// With which key this was made that the service keeps: see [`mark_of`].
    fn mark(&self, kept: &str) -> KeyMark;
}

/// By which a key is known again, and nothing else is known of it.
pub type KeyMark = [u8; 32];

/// Only the key with which something was made can have it deleted. The service answers any other one that it has nothing
/// of that, and that would look as if it were deleted.
///
/// This is a hash, as the database has them of our own tokens: a key is as long and as random as those. The id is in it
/// too, so that nobody sees which of them were made with the same key.
pub(super) fn mark_of(key: &Key, kept: &str) -> KeyMark {
    let text = format!("clowdermeet leftover 1\n{kept}\n{}", key.expose());
    Sha256::digest(text).into()
}

/// More of them make one of the services bill at least 20 seconds for each request.
const MAX_SENT_TERMS: usize = 100;
/// They mean something to the services, or are refused by one of them.
const SIGNS: [char; 7] = ['<', '>', '{', '}', '[', ']', '\\'];

/// What goes along with the audio of a recording: the names of its people, the title of the meeting, and what the host
/// has typed, in this order and each once.
///
/// Nobody wrote the names and the title for this. So signs that a service does not take are cut out of them, and what is
/// too long or has too many words then is left out.
pub fn terms<'a>(
    names: impl IntoIterator<Item = &'a str>,
    title: &'a str,
    typed: &'a [String],
) -> Vec<String> {
    let found = names.into_iter().chain([title]);
    let without_signs = found.map(|text| text.replace(SIGNS, " "));
    let that_fit = without_signs.filter_map(|text| clean_terms(&[text]).ok());
    let mut seen = HashSet::new();
    let all = that_fit.flatten().chain(typed.iter().cloned());
    all.filter(|term| seen.insert(term.clone()))
        .take(MAX_SENT_TERMS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::cutting::{Piece, place};
    use super::super::summary::SummaryFailure;
    use super::*;

    #[test]
    fn names_come_first_then_the_title_then_what_the_host_has_typed() {
        let typed = ["田んぼ", "参加者B"].map(String::from);
        assert_eq!(
            terms(["参加者A", "参加者B", "参加者A"], "定例 <公開>", &typed),
            ["参加者A", "参加者B", "定例 公開", "田んぼ"]
        );
    }

    #[test]
    fn a_title_that_no_service_takes_is_left_out() {
        let typed = ["田んぼ".to_owned()];
        for title in ["", "[]", &"あ".repeat(51), "one two three four five six"] {
            assert_eq!(terms(["参加者A"], title, &typed), ["参加者A", "田んぼ"]);
        }
        let long = "あ".repeat(50);
        assert_eq!(terms([], &long, &[]), std::slice::from_ref(&long));
    }

    #[test]
    fn no_more_than_a_hundred_go_along() {
        let names: Vec<String> = (0..60).map(|number| format!("参加者{number}")).collect();
        let typed: Vec<String> = (0..80).map(|number| format!("言葉{number}")).collect();
        let sent = terms(names.iter().map(String::as_str), "定例", &typed);
        assert_eq!(sent.len(), 100);
        assert_eq!(
            (&*sent[59], &*sent[60], &*sent[99]),
            ("参加者59", "定例", "言葉38")
        );
    }

    #[test]
    fn a_key_is_known_again_only_for_the_same_id() {
        let [one, other] = ["sk_0123456789abcdef", "sk_0123456789abcdeg"];
        let mark = |key: &str, kept| mark_of(&Key::new(key.to_owned()), kept);
        assert_eq!(mark(one, "a"), mark(one, "a"));
        assert_ne!(mark(one, "a"), mark(other, "a"));
        assert_ne!(mark(one, "a"), mark(one, "b"));
    }

    #[test]
    fn nobody_sees_the_samples_in_debug_output() {
        let sound = Sound(Bytes::from_static(&[1, 2, 3, 4]));
        assert_eq!(format!("{sound:?}"), "Sound(4 bytes)");
    }

    #[test]
    fn nobody_sees_what_was_said_in_debug_output() {
        let written = Written {
            words: vec![Word {
                text: "カエル".into(),
                start_ms: 100,
                end_ms: 900,
            }],
            kept: None,
        };
        let placed = place(written.words.clone(), &[Piece::from((0, 48_000))]);
        assert_eq!(
            format!("{written:?} {placed:?}"),
            "Written { words: [Word(100 to 900 ms)], kept: None } [Placed(100 to 900 ms)]"
        );
        // A service can repeat it.
        let said = || "カエル".to_owned();
        for failure in [
            ServiceFailure::Refused(said()),
            ServiceFailure::Limit(said()),
            ServiceFailure::of(429, said(), Some(Duration::from_secs(7)), false),
            ServiceFailure::of(500, said(), None, false),
            ServiceFailure::Enough {
                said: said(),
                is_free: true,
            },
            ServiceFailure::Never(said()),
        ] {
            let shown = format!("{:?}", SummaryFailure::Service(failure));
            assert!(!shown.contains("カエル"), "{shown}");
        }
    }
}
