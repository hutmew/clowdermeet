//! What a list of recordings says about their transcripts and summaries. This is only their state. The texts themselves
//! are in `transcripts.rs`.

use clowdermeet_protocol::{
    Making, MakingState, RecordingTexts, SummaryState, TextFailure, TranscriptState, UnixMillis,
};
use serde::Deserialize;
use sqlx::Row;
use sqlx::postgres::PgRow;

use super::{from_text, word};
use crate::transcripts::{Service, Today};

/// For whom a state is meant, and when.
#[derive(Clone, Copy, Debug, Default)]
pub struct TextView {
    pub today: Today,
    /// Whether it is the host or a co-host. Nobody else hears that something has failed or is being made anew.
    pub controls: bool,
}

/// What `texts` needs. `main` is the transcript that people read, or the first one if none is there to read yet, and
/// `next` the one that is to take its place.
macro_rules! texts_columns {
    () => {
        "recordings.told_speech, recordings.told_summary,
         main.id as main_id, main.readable, main.revision,
         main.state as main_state, main.failure as main_failure, main.speech as main_service,
         (extract(epoch from main.again_at) * 1000)::bigint as main_again_at, main.asked_ms as main_asked_ms,
         (select coalesce(sum(length_ms), 0)::bigint from transcript_parcels
              where transcript_id = main.id and state = 'open') as main_open_ms,
         main.lines,
         exists (select from transcript_parcels where transcript_id = main.id and state <> 'written') as has_holes,
         next.id as next_id,
         next.state as next_state, next.failure as next_failure, next.speech as next_service,
         (extract(epoch from next.again_at) * 1000)::bigint as next_again_at, next.asked_ms as next_asked_ms,
         (select coalesce(sum(length_ms), 0)::bigint from transcript_parcels
              where transcript_id = next.id and state = 'open') as next_open_ms,
         summaries.state as summary_state, summaries.failure as summary_failure, summaries.service as summary_service,
         (extract(epoch from summaries.again_at) * 1000)::bigint as summary_again_at,
         summaries.content is not null as has_summary,
         (extract(epoch from summaries.made_at) * 1000)::bigint as summary_made_at"
    };
}

macro_rules! texts_tables {
    () => {
        " left join transcripts as main on main.recording_id = recordings.id and main.replaces is null
          left join transcripts as next on next.recording_id = recordings.id and next.replaces is not null
          left join summaries on summaries.transcript_id = main.id "
    };
}

pub(super) use {texts_columns, texts_tables};

/// `transcripts.state` and `summaries.state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Waiting,
    Working,
    Done,
    Failed,
}

