//! What was said in a recording, as text, and its summary.
//!
//! A client shows only what the server says it can do ([`TextServices`]), and whoever sends something out says under
//! which names it was shown to them.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::unseen::{is_unseen, without_useless_signs};
use crate::{LineId, ParticipantId, RecordingSummary, UnixMillis};

/// How many terms a meeting can have.
pub const MAX_TERMS: usize = 80;
/// How many letters a term can have. These are code points of Unicode, as everywhere here.
pub const MAX_TERM_LENGTH: usize = 50;
/// How many words a term can have, with white space between them.
pub const MAX_TERM_WORDS: usize = 5;
/// How many lines one [`CorrectionRequest`] can have.
pub const MAX_CORRECTIONS: usize = 200;
/// How many letters a line can have.
pub const MAX_LINE_LENGTH: usize = 500;

/// What makes the texts of a meeting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct TextServices {
    /// Gets the audio of those who speak, the names of the people and of the meeting, and the terms.
    pub speech: TextService,
    /// Gets the lines with the names, the title and the terms. Null: no summaries are made.
    pub summary: Option<TextService>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct TextService {
    /// By which people know it.
    pub name: String,
    /// Whether it belongs to somebody else, so that something leaves this server. Only then is anybody told.
    pub outside: bool,
}

/// Part of `RecordingSummary`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RecordingTexts {
    /// Whether everybody whose voice is in it had it on their screen that the audio may go to the speech service of
    /// today. True also if that one is not outside, and false without one.
    pub told_speech: bool,
    /// The same for the lines and the summary service of today.
    pub told_summary: bool,
    /// Whether the speech service of today is one that the host has set, with a key of their own. Then only the host can
    /// put right what is wrong with the key. False if it is set for the whole server, and for everybody but the host and
    /// the co-hosts.
    #[serde(default)]
    pub speech_by_host: bool,
    /// The same for the summary service of today.
    #[serde(default)]
    pub summary_by_host: bool,
    pub transcript: TranscriptState,
    pub summary: SummaryState,
    /// Another one whenever there are other lines or another summary. A client then asks for the transcript again. Empty
    /// if there is nothing to read.
    pub version: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum TranscriptState {
    #[default]
    None,
    /// Another recording is being written.
    Waiting,
    Working {
        percent: u8,
    },
    /// There is one to read.
    Complete {
        /// 0 if nobody has spoken, or all of it is missing.
        lines: u32,
        /// Something could not be made into text.
        has_holes: bool,
        /// Whether the missing parts can be tried again: only by the service that has written the rest. False for
        /// everybody but the host and the co-hosts.
        may_fill: bool,
        /// What is being made beside it. Only for the host and the co-hosts.
        making: Option<Making>,
    },
    /// Only for the host and the co-hosts. Everybody else gets `none`.
    Failed {
        reason: TextFailure,
        again_at: Option<UnixMillis>,
    },
}

/// Something that is being made beside a transcript that can be read already.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Making {
    /// True: a whole new one, which takes the place of this one when it is complete. False: the parts that are missing.
    pub whole: bool,
    pub state: MakingState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum MakingState {
    Waiting,
    Working {
        percent: u8,
    },
    Failed {
        reason: TextFailure,
        again_at: Option<UnixMillis>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum SummaryState {
    #[default]
    None,
    /// Waiting or being made. The one from before may still be there. Everybody but the host and the co-hosts gets
    /// `complete` then.
    Working,
    Complete,
    /// Only for the host and the co-hosts. The one from before may still be there. Everybody else gets `complete` then,
    /// and otherwise `none`.
    Failed {
        reason: TextFailure,
        again_at: Option<UnixMillis>,
    },
}

/// Why something was not made, as it is today. Without a service it is `no_service` and with another one
/// `service_changed`, whatever has stopped it before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum TextFailure {
    /// The service does not take what is set for it, such as the key.
    ServiceRefused,
    /// The account with the service is out of money or over a limit.
    ServiceLimit,
    ServiceUnavailable,
    /// The meeting has another service now than the one that was asked for.
    ServiceChanged,
    /// It has none any more.
    NoService,
    /// This server's own limit for one day, which only a setting for the whole server has. Only with this one there is
    /// `again_at`: when the next day begins.
    DailyLimit,
    FilesMissing,
    /// Only a summary: more lines than one request may have.
    TooLong,
    /// Only a summary: the model does not want to.
    Declined,
    Internal,
}

/// `GET /api/rooms/{room_id}/recordings/{recording_id}/transcript`, also if there is none yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Transcript {
    pub room_title: String,
    /// With its `texts`. Its files have the mix that the lines are played from.
    pub recording: RecordingSummary,
    /// As in `RecordingList`.
    pub text_services: Option<TextServices>,
    /// What the field for names and terms begins with. Empty for whoever cannot make a transcript.
    pub terms: Vec<String>,
    /// Everybody with audio. The same name can be there twice, for somebody who came in anew.
    pub speakers: Vec<Speaker>,
    /// In the order in which they began. Empty until there is one to read.
    pub lines: Vec<TranscriptLine>,
    /// What could not be made into text.
    pub holes: Vec<Hole>,
    pub summary: Option<Summary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Speaker {
    pub participant_id: ParticipantId,
    /// As it was during the recording.
    pub display_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct TranscriptLine {
    /// The same line has the same id for as long as the transcript is there. It says nothing about the order.
    pub id: LineId,
    pub participant_id: ParticipantId,
    /// Milliseconds since the recording began, as in all its audio files.
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// Somebody has changed what the service heard.
    pub corrected: bool,
}

/// From when to when somebody's voice could not be made into text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Hole {
    pub participant_id: ParticipantId,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Every `start_ms` in it is the beginning of a line, and null if the model has named one that is not there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Summary {
    pub made_at: UnixMillis,
    /// The lines are not those any more that it was made of.
    pub outdated: bool,
    pub overview: String,
    pub topics: Vec<Topic>,
    pub mentions: Vec<Mention>,
    pub decisions: Vec<Decision>,
    pub actions: Vec<NextAction>,
}

/// What people talked about for a while.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Topic {
    pub title: String,
    pub text: String,
    pub start_ms: Option<u64>,
}

/// Something that came up and that somebody may want to look up: a work, a person, a place, a product.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Mention {
    pub name: String,
    /// How it came up.
    pub note: String,
    pub start_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Decision {
    pub text: String,
    pub start_ms: Option<u64>,
}

/// What somebody has said they will do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct NextAction {
    pub text: String,
    /// The name of a speaker.
    pub who: Option<String>,
    pub start_ms: Option<u64>,
}