/// Something that a service was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Order {
    state: State,
    failure: Option<TextFailure>,
    again_at: Option<UnixMillis>,
    /// The id of the service.
    service: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TranscriptRow {
    order: Order,
    /// The length of what was asked for, and of what is still to be done of it.
    asked_ms: i64,
    open_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MainRow {
    id: String,
    row: TranscriptRow,
    readable: bool,
    revision: i32,
    lines: i32,
    has_holes: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SummaryRow {
    order: Order,
    /// Null if there is none to read.
    made_at: Option<UnixMillis>,
}

/// Everything about the texts of one recording, as the database has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TextsRow {
    told_speech: Option<String>,
    told_summary: Option<String>,
    main: Option<MainRow>,
    next: Option<TranscriptRow>,
    summary: Option<SummaryRow>,
}

/// From a row with `texts_columns`.
pub(super) fn texts(row: &PgRow, view: TextView) -> sqlx::Result<RecordingTexts> {
    Ok(TextsRow::read(row)?.seen_by(view))
}

impl TextsRow {
    fn read(row: &PgRow) -> sqlx::Result<Self> {
        let millis = |column: &str| {
            let at: Option<i64> = row.try_get(column)?;
            Ok::<_, sqlx::Error>(at.map(|at| UnixMillis(at as u64)))
        };
        let order = |of: &str| {
            let failure: Option<String> = row.try_get(&*format!("{of}_failure"))?;
            Ok::<_, sqlx::Error>(Order {
                state: word(row, &format!("{of}_state"))?,
                failure: failure.map(from_text).transpose()?,
                again_at: millis(&format!("{of}_again_at"))?,
                service: row.try_get(&*format!("{of}_service"))?,
            })
        };
        let transcript = |of: &str| {
            Ok::<_, sqlx::Error>(TranscriptRow {
                order: order(of)?,
                asked_ms: row.try_get(&*format!("{of}_asked_ms"))?,
                open_ms: row.try_get(&*format!("{of}_open_ms"))?,
            })
        };
        let main = match row.try_get("main_id")? {
            Some(id) => Some(MainRow {
                id,
                row: transcript("main")?,
                readable: row.try_get("readable")?,
                revision: row.try_get("revision")?,
                lines: row.try_get("lines")?,
                has_holes: row.try_get("has_holes")?,
            }),
            None => None,
        };
        let next: Option<String> = row.try_get("next_id")?;
        let summary: Option<String> = row.try_get("summary_state")?;
        let has_summary: bool = row.try_get("has_summary")?;
        Ok(Self {
            told_speech: row.try_get("told_speech")?,
            told_summary: row.try_get("told_summary")?,
            main,
            next: next.map(|_| transcript("next")).transpose()?,
            summary: match summary {
                Some(_) => Some(SummaryRow {
                    order: order("summary")?,
                    made_at: millis("summary_made_at")?.filter(|_| has_summary),
                }),
                None => None,
            },
        })
    }

    fn seen_by(&self, TextView { today, controls }: TextView) -> RecordingTexts {
        let readable = self.main.as_ref().filter(|main| main.readable);
        RecordingTexts {
            told_speech: was_told(self.told_speech.as_deref(), today.speech),
            told_summary: was_told(self.told_summary.as_deref(), today.summary),
            speech_by_host: controls && today.speech.is_some_and(|speech| speech.by_host),
            summary_by_host: controls && today.summary.is_some_and(|summary| summary.by_host),
            transcript: self.transcript(today, controls),
            // There is none without lines to make it of.
            summary: match &self.summary {
                Some(summary) if readable.is_some() => summary.state(today, controls),
                _ => SummaryState::None,
            },
            version: readable.map_or_else(String::new, |main| {
                let made_at = self.summary.as_ref().and_then(|summary| summary.made_at);
                let made_at = made_at.map(|at| at.0.to_string()).unwrap_or_default();
                format!("{}-{}-{made_at}", main.id, main.revision)
            }),
        }
    }

    fn transcript(&self, today: Today, controls: bool) -> TranscriptState {
        let Some(main) = &self.main else {
            return TranscriptState::None;
        };
        if !main.readable {
            return match main.row.making(today) {
                Some(MakingState::Waiting) => TranscriptState::Waiting,
                Some(MakingState::Working { percent }) => TranscriptState::Working { percent },
                Some(MakingState::Failed { reason, again_at }) if controls => {
                    TranscriptState::Failed { reason, again_at }
                }
                _ => TranscriptState::None,
            };
        }
        let whole = self.next.as_ref().and_then(|next| next.making(today));
        let making = match whole {
            Some(state) => Some(Making { whole: true, state }),
            None => (main.row.making(today)).map(|state| Making {
                whole: false,
                state,
            }),
        };
        let is_the_same = today
            .speech
            .is_some_and(|speech| speech.id == main.row.order.service);
        TranscriptState::Complete {
            lines: main.lines as u32,
            has_holes: main.has_holes,
            may_fill: controls && main.has_holes && is_the_same,
            making: making.filter(|_| controls),
        }
    }
}

impl TranscriptRow {
    /// None if it is done.
    fn making(&self, today: Today) -> Option<MakingState> {
        Some(match self.order.state {
            State::Waiting => MakingState::Waiting,
            State::Working => {
                let settled = (self.asked_ms - self.open_ms).max(0) * 100;
                let percent = settled.checked_div(self.asked_ms).unwrap_or(0);
                MakingState::Working {
                    percent: percent.min(100) as u8,
                }
            }
            State::Failed => {
                let (reason, again_at) = self.order.why(today.speech);
                MakingState::Failed { reason, again_at }
            }
            State::Done => return None,
        })
    }
}

impl SummaryRow {
    fn state(&self, today: Today, controls: bool) -> SummaryState {
        match self.order.state {
            State::Done => SummaryState::Complete,
            // The others read the one from before, and hear nothing of the new one.
            _ if !controls && self.made_at.is_some() => SummaryState::Complete,
            State::Waiting | State::Working => SummaryState::Working,
            State::Failed if controls => {
                let (reason, again_at) = self.order.why(today.summary);
                SummaryState::Failed { reason, again_at }
            }
            State::Failed => SummaryState::None,
        }
    }
}

impl Order {
    /// Why it has failed, as it is today. So the button beside the reason always does something.
    fn why(&self, today: Option<Service>) -> (TextFailure, Option<UnixMillis>) {
        use TextFailure::{DailyLimit, NoService, ServiceChanged, ServiceUnavailable};
        let reason = match (today, self.failure) {
            (None, _) => NoService,
            (Some(service), _) if service.id != self.service => ServiceChanged,
            // That is not true any more.
            (Some(_), Some(NoService | ServiceChanged)) => ServiceUnavailable,
            // Nor is this. The day of the whole server was used up, and the own key of the host has none.
            (Some(service), Some(DailyLimit)) if service.by_host => ServiceUnavailable,
            (Some(_), failure) => failure.unwrap_or(TextFailure::Internal),
        };
        (reason, self.again_at.filter(|_| reason == DailyLimit))
    }
}

/// Whether everybody whose voice is in the recording had this service on their screen, or needs to know of none.
fn was_told(told: Option<&str>, today: Option<Service>) -> bool {
    today.is_some_and(|service| !service.outside || told == Some(service.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEECH: Service = Service {
        id: "elevenlabs",
        outside: true,
        by_host: false,
    };
    const CLAUDE: Service = Service {
        id: "anthropic",
        outside: true,
        by_host: false,
    };
    const TODAY: Today = Today {
        speech: Some(SPEECH),
        summary: Some(CLAUDE),
    };
    const HOST: TextView = TextView {
        today: TODAY,
        controls: true,
    };
    const GUEST: TextView = TextView {
        today: TODAY,
        controls: false,
    };
    const TOMORROW: UnixMillis = UnixMillis(86_400_000);

    fn order(state: State, failure: Option<TextFailure>, service: Service) -> Order {
        Order {
            state,
            failure,
            again_at: (failure == Some(TextFailure::DailyLimit)).then_some(TOMORROW),
            service: service.id.to_owned(),
        }
    }

    fn transcript(state: State, failure: Option<TextFailure>) -> TranscriptRow {
        TranscriptRow {
            order: order(state, failure, SPEECH),
            asked_ms: 1_000,
            open_ms: if state == State::Done { 0 } else { 580 },
        }
    }

    fn with(readable: bool, row: TranscriptRow, next: Option<TranscriptRow>) -> TextsRow {
        TextsRow {
            main: Some(MainRow {
                id: "t1".into(),
                row,
                readable,
                revision: 3,
                lines: 42,
                has_holes: false,
            }),
            next,
            ..TextsRow::default()
        }
    }

    fn complete(making: Option<Making>) -> TranscriptState {
        TranscriptState::Complete {
            lines: 42,
            has_holes: false,
            may_fill: false,
            making,
        }
    }

    #[test]
    fn a_first_transcript_goes_from_waiting_to_complete() {
        assert_eq!(
            TextsRow::default().seen_by(HOST).transcript,
            TranscriptState::None
        );
        for (state, expected) in [
            (State::Waiting, TranscriptState::Waiting),
            (State::Working, TranscriptState::Working { percent: 42 }),
        ] {
            let row = with(false, transcript(state, None), None);
            for view in [HOST, GUEST] {
                let seen = row.seen_by(view);
                assert_eq!((seen.transcript, &*seen.version), (expected, ""));
            }
        }
        let row = with(true, transcript(State::Done, None), None);
        for view in [HOST, GUEST] {
            let seen = row.seen_by(view);
            assert_eq!((seen.transcript, &*seen.version), (complete(None), "t1-3-"));
        }
    }

    #[test]
    fn the_percentage_stays_between_nothing_and_all() {
        for (asked_ms, open_ms, expected) in [
            (0, 0, 0),
            (1_000, 1_000, 0),
            (1_000, 1, 99),
            (1_000, 0, 100),
            (1_000, 2_000, 0),
        ] {
            let row = TranscriptRow {
                asked_ms,
                open_ms,
                ..transcript(State::Working, None)
            };
            let percent = expected;
            assert_eq!(row.making(TODAY), Some(MakingState::Working { percent }));
        }
    }

    /// Nobody else could do anything about it, and a sentence about a failure would only worry them.
    #[test]
    fn only_the_host_and_the_co_hosts_hear_that_something_has_failed() {
        let reason = TextFailure::ServiceLimit;
        let failed = transcript(State::Failed, Some(reason));
        let first = with(false, failed.clone(), None);
        let expected = TranscriptState::Failed {
            reason,
            again_at: None,
        };
        assert_eq!(first.seen_by(HOST).transcript, expected);
        assert_eq!(first.seen_by(GUEST).transcript, TranscriptState::None);

        let mut row = with(true, transcript(State::Done, None), None);
        for (made_at, others_see) in [
            (None, SummaryState::None),
            (Some(UnixMillis(9)), SummaryState::Complete),
        ] {
            row.summary = Some(SummaryRow {
                order: order(State::Failed, Some(reason), CLAUDE),
                made_at,
            });
            let expected = SummaryState::Failed {
                reason,
                again_at: None,
            };
            assert_eq!(row.seen_by(HOST).summary, expected);
            assert_eq!(row.seen_by(GUEST).summary, others_see);
        }
    }

    #[test]
    fn only_the_host_and_the_co_hosts_hear_that_a_summary_is_made_anew() {
        let mut row = with(true, transcript(State::Done, None), None);
        for (made_at, others_see) in [
            (None, SummaryState::Working),
            (Some(UnixMillis(9)), SummaryState::Complete),
        ] {
            row.summary = Some(SummaryRow {
                order: order(State::Waiting, None, CLAUDE),
                made_at,
            });
            assert_eq!(row.seen_by(HOST).summary, SummaryState::Working);
            assert_eq!(row.seen_by(GUEST).summary, others_see);
        }
    }

    #[test]
    fn only_the_host_and_the_co_hosts_hear_what_is_made_beside_it() {
        let reason = TextFailure::ServiceRefused;
        let again_at = None;
        for (state, failure, expected) in [
            (State::Waiting, None, MakingState::Waiting),
            (State::Working, None, MakingState::Working { percent: 42 }),
            (
                State::Failed,
                Some(reason),
                MakingState::Failed { reason, again_at },
            ),
        ] {
            let done = transcript(State::Done, None);
            let anew = with(true, done, Some(transcript(state, failure)));
            let missing = with(true, transcript(state, failure), None);
            for (row, whole) in [(anew, true), (missing, false)] {
                let state = expected;
                assert_eq!(
                    row.seen_by(HOST).transcript,
                    complete(Some(Making { whole, state }))
                );
                assert_eq!(row.seen_by(GUEST).transcript, complete(None));
                // The one that is there is read as before.
                assert_eq!(row.seen_by(GUEST).version, "t1-3-");
            }
        }
    }

    #[test]
    fn only_the_service_that_has_written_the_rest_fills_holes() {
        let mut row = with(true, transcript(State::Done, None), None);
        row.main.as_mut().unwrap().has_holes = true;
        let may_fill = |view: TextView| match row.seen_by(view).transcript {
            TranscriptState::Complete {
                may_fill,
                has_holes: true,
                ..
            } => may_fill,
            other => panic!("{other:?}"),
        };
        assert!(may_fill(HOST));
        assert!(!may_fill(GUEST));
        for speech in [
            None,
            Some(Service {
                id: "azure",
                ..SPEECH
            }),
        ] {
            let today = Today { speech, ..TODAY };
            assert!(!may_fill(TextView { today, ..HOST }));
        }
    }

    #[test]
    fn the_reason_is_the_one_that_counts_today() {
        use TextFailure::*;
        let other = Service {
            id: "another",
            ..SPEECH
        };
        for stored in [
            ServiceRefused,
            ServiceLimit,
            ServiceUnavailable,
            ServiceChanged,
            NoService,
            DailyLimit,
            FilesMissing,
            Internal,
        ] {
            let row = transcript(State::Failed, Some(stored));
            let why = |speech| row.making(Today { speech, ..TODAY });
            let because = |reason, again_at| Some(MakingState::Failed { reason, again_at });
            assert_eq!(why(None), because(NoService, None), "{stored:?}");
            assert_eq!(
                why(Some(other)),
                because(ServiceChanged, None),
                "{stored:?}"
            );
            // One of these two would leave no way to try it again, although there is one now.
            let expected = match stored {
                ServiceChanged | NoService => ServiceUnavailable,
                stored => stored,
            };
            let again_at = (stored == DailyLimit).then_some(TOMORROW);
            assert_eq!(why(Some(SPEECH)), because(expected, again_at), "{stored:?}");
            // An own key has no limit of the day, so nobody has to wait for tomorrow.
            let own = Service {
                by_host: true,
                ..SPEECH
            };
            let expected = match expected {
                DailyLimit => ServiceUnavailable,
                expected => expected,
            };
            assert_eq!(why(Some(own)), because(expected, None), "{stored:?}");
        }
        // A summary goes by its own service.
        let summary = SummaryRow {
            order: order(State::Failed, Some(Declined), CLAUDE),
            made_at: None,
        };
        for (speech, service, reason) in [
            (Some(other), Some(CLAUDE), Declined),
            (Some(SPEECH), Some(other), ServiceChanged),
            (Some(SPEECH), None, NoService),
        ] {
            let today = Today {
                speech,
                summary: service,
            };
            let again_at = None;
            let expected = SummaryState::Failed { reason, again_at };
            assert_eq!(summary.state(today, true), expected);
        }
    }

    #[test]
    fn people_were_told_if_it_was_about_the_service_of_today() {
        let inside = Service {
            outside: false,
            ..SPEECH
        };
        for (told, today, expected) in [
            (Some("elevenlabs"), Some(SPEECH), true),
            (Some("azure"), Some(SPEECH), false),
            (None, Some(SPEECH), false),
            // Nothing leaves this server then.
            (None, Some(inside), true),
            (Some("elevenlabs"), None, false),
            (None, None, false),
        ] {
            assert_eq!(was_told(told, today), expected, "{told:?} {today:?}");
        }
        let row = TextsRow {
            told_speech: Some("elevenlabs".into()),
            ..TextsRow::default()
        };
        let seen = row.seen_by(GUEST);
        assert_eq!((seen.told_speech, seen.told_summary), (true, false));
    }

    #[test]
    fn only_the_host_and_the_co_hosts_hear_whose_key_it_is() {
        let own = |service| Service {
            by_host: true,
            ..service
        };
        let row = TextsRow::default();
        for (speech, summary) in [(true, false), (false, true)] {
            let today = Today {
                speech: Some(if speech { own(SPEECH) } else { SPEECH }),
                summary: Some(if summary { own(CLAUDE) } else { CLAUDE }),
            };
            let seen = row.seen_by(TextView { today, ..HOST });
            assert_eq!(
                (seen.speech_by_host, seen.summary_by_host),
                (speech, summary)
            );
            let seen = row.seen_by(TextView { today, ..GUEST });
            assert_eq!((seen.speech_by_host, seen.summary_by_host), (false, false));
        }
    }

    #[test]
    fn the_version_is_another_one_with_every_other_text() {
        let mut row = with(true, transcript(State::Done, None), None);
        let mut versions = vec![row.seen_by(GUEST).version];
        row.summary = Some(SummaryRow {
            order: order(State::Waiting, None, CLAUDE),
            made_at: None,
        });
        assert_eq!(
            row.seen_by(GUEST).version,
            versions[0],
            "nothing to read yet"
        );
        for made_at in [1, 2] {
            row.summary.as_mut().unwrap().made_at = Some(UnixMillis(made_at));
            versions.push(row.seen_by(GUEST).version);
        }
        row.main.as_mut().unwrap().revision += 1;
        versions.push(row.seen_by(GUEST).version);
        row.main.as_mut().unwrap().id = "t2".into();
        versions.push(row.seen_by(GUEST).version);
        let different: std::collections::HashSet<_> = versions.iter().collect();
        assert_eq!(different.len(), 5, "{versions:?}");
    }
}