/// `POST /api/rooms/{room_id}/recordings/{recording_id}/transcript`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct MakeTranscriptRequest {
    /// Names and special words, in the form of [`clean_terms`] or not yet. The meeting keeps them.
    pub terms: Vec<String>,
    pub summary: bool,
    /// In place of one that is there. That one stays until this one is complete.
    pub replace: bool,
    /// What the dialog named. If `summary` is false, its summary service does not count.
    pub shown: TextServices,
}

/// To go on with a transcript, or to have a summary made: `POST …/transcript/retry` and `POST …/summary`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct TextOrder {
    /// What the sentence at the button named.
    pub shown: TextServices,
}

/// `PUT /api/rooms/{room_id}/recordings/{recording_id}/transcript/lines`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct CorrectionRequest {
    /// 1 to [`MAX_CORRECTIONS`], each line once. A client with more sends them in turns.
    pub lines: Vec<Correction>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Correction {
    pub id: LineId,
    /// Up to [`MAX_LINE_LENGTH`] letters. With an empty one the line is gone from then on.
    pub text: String,
    /// The text that the person has seen.
    pub was: String,
}

/// The answer to a [`CorrectionRequest`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Corrected {
    /// Those of the request as they are now. One that is gone is not there.
    pub lines: Vec<TranscriptLine>,
    /// Those that were left as they are, because their text was not `was` any more.
    pub late: Vec<LineId>,
}

/// What is wrong with a list of terms. If several things are, it is the first of them in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermsProblem {
    /// More than [`MAX_TERMS`].
    TooMany,
    /// One has more than [`MAX_TERM_LENGTH`] letters.
    TooLong,
    /// One has more than [`MAX_TERM_WORDS`] words.
    TooManyWords,
    /// One has a sign that the services do not take: < > { } [ ] \ or a control character.
    WrongSign,
}

impl fmt::Display for TermsProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooMany => write!(f, "there can be {MAX_TERMS} terms at most"),
            Self::TooLong => write!(f, "a term has {MAX_TERM_LENGTH} letters at most"),
            Self::TooManyWords => write!(f, "a term has {MAX_TERM_WORDS} words at most"),
            Self::WrongSign => f.write_str("a term cannot have < > { } [ ] \\ in it"),
        }
    }
}

impl std::error::Error for TermsProblem {}

/// The terms as the server keeps them: without white space at the ends and with one space where there is more between
/// two words, without signs that nobody can see and that no letter needs, without empty ones, and each once. An error if
/// one of them breaks a rule of [`MakeTranscriptRequest`]. Nothing that somebody could see is left out in silence.
pub fn clean_terms(typed: &[String]) -> Result<Vec<String>, TermsProblem> {
    let words = |term: &String| {
        let term = without_useless_signs(term);
        term.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let mut seen = HashSet::new();
    let terms = typed.iter().map(words);
    let terms = terms.filter(|term| !is_unseen(term) && seen.insert(term.clone()));
    let terms: Vec<String> = terms.collect();

    let is_wrong_sign = |c: char| "<>{}[]\\".contains(c) || c.is_control();
    let one_has = |is_wrong: &dyn Fn(&str) -> bool| terms.iter().any(|term| is_wrong(term));
    if terms.len() > MAX_TERMS {
        return Err(TermsProblem::TooMany);
    }
    if one_has(&|term| term.chars().count() > MAX_TERM_LENGTH) {
        return Err(TermsProblem::TooLong);
    }
    if one_has(&|term| term.split(' ').count() > MAX_TERM_WORDS) {
        return Err(TermsProblem::TooManyWords);
    }
    if one_has(&|term| term.contains(is_wrong_sign)) {
        return Err(TermsProblem::WrongSign);
    }
    Ok(terms)
}
