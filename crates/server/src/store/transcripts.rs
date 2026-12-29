//! Transcripts and their summaries, what is still to be done for them, and what the services were sent in a day.
//!
//! **What people read** is the row of `transcripts` with `readable`. One without it is either the first one of its
//! recording, still without `replaces`, or a new one beside it. When that is complete, one transaction makes it readable
//! and deletes the old one, unless something is missing in it that is there in the old one.
//!
//! Rules for whatever writes here:
//! - It begins with the row of `transcripts`, `for update`. If there are two, first the one that is read. An order
//!   locks the row of the recording before that, because there may be no transcript yet.
//! - An answer of a service is written only where somebody still waits for it: into a parcel that is `open`, or into a
//!   summary whose `asked` is still the same. Whatever was deleted or stopped in the meantime stays as it is.
//! - The order of lines is `start_ms`, then `id`.
//! - Whatever adds or deletes lines changes `transcripts.lines` with them.
//! - No text of a line gets into an error or into the log, and no name, title or term.

use std::collections::HashMap;
use std::fmt;

use clowdermeet_protocol::unseen::on_one_line;
use clowdermeet_protocol::{
    AccountId, Corrected, Correction, Hole, LineId, ParticipantId, RecordingFile,
    RecordingFileKind, RecordingId, RoomId, Speaker, Summary, TextFailure, Transcript,
    TranscriptLine, UnixMillis,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{PgConnection, Row};

use super::recordings::recording_in;
use super::texts::TextView;
use super::{Store, again, new_id, to_text};
use crate::transcripts::cutting::{Parcel, Piece};
use crate::transcripts::lines::Line;
use crate::transcripts::speech::KeyMark;
use crate::transcripts::summary::Talk;
use crate::transcripts::{Today, speech};

/// How many requests one order of a summary may send, over restarts too. Each of them may be billed.
const REQUESTS: i32 = 5;
/// The pieces of a parcel are counted in samples of the recording.
const SAMPLES_PER_MS: u64 = 48;

/// Why something cannot be done now. The clients load the list again and find there what has happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotNow(pub &'static str);

/// When the next day (UTC) begins, if the failure in $2 is the limit of a day.
macro_rules! tomorrow {
    () => {
        "case when $2 = 'daily_limit' then
             (date_trunc('day', now() at time zone 'utc') + interval '1 day') at time zone 'utc' end"
    };
}

const IS_BEING_MADE: NotNow = NotNow("one is being made already");
const NOTHING_TO_READ: NotNow = NotNow("there is no transcript to read");
const NO_SERVICE: NotNow = NotNow("this server has no service for that");

/// What somebody has ordered in the dialog.
#[derive(Clone, Copy)]
pub struct TranscriptOrder<'a> {
    pub room: &'a RoomId,
    pub recording: &'a RecordingId,
    /// In the form of `clean_terms`. The meeting keeps them.
    pub typed: &'a [String],
    pub summary: bool,
    /// In place of the one that is there.
    pub replace: bool,
    pub asked_by: &'a AccountId,
    /// The services that were shown to whoever ordered this.
    pub today: Today,
}

impl fmt::Debug for TranscriptOrder<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TranscriptOrder({}, {} terms)",
            self.recording,
            self.typed.len()
        )
    }
}

/// Who has made the meeting. None for one from before there were accounts.
pub type Host = Option<AccountId>;

/// What is being made at this moment, so that something else comes next.
#[derive(Clone, Debug, Default)]
pub struct Busy {
    /// Ids of transcripts.
    pub transcripts: Vec<String>,
    /// Each host has one at a time.
    pub hosts: Vec<String>,
}

/// A transcript that is `waiting` or `working`.
#[derive(Clone)]
pub struct TranscriptJob {
    pub id: String,
    pub recording: RecordingId,
    /// Whose services make it, unless the whole server has some.
    pub host: Host,
    /// The id of the service that was asked for. No other one gets anything of it.
    pub speech: String,
    pub terms: Vec<String>,
    pub asked_by: Option<AccountId>,
    /// Whether it is written down already who speaks in it, and what is to be sent. That can be nothing.
    pub is_planned: bool,
    /// Whether people have something to read already: this one, or the one that it is to replace.
    pub can_be_read: bool,
}

impl fmt::Debug for TranscriptJob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TranscriptJob({}, {} terms)", self.id, self.terms.len())
    }
}

/// Somebody with an audio file in a recording.
#[derive(Clone, PartialEq, Eq)]
pub struct Person {
    pub participant_id: ParticipantId,
    /// As it was during the recording, without what nobody can see. Nobody has looked at it when it was typed.
    pub display_name: String,
    pub file: String,
}

impl Person {
    pub fn new(participant_id: ParticipantId, display_name: &str, file: String) -> Self {
        Self {
            participant_id,
            display_name: on_one_line(display_name),
            file,
        }
    }
}

impl fmt::Debug for Person {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Person({}, {})", self.participant_id, self.file)
    }
}

/// Somebody in a recording, with everything that they have said.
#[derive(Clone, Debug)]
pub struct Voice {
    pub person: Person,
    /// None if the file cannot be read. Then there is one parcel over the whole recording, with a length of 0, that is
    /// `unreadable` from the beginning.
    pub parcels: Option<Vec<Parcel>>,
}

#[derive(Clone, Debug)]
pub struct OpenParcel {
    pub number: i32,
    pub file: String,
    pub pieces: Vec<Piece>,
    pub length_ms: u32,
}

/// Why a parcel becomes a hole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// By the service, for good.
    Refused,
    /// The file.
    Unreadable,
}

/// What becomes of a transcript in which no parcel is open any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completed {
    /// It is the one that people read.
    Readable,
    /// It has less in it than the one that it was to replace, so that one stays. This one is to fail for this reason.
    Worse(TextFailure),
    /// Nobody waits for it any more.
    Unwanted,
}

/// How many parcels a transcript has, and what became of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub parcels: i64,
    pub written: i64,
    pub refused: i64,
    pub unreadable: i64,
    /// Of all of them.
    pub length_ms: i64,
}

/// A summary that is `waiting`.
#[derive(Clone, Debug)]
pub struct SummaryJob {
    /// The id of its transcript.
    pub transcript: String,
    pub recording: RecordingId,
    /// As in `TranscriptJob`.
    pub host: Host,
    /// Which order it is. An answer to another one is thrown away.
    pub asked: String,
    /// The id of the service that was asked for.
    pub service: String,
    pub asked_by: Option<AccountId>,
}

/// Whether one more request for a summary may be sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Counted,
    /// This order has sent as many as it may.
    UsedUp,
    /// Nobody waits for it any more.
    Unwanted,
}

/// The day (UTC) on which something was counted, so that it is given back to the same one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day(String);

/// A transcript as whoever wants to change something finds it. Its row is locked.
struct Found {
    id: String,
    readable: bool,
    /// `waiting` or `working`.
    is_being_made: bool,
    has_failed: bool,
    speech: String,
    next_line: i32,
}

/// The one that people read, or the first one if none is there to read yet, and the one that is to take its place.
async fn found(
    change: &mut PgConnection,
    recording: &RecordingId,
) -> sqlx::Result<(Option<Found>, Option<Found>)> {
    let rows = sqlx::query(
        "select id, replaces is not null as is_new, readable, state in ('waiting', 'working') as is_being_made,
                state = 'failed' as has_failed, speech, next_line
         from transcripts where recording_id = $1 order by replaces is not null for update",
    );
    let (mut main, mut next) = (None, None);
    for row in rows.bind(&recording.0).fetch_all(change).await? {
        let place = match row.try_get("is_new")? {
            true => &mut next,
            false => &mut main,
        };
        *place = Some(Found {
            id: row.try_get("id")?,
            readable: row.try_get("readable")?,
            is_being_made: row.try_get("is_being_made")?,
            has_failed: row.try_get("has_failed")?,
            speech: row.try_get("speech")?,
            next_line: row.try_get("next_line")?,
        });
    }
    Ok((main, next))
}

async fn delete(change: &mut PgConnection, transcript: &Found) -> sqlx::Result<()> {
    let delete = sqlx::query("delete from transcripts where id = $1");
    delete.bind(&transcript.id).execute(change).await?;
    Ok(())
}

/// What this server has written into a column as JSON. The error of serde quotes what it has found, and that can be
/// something that somebody has said.
fn json<T: DeserializeOwned>(row: &PgRow, column: &str) -> sqlx::Result<Option<T>> {
    let value: Option<Json<Value>> = row.try_get(column)?;
    let value = value.map(|Json(value)| serde_json::from_value(value));
    let unknown = |_| sqlx::Error::Decode(format!("{column} is not in its form").into());
    value.transpose().map_err(unknown)
}

fn line(row: &PgRow) -> sqlx::Result<TranscriptLine> {
    Ok(TranscriptLine {
        id: LineId(row.try_get::<i32, _>("id")? as u32),
        participant_id: ParticipantId(row.try_get("participant_id")?),
        start_ms: row.try_get::<i64, _>("start_ms")? as u64,
        end_ms: row.try_get::<i64, _>("end_ms")? as u64,
        text: row.try_get("text")?,
        corrected: row.try_get("corrected")?,
    })
}

/// Everybody whose audio is in these files.
pub fn people_of(files: &[RecordingFile]) -> Vec<Person> {
    let person = |file: &RecordingFile| match &file.kind {
        RecordingFileKind::ParticipantAudio {
            participant_id,
            display_name,
        } => Some(Person::new(
            participant_id.clone(),
            display_name,
            file.name.clone(),
        )),
        _ => None,
    };
    files.iter().filter_map(person).collect()
}

impl Store {
    /// Whether there is anything to read on this server, also from before.
    pub async fn has_transcripts(&self) -> sqlx::Result<bool> {
        sqlx::query_scalar("select exists (select from transcripts where readable)")
            .fetch_one(&self.0)
            .await
    }
}

// What people do.
impl Store {
    /// None if the recording is not one of this room or not over. Everything in one transaction (`repeatable read`), so
    /// that lines and state fit together. `text_services` is None, the store does not know their names.
    pub async fn transcript(
        &self,
        room: &RoomId,
        recording: &RecordingId,
        view: TextView,
    ) -> sqlx::Result<Option<Transcript>> {
        let begin = "begin isolation level repeatable read read only";
        let mut read = self.0.begin_with(begin).await?;
        let recorded = recording_in(&mut read, recording, view).await?;
        let Some(recorded) = recorded.filter(|found| found.room_id == *room) else {
            return Ok(None);
        };
        let row = sqlx::query("select title, terms from rooms where id = $1");
        let row = row.bind(&room.0).fetch_one(&mut *read).await?;
        let terms: Option<Vec<String>> = json(&row, "terms")?;
        let speakers = people_of(&recorded.summary.files).into_iter();
        let speakers = speakers.map(|person| Speaker {
            participant_id: person.participant_id,
            display_name: person.display_name,
        });
        let mut transcript = Transcript {
            room_title: on_one_line(row.try_get("title")?),
            text_services: None,
            // Only for whoever can make a transcript.
            terms: terms.filter(|_| view.controls).unwrap_or_default(),
            speakers: speakers.collect(),
            lines: Vec::new(),
            holes: Vec::new(),
            summary: None,
            recording: recorded.summary,
        };

        let main = sqlx::query(
            "select id, content, transcripts.revision <> summaries.revision as outdated
             from transcripts left join summaries on transcript_id = id
             where recording_id = $1 and replaces is null and readable",
        );
        let Some(main) = main.bind(&recording.0).fetch_optional(&mut *read).await? else {
            return Ok(Some(transcript));
        };
        let id: String = main.try_get("id")?;
        let outdated: Option<bool> = main.try_get("outdated")?;
        let summary: Option<Summary> = json(&main, "content")?;
        transcript.summary = summary.map(|summary| Summary {
            outdated: outdated.unwrap_or(false),
            ..summary
        });
        // The recorder numbers its files in the order in which people were heard.
        let speakers = sqlx::query_as(
            "select participant_id, display_name from transcript_speakers
             where transcript_id = $1 order by length(file), file",
        );
        let speakers: Vec<(String, String)> = speakers.bind(&id).fetch_all(&mut *read).await?;
        let speakers = speakers.into_iter().map(|(id, display_name)| Speaker {
            participant_id: ParticipantId(id),
            display_name,
        });
        transcript.speakers = speakers.collect();
        let lines = sqlx::query(
            "select id, participant_id, start_ms, end_ms, text, original is not null as corrected
             from transcript_lines where transcript_id = $1 order by start_ms, id",
        );
        let lines = lines.bind(&id).fetch_all(&mut *read).await?;
        transcript.lines = lines.iter().map(line).collect::<sqlx::Result<_>>()?;
        let holes = sqlx::query_as(
            "select participant_id, pieces from transcript_parcels
             where transcript_id = $1 and state <> 'written' order by number",
        );
        let holes: Vec<(String, Json<Vec<Piece>>)> = holes.bind(&id).fetch_all(&mut *read).await?;
        let holes = holes.into_iter().filter_map(|(id, Json(pieces))| {
            Some(Hole {
                participant_id: ParticipantId(id),
                start_ms: pieces.first()?.first / SAMPLES_PER_MS,
                end_ms: pieces.last()?.end / SAMPLES_PER_MS,
            })
        });
        transcript.holes = holes.collect();
        transcript.holes.sort_by_key(|hole| hole.start_ms);
        Ok(Some(transcript))
    }

    /// Nothing there: a new one. One that was never complete and has failed: it goes, and a new one comes. One that can
    /// be read: a new one stands beside it. Whatever is there, it needs `replace`. Of two at the same moment one is
    /// refused.
    pub async fn order_transcript(
        &self,
        order: TranscriptOrder<'_>,
    ) -> sqlx::Result<Result<(), NotNow>> {
        let Some(service) = order.today.speech else {
            return Ok(Err(NO_SERVICE));
        };
        let summary = order.today.summary.filter(|_| order.summary);
        if order.summary && summary.is_none() {
            return Ok(Err(NO_SERVICE));
        }
        again(|| async {
            let mut change = self.0.begin().await?;
            // The room before the recording, as everywhere.
            let title = "update rooms set terms = $2 where id = $1 returning title";
            let title: String = sqlx::query_scalar(title)
                .bind(&order.room.0)
                .bind(Json(order.typed))
                .fetch_one(&mut *change)
                .await?;
            let recorded = "select files, next_line from recordings where id = $1 for update";
            let recorded = sqlx::query_as(recorded).bind(&order.recording.0);
            let recorded = recorded.fetch_one(&mut *change);
            let (Json(files), next_line): (Json<Vec<RecordingFile>>, i32) = recorded.await?;
            let (main, next) = found(&mut change, order.recording).await?;
            if [&main, &next].into_iter().flatten().any(|row| row.is_being_made) {
                return Ok(Err(IS_BEING_MADE));
            }
            if main.is_some() && !order.replace {
                return Ok(Err(NotNow("there is one already")));
            }
            if let Some(next) = next {
                delete(&mut change, &next).await?;
            }
            let (replaces, next_line) = match main {
                Some(main) if main.readable => (Some(main.id), main.next_line),
                Some(main) => {
                    delete(&mut change, &main).await?;
                    (None, next_line)
                }
                None => (None, next_line),
            };
            let people = people_of(&files);
            let names = people.iter().map(|person| &*person.display_name);
            sqlx::query(
                "insert into transcripts (id, recording_id, replaces, speech, summary, terms, asked_by, next_line)
                 values ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(new_id())
            .bind(&order.recording.0)
            .bind(replaces)
            .bind(service.id)
            .bind(summary.map(|service| service.id))
            .bind(Json(speech::terms(names, &on_one_line(&title), order.typed)))
            .bind(&order.asked_by.0)
            .bind(next_line)
            .execute(&mut *change)
            .await?;
            change.commit().await?;
            Ok(Ok(()))
        })
        .await
    }

    /// Tries again what has failed, or what is missing. What is written stays. Refused if it was begun with another
    /// service.
    pub async fn retry_transcript(
        &self,
        recording: &RecordingId,
        asked_by: &AccountId,
        today: Today,
    ) -> sqlx::Result<Result<(), NotNow>> {
        again(|| async {
            let mut change = self.0.begin().await?;
            let (main, next) = found(&mut change, recording).await?;
            let Some(row) = next.or(main) else {
                return Ok(Err(NotNow("there is nothing to try again")));
            };
            if row.is_being_made {
                return Ok(Err(IS_BEING_MADE));
            }
            if today.speech.is_none_or(|speech| speech.id != row.speech) {
                return Ok(Err(NotNow("it was begun with another service")));
            }
            let lost = "update transcript_parcels set state = 'open'
                where transcript_id = $1 and state in ('refused', 'unreadable')";
            let lost = sqlx::query(lost).bind(&row.id).execute(&mut *change).await?;
            if !row.has_failed && lost.rows_affected() == 0 {
                return Ok(Err(NotNow("nothing is missing")));
            }
            // One that was never complete goes on with its percentage where it was.
            sqlx::query(
                "update transcripts
                 set state = 'waiting', failure = null, again_at = null, asked_by = $2, asked_at = now(),
                     asked_ms = case when readable then
                         (select coalesce(sum(length_ms), 0) from transcript_parcels
                          where transcript_id = $1 and state = 'open')
                     else asked_ms end
                 where id = $1",
            )
            .bind(&row.id)
            .bind(&asked_by.0)
            .execute(&mut *change)
            .await?;
            change.commit().await?;
            Ok(Ok(()))
        })
        .await
    }

    /// Ends what is being made and throws away what has failed. The one that people read stays. Of missing parts what
    /// was open is `refused` again.
    pub async fn stop_transcript(&self, recording: &RecordingId) -> sqlx::Result<()> {
        let mut change = self.0.begin().await?;
        let (main, next) = found(&mut change, recording).await?;
        if let Some(next) = next {
            delete(&mut change, &next).await?;
        }
        match main {
            Some(main) if !main.readable => delete(&mut change, &main).await?,
            Some(main) => {
                for end in [
                    "update transcripts set state = 'done', failure = null, again_at = null where id = $1",
                    "update transcript_parcels set state = 'refused' where transcript_id = $1 and state = 'open'",
                ] {
                    sqlx::query(end)
                        .bind(&main.id)
                        .execute(&mut *change)
                        .await?;
                }
            }
            None => {}
        }
        change.commit().await
    }

    /// With its summary and with whatever is being made.
    pub async fn delete_transcript(&self, recording: &RecordingId) -> sqlx::Result<()> {
        let mut change = self.0.begin().await?;
        // The recording before its transcripts, as in an order.
        let lock = sqlx::query("select from recordings where id = $1 for update");
        lock.bind(&recording.0).execute(&mut *change).await?;
        let (main, next) = found(&mut change, recording).await?;
        if let Some(main) = main.as_ref().filter(|main| main.readable) {
            let count = sqlx::query("update recordings set next_line = $2 where id = $1");
            let count = count.bind(&recording.0).bind(main.next_line);
            count.execute(&mut *change).await?;
        }
        for row in [next, main].iter().flatten() {
            delete(&mut change, row).await?;
        }
        change.commit().await
    }

    /// Changes each line whose text is still `was`, all in one transaction, and raises `revision` by one if there was
    /// any. An empty text deletes the row of the line. Whoever sends the text that is there changes nothing.
    pub async fn correct_lines(
        &self,
        recording: &RecordingId,
        corrections: &[Correction],
    ) -> sqlx::Result<Result<Corrected, NotNow>> {
        let mut change = self.0.begin().await?;
        let (main, next) = found(&mut change, recording).await?;
        let Some(main) = main.filter(|main| main.readable) else {
            return Ok(Err(NOTHING_TO_READ));
        };
        // Whatever is corrected now would be gone with the old one.
        if next.is_some_and(|next| next.is_being_made) {
            return Ok(Err(IS_BEING_MADE));
        }
        let ids: Vec<i64> = corrections.iter().map(|line| line.id.0.into()).collect();
        // Nobody else changes them before this is over, because that begins with the row of the transcript.
        let texts = sqlx::query_as(
            "select id::bigint, text from transcript_lines where transcript_id = $1 and id = any($2)",
        );
        let texts = texts.bind(&main.id).bind(&ids).fetch_all(&mut *change);
        let texts: HashMap<i64, String> = texts.await?.into_iter().collect();
        let is_late = |line: &&Correction| texts.get(&line.id.0.into()) != Some(&line.was);
        let (late, in_time): (Vec<_>, Vec<_>) = corrections.iter().partition(is_late);
        let changed = in_time.into_iter().filter(|line| line.text != line.was);
        let (emptied, corrected): (Vec<_>, Vec<_>) = changed.partition(|line| line.text.is_empty());
        if !emptied.is_empty() || !corrected.is_empty() {
            let ids = |lines: &[&Correction]| -> Vec<i64> {
                lines.iter().map(|line| line.id.0.into()).collect()
            };
            let delete = "delete from transcript_lines where transcript_id = $1 and id = any($2)";
            let delete = sqlx::query(delete).bind(&main.id).bind(ids(&emptied));
            let deleted = delete.execute(&mut *change).await?.rows_affected();
            let texts: Vec<&str> = corrected.iter().map(|line| &*line.text).collect();
            sqlx::query(
                "update transcript_lines as line set original = coalesce(original, line.text), text = new.text
                 from unnest($2::bigint[], $3::text[]) as new (id, text)
                 where transcript_id = $1 and line.id = new.id",
            )
            .bind(&main.id)
            .bind(ids(&corrected))
            .bind(texts)
            .execute(&mut *change)
            .await?;
            let count =
                "update transcripts set revision = revision + 1, lines = lines - $2 where id = $1";
            let count = sqlx::query(count).bind(&main.id).bind(deleted as i32);
            count.execute(&mut *change).await?;
        }
        let lines = sqlx::query(
            "select id, participant_id, start_ms, end_ms, text, original is not null as corrected
             from transcript_lines where transcript_id = $1 and id = any($2) order by start_ms, id",
        );
        let lines = lines.bind(&main.id).bind(&ids).fetch_all(&mut *change);
        let lines = lines.await?.iter().map(line).collect::<sqlx::Result<_>>()?;
        change.commit().await?;
        let late = late.into_iter().map(|line| line.id).collect();
        Ok(Ok(Corrected { lines, late }))
    }

    /// The one from before stays until the new one is there.
    pub async fn order_summary(
        &self,
        recording: &RecordingId,
        asked_by: &AccountId,
        today: Today,
    ) -> sqlx::Result<Result<(), NotNow>> {
        let Some(service) = today.summary else {
            return Ok(Err(NO_SERVICE));
        };
        again(|| async {
            let mut change = self.0.begin().await?;
            let (main, next) = found(&mut change, recording).await?;
            let Some(main) = main.filter(|main| main.readable) else {
                return Ok(Err(NOTHING_TO_READ));
            };
            if next.is_some_and(|next| next.is_being_made) {
                return Ok(Err(IS_BEING_MADE));
            }
            let has_lines = "select exists (select from transcript_lines where transcript_id = $1)";
            let has_lines = sqlx::query_scalar(has_lines).bind(&main.id);
            if !has_lines.fetch_one(&mut *change).await? {
                return Ok(Err(NotNow("there is no line in the transcript")));
            }
            let ordered = sqlx::query(
                "insert into summaries (transcript_id, asked, service, asked_by) values ($1, $2, $3, $4)
                 on conflict (transcript_id) do update
                 set state = 'waiting', failure = null, again_at = null, tries = 0,
                     asked = excluded.asked, service = excluded.service, asked_by = excluded.asked_by
                 where summaries.state <> 'waiting'",
            )
            .bind(&main.id)
            .bind(new_id())
            .bind(service.id)
            .bind(&asked_by.0)
            .execute(&mut *change)
            .await?;
            if ordered.rows_affected() == 0 {
                return Ok(Err(IS_BEING_MADE));
            }
            change.commit().await?;
            Ok(Ok(()))
        })
        .await
    }

    /// Ends the one that is being made, or throws away that it has failed. The one from before stays.
    pub async fn stop_summary(&self, recording: &RecordingId) -> sqlx::Result<()> {
        let mut change = self.0.begin().await?;
        if let (Some(main), _) = found(&mut change, recording).await? {
            end_summary(&mut change, &main.id).await?;
        }
        change.commit().await
    }

    pub async fn delete_summary(&self, recording: &RecordingId) -> sqlx::Result<()> {
        let mut change = self.0.begin().await?;
        if let (Some(main), _) = found(&mut change, recording).await? {
            let delete = sqlx::query("delete from summaries where transcript_id = $1");
            delete.bind(&main.id).execute(&mut *change).await?;
        }
        change.commit().await
    }
}

/// Nobody waits for a new one any more.
async fn end_summary(change: &mut PgConnection, transcript: &str) -> sqlx::Result<()> {
    for end in [
        "delete from summaries where transcript_id = $1 and content is null",
        "update summaries set state = 'done', failure = null, again_at = null where transcript_id = $1",
    ] {
        sqlx::query(end)
            .bind(transcript)
            .execute(&mut *change)
            .await?;
    }
    Ok(())
}

// What the worker does for a transcript.
impl Store {
    /// The oldest one that is not done, besides those that are being made and what else their hosts have.
    pub async fn next_transcript(&self, busy: &Busy) -> sqlx::Result<Option<TranscriptJob>> {
        let row = sqlx::query(
            "select transcripts.id, recording_id, owner_id, speech, transcripts.terms, asked_by,
                    readable or replaces is not null as can_be_read,
                    exists (select from transcript_speakers where transcript_id = transcripts.id) as is_planned
             from transcripts
             join recordings on recordings.id = recording_id
             join rooms on rooms.id = room_id
             where state in ('waiting', 'working') and transcripts.id <> all ($1)
                 and (owner_id is null or owner_id <> all ($2))
             order by asked_at, transcripts.id limit 1",
        );
        let row = row.bind(&busy.transcripts).bind(&busy.hosts);
        let row = row.fetch_optional(&self.0).await?;
        let job = |row: PgRow| {
            let asked_by: Option<String> = row.try_get("asked_by")?;
            let host: Option<String> = row.try_get("owner_id")?;
            Ok(TranscriptJob {
                id: row.try_get("id")?,
                recording: RecordingId(row.try_get("recording_id")?),
                host: host.map(AccountId),
                speech: row.try_get("speech")?,
                terms: json(&row, "terms")?.unwrap_or_default(),
                asked_by: asked_by.map(AccountId),
                is_planned: row.try_get("is_planned")?,
                can_be_read: row.try_get("can_be_read")?,
            })
        };
        row.map(job).transpose()
    }

    /// Whose file could not be read when this transcript was planned, and is to be tried again.
    pub async fn unread(&self, id: &str) -> sqlx::Result<Vec<Person>> {
        let people: Vec<(String, String, String)> = sqlx::query_as(
            "select participant_id, display_name, file
             from transcript_parcels join transcript_speakers using (transcript_id, participant_id)
             where transcript_id = $1 and state = 'open' and length_ms = 0 order by number",
        )
        .bind(id)
        .fetch_all(&self.0)
        .await?;
        let person = |(id, display_name, file)| Person {
            participant_id: ParticipantId(id),
            display_name,
            file,
        };
        Ok(people.into_iter().map(person).collect())
    }

    /// Writes down who speaks and all parcels, and that it is `working`. `whole` is the whole recording, for whoever has
    /// a file that cannot be read. False if nobody waits for it any more.
    pub async fn plan_transcript(
        &self,
        id: &str,
        voices: &[Voice],
        whole: Piece,
    ) -> sqlx::Result<bool> {
        let mut change = self.0.begin().await?;
        let is_wanted =
            "select from transcripts where id = $1 and state in ('waiting', 'working') for update";
        let is_wanted = sqlx::query(is_wanted).bind(id);
        if is_wanted.fetch_optional(&mut *change).await?.is_none() {
            return Ok(false);
        }
        let unreadable = [Parcel {
            pieces: vec![whole],
            length_ms: 0,
        }];
        let mut asked_ms = 0;
        for Voice { person, parcels } in voices {
            sqlx::query(
                "insert into transcript_speakers (transcript_id, participant_id, display_name, file)
                 values ($1, $2, $3, $4) on conflict do nothing",
            )
            .bind(id)
            .bind(&person.participant_id.0)
            .bind(&person.display_name)
            .bind(&person.file)
            .execute(&mut *change)
            .await?;
            // The one over the whole recording, from the last time.
            let before = "delete from transcript_parcels
                where transcript_id = $1 and participant_id = $2 and state = 'open' and length_ms = 0";
            let before = sqlx::query(before).bind(id).bind(&person.participant_id.0);
            before.execute(&mut *change).await?;
            let (parcels, state) = match parcels {
                Some(parcels) => (&parcels[..], "open"),
                None => (&unreadable[..], "unreadable"),
            };
            for parcel in parcels {
                asked_ms += i64::from(parcel.length_ms);
                sqlx::query(
                    "insert into transcript_parcels (transcript_id, number, participant_id, pieces, length_ms, state)
                     select $1, coalesce(max(number), 0) + 1, $2, $3, $4, $5
                     from transcript_parcels where transcript_id = $1",
                )
                .bind(id)
                .bind(&person.participant_id.0)
                .bind(Json(&parcel.pieces))
                .bind(parcel.length_ms as i32)
                .bind(state)
                .execute(&mut *change)
                .await?;
            }
        }
        let working =
            "update transcripts set state = 'working', asked_ms = asked_ms + $2 where id = $1";
        let working = sqlx::query(working).bind(id).bind(asked_ms);
        working.execute(&mut *change).await?;
        change.commit().await?;
        Ok(true)
    }

    /// False once somebody has stopped or deleted it, also if it was ordered again since.
    pub async fn is_being_made(&self, id: &str) -> sqlx::Result<bool> {
        let query = "select exists (select from transcripts where id = $1 and state = 'working')";
        let query = sqlx::query_scalar(query).bind(id);
        query.fetch_one(&self.0).await
    }

    /// First those that the service has refused less often. A few that it never takes would otherwise keep all others from
    /// being tried again.
    pub async fn open_parcels(&self, id: &str) -> sqlx::Result<Vec<OpenParcel>> {
        let parcels: Vec<(i32, String, Json<Vec<Piece>>, i32)> = sqlx::query_as(
            "select number, file, pieces, length_ms
             from transcript_parcels join transcript_speakers using (transcript_id, participant_id)
             where transcript_id = $1 and state = 'open' order by refusals, number",
        )
        .bind(id)
        .fetch_all(&self.0)
        .await?;
        let parcel = |(number, file, Json(pieces), length_ms)| OpenParcel {
            number,
            file,
            pieces,
            length_ms: length_ms as u32,
        };
        Ok(parcels.into_iter().map(parcel).collect())
    }

    /// In one transaction: the parcel is `written` and its lines are there. False if nobody waits for them any more.
    pub async fn write_parcel(&self, id: &str, number: i32, lines: &[Line]) -> sqlx::Result<bool> {
        let mut change = self.0.begin().await?;
        let next = "select next_line from transcripts where id = $1 for update";
        let next = sqlx::query_scalar(next).bind(id);
        let next: Option<i32> = next.fetch_optional(&mut *change).await?;
        let speaker = "update transcript_parcels set state = 'written'
            where transcript_id = $1 and number = $2 and state = 'open' returning participant_id";
        let speaker = sqlx::query_scalar(speaker).bind(id).bind(number);
        let speaker: Option<String> = speaker.fetch_optional(&mut *change).await?;
        let (Some(next), Some(speaker)) = (next, speaker) else {
            return Ok(false);
        };
        if !lines.is_empty() {
            let ids: Vec<i32> = (next..).take(lines.len()).collect();
            let starts: Vec<i64> = lines.iter().map(|line| line.start_ms as i64).collect();
            let ends: Vec<i64> = lines.iter().map(|line| line.end_ms as i64).collect();
            let texts: Vec<&str> = lines.iter().map(|line| &*line.text).collect();
            sqlx::query(
                "insert into transcript_lines (transcript_id, participant_id, id, start_ms, end_ms, text)
                 select $1, $2, * from unnest($3::integer[], $4::bigint[], $5::bigint[], $6::text[])",
            )
            .bind(id)
            .bind(speaker)
            .bind(ids)
            .bind(starts)
            .bind(ends)
            .bind(texts)
            .execute(&mut *change)
            .await?;
            let count = "update transcripts
                set next_line = next_line + $2, lines = lines + $2, revision = revision + 1 where id = $1";
            let count = sqlx::query(count).bind(id).bind(lines.len() as i32);
            count.execute(&mut *change).await?;
        }
        change.commit().await?;
        Ok(true)
    }

    pub async fn lose_parcel(&self, id: &str, number: i32, how: Lost) -> sqlx::Result<()> {
        let (state, refusals) = match how {
            Lost::Refused => ("refused", 1),
            Lost::Unreadable => ("unreadable", 0),
        };
        let lose = "update transcript_parcels set state = $3, refusals = refusals + $4
            where transcript_id = $1 and number = $2 and state = 'open'";
        let lose = sqlx::query(lose).bind(id).bind(number);
        let lose = lose.bind(state).bind(refusals);
        lose.execute(&self.0).await?;
        Ok(())
    }

    pub async fn tally(&self, id: &str) -> sqlx::Result<Tally> {
        let (parcels, written, refused, unreadable, length_ms) = sqlx::query_as(
            "select count(*), count(*) filter (where state = 'written'), count(*) filter (where state = 'refused'),
                    count(*) filter (where state = 'unreadable'), coalesce(sum(length_ms), 0)::bigint
             from transcript_parcels where transcript_id = $1",
        )
        .bind(id)
        .fetch_one(&self.0)
        .await?;
        Ok(Tally {
            parcels,
            written,
            refused,
            unreadable,
            length_ms,
        })
    }

    /// Once no parcel is open any more: `done` and `readable`. In the same transaction the one that it replaces goes,
    /// and the row of the summary is made if one was ordered and there is a line. But not if `what_it_lacks` finds
    /// something.
    pub async fn complete_transcript(&self, id: &str) -> sqlx::Result<Completed> {
        again(|| async {
            let mut change = self.0.begin().await?;
            // First the one that is read, then this one.
            let old = "select old.id, old.lines from transcripts as old join transcripts as new on new.replaces = old.id
                where new.id = $1 for update of old";
            let old = sqlx::query_as(old).bind(id);
            let old: Option<(String, i32)> = old.fetch_optional(&mut *change).await?;
            let ready = "select summary, lines from transcripts where id = $1 and state = 'working' and not exists (
                select from transcript_parcels where transcript_id = $1 and state = 'open') for update";
            let ready = sqlx::query_as(ready).bind(id);
            let ready: Option<(Option<String>, i32)> = ready.fetch_optional(&mut *change).await?;
            let Some((summary, lines)) = ready else {
                return Ok(Completed::Unwanted);
            };
            if let Some((old, old_lines)) = old {
                let is_wordless = lines == 0 && old_lines > 0;
                if let Some(reason) = what_it_lacks(&mut change, id, &old, is_wordless).await? {
                    change.commit().await?;
                    return Ok(Completed::Worse(reason));
                }
                let delete = sqlx::query("delete from transcripts where id = $1");
                delete.bind(old).execute(&mut *change).await?;
            }
            // Without the wish. Otherwise missing parts that come later would order another one.
            let done = "update transcripts set state = 'done', readable = true, summary = null where id = $1";
            sqlx::query(done).bind(id).execute(&mut *change).await?;
            if let Some(service) = summary {
                sqlx::query(
                    "insert into summaries (transcript_id, asked, service, asked_by)
                     select id, $2, $3, asked_by from transcripts
                     where id = $1 and exists (select from transcript_lines where transcript_id = $1)
                     on conflict do nothing",
                )
                .bind(id)
                .bind(new_id())
                .bind(service)
                .execute(&mut *change)
                .await?;
            }
            change.commit().await?;
            Ok(Completed::Readable)
        })
        .await
    }

    /// What is written stays. With `TextFailure::DailyLimit` it is noted when the next day begins.
    pub async fn fail_transcript(&self, id: &str, reason: TextFailure) -> sqlx::Result<()> {
        let fail = concat!(
            "update transcripts set state = 'failed', failure = $2, again_at = ",
            tomorrow!(),
            " where id = $1 and state in ('waiting', 'working')"
        );
        let fail = sqlx::query(fail).bind(id).bind(to_text(&reason));
        fail.execute(&self.0).await?;
        Ok(())
    }
}

/// Why the `new` one must not take the place of the `old` one: a part is missing that is there in the old one, or there is
/// no word in it although the old one has some. The corrections and the summary would go with the old one, and nobody
/// could bring them back. What was answered without a word is open again then, so that it can be tried again.
async fn what_it_lacks(
    change: &mut PgConnection,
    new: &str,
    old: &str,
    is_wordless: bool,
) -> sqlx::Result<Option<TextFailure>> {
    // A hole that the old one has too is no reason. Some parts no service takes.
    let holes = sqlx::query_as(
        "select count(*) filter (where state = 'refused'), count(*) filter (where state = 'unreadable')
         from transcript_parcels as hole where transcript_id = $1 and state <> 'written' and not exists (
             select from transcript_parcels as known
             where known.transcript_id = $2 and known.state <> 'written'
                 and known.participant_id = hole.participant_id
                 and (known.pieces->0->>0)::bigint <= (hole.pieces->0->>0)::bigint
                 and (known.pieces->-1->>1)::bigint >= (hole.pieces->-1->>1)::bigint)",
    );
    let holes = holes.bind(new).bind(old).fetch_one(&mut *change);
    let (refused, unreadable): (i64, i64) = holes.await?;
    if refused > 0 {
        return Ok(Some(TextFailure::ServiceUnavailable));
    }
    if unreadable > 0 {
        return Ok(Some(TextFailure::FilesMissing));
    }
    if !is_wordless {
        return Ok(None);
    }
    let again = "update transcript_parcels set state = 'open' where transcript_id = $1 and state = 'written'";
    let again = sqlx::query(again).bind(new).execute(&mut *change).await?;
    Ok(Some(match again.rows_affected() {
        // Nobody speaks in the files any more, so they are not those of the old one.
        0 => TextFailure::FilesMissing,
        _ => TextFailure::ServiceUnavailable,
    }))
}

// What the worker does for a summary.
impl Store {
    /// The one that is waiting for the oldest transcript, besides those that are being made and what else their hosts
    /// have.
    pub async fn next_summary(&self, busy: &Busy) -> sqlx::Result<Option<SummaryJob>> {
        let row = sqlx::query(
            "select transcript_id, recording_id, owner_id, asked, service, summaries.asked_by
             from summaries
             join transcripts on transcripts.id = transcript_id
             join recordings on recordings.id = recording_id
             join rooms on rooms.id = room_id
             where summaries.state = 'waiting' and transcript_id <> all ($1)
                 and (owner_id is null or owner_id <> all ($2))
             order by asked_at, transcript_id limit 1",
        );
        let row = row.bind(&busy.transcripts).bind(&busy.hosts);
        let row = row.fetch_optional(&self.0).await?;
        let job = |row: PgRow| {
            let asked_by: Option<String> = row.try_get("asked_by")?;
            let host: Option<String> = row.try_get("owner_id")?;
            Ok(SummaryJob {
                transcript: row.try_get("transcript_id")?,
                recording: RecordingId(row.try_get("recording_id")?),
                host: host.map(AccountId),
                asked: row.try_get("asked")?,
                service: row.try_get("service")?,
                asked_by: asked_by.map(AccountId),
            })
        };
        row.map(job).transpose()
    }

    /// False once somebody has stopped or deleted it, also if another one was ordered since.
    pub async fn is_awaited(&self, job: &SummaryJob) -> sqlx::Result<bool> {
        let query = "select exists (
            select from summaries where transcript_id = $1 and asked = $2 and state = 'waiting')";
        let query = sqlx::query_scalar(query)
            .bind(&job.transcript)
            .bind(&job.asked);
        query.fetch_one(&self.0).await
    }

    /// What the model gets, and the `revision` of the lines, read in one transaction. None if nobody waits for it any more.
    /// That is so too if all lines are gone in the meantime.
    pub async fn talk_to_summarize(&self, job: &SummaryJob) -> sqlx::Result<Option<(Talk, i32)>> {
        let mut read = self.0.begin().await?;
        // Nobody changes a line as long as the row of the transcript is locked.
        let row = sqlx::query(
            "select title, ended_at - started_at as length_ms, transcripts.terms, transcripts.revision
             from summaries join transcripts on transcripts.id = transcript_id
             join recordings on recordings.id = recording_id join rooms on rooms.id = room_id
             where transcript_id = $1 and asked = $2 and summaries.state = 'waiting' for update of transcripts",
        );
        let row = row.bind(&job.transcript).bind(&job.asked);
        let Some(row) = row.fetch_optional(&mut *read).await? else {
            return Ok(None);
        };
        let lines: Vec<(String, i64, String)> = sqlx::query_as(
            "select display_name, start_ms, text
             from transcript_lines join transcript_speakers using (transcript_id, participant_id)
             where transcript_id = $1 order by start_ms, id",
        )
        .bind(&job.transcript)
        .fetch_all(&mut *read)
        .await?;
        if lines.is_empty() {
            end_summary(&mut read, &job.transcript).await?;
            read.commit().await?;
            return Ok(None);
        }
        let line = |(name, start_ms, text): (_, i64, _)| (name, start_ms as u64, text);
        let talk = Talk {
            title: on_one_line(row.try_get("title")?),
            length_ms: row.try_get::<i64, _>("length_ms")?.max(0) as u64,
            terms: json(&row, "terms")?.unwrap_or_default(),
            lines: lines.into_iter().map(line).collect(),
        };
        let revision = row.try_get("revision")?;
        read.commit().await?;
        Ok(Some((talk, revision)))
    }

    /// Before each request for this summary, over restarts too.
    pub async fn count_request(&self, job: &SummaryJob) -> sqlx::Result<Request> {
        let counted = sqlx::query(
            "update summaries set tries = tries + 1
             where transcript_id = $1 and asked = $2 and state = 'waiting' and tries < $3",
        );
        let counted = counted
            .bind(&job.transcript)
            .bind(&job.asked)
            .bind(REQUESTS);
        Ok(match counted.execute(&self.0).await?.rows_affected() {
            0 if self.is_awaited(job).await? => Request::UsedUp,
            0 => Request::Unwanted,
            _ => Request::Counted,
        })
    }

    /// False if nobody waits for it any more.
    pub async fn write_summary(
        &self,
        job: &SummaryJob,
        summary: &Summary,
        revision: i32,
        model: &str,
    ) -> sqlx::Result<bool> {
        let UnixMillis(made_at) = summary.made_at;
        let written = sqlx::query(
            "update summaries
             set state = 'done', content = $3, revision = $4, model = $5, made_at = to_timestamp($6::bigint / 1000.0)
             where transcript_id = $1 and asked = $2 and state = 'waiting'",
        )
        .bind(&job.transcript)
        .bind(&job.asked)
        .bind(Json(summary))
        .bind(revision)
        .bind(model)
        .bind(made_at as i64)
        .execute(&self.0)
        .await?;
        Ok(written.rows_affected() > 0)
    }

    /// The one from before stays. `again_at` as in `fail_transcript`.
    pub async fn fail_summary(&self, job: &SummaryJob, reason: TextFailure) -> sqlx::Result<()> {
        let fail = concat!(
            "update summaries set state = 'failed', failure = $2, again_at = ",
            tomorrow!(),
            " where transcript_id = $1 and asked = $3 and state = 'waiting'"
        );
        let fail = sqlx::query(fail)
            .bind(&job.transcript)
            .bind(to_text(&reason))
            .bind(&job.asked);
        fail.execute(&self.0).await?;
        Ok(())
    }
}

// What the services were sent in a day (UTC), and what they still keep.
impl Store {
    /// Before each try, in one statement, so that two at the same moment do not both take what is left. None if it does
    /// not fit into the limit of today, and then nothing is counted.
    pub async fn count_speech(&self, length_ms: u32, limit_ms: u64) -> sqlx::Result<Option<Day>> {
        let count = "insert into service_use as today (day, speech_ms)
            select (now() at time zone 'utc')::date, $1 where $1 <= $2
            on conflict (day) do update set speech_ms = today.speech_ms + $1 where today.speech_ms + $1 <= $2
            returning day::text";
        self.count(count, length_ms.into(), limit_ms).await
    }

    /// For a try that the service has not worked on.
    pub async fn give_speech_back(&self, day: &Day, length_ms: u32) -> sqlx::Result<()> {
        let give =
            "update service_use set speech_ms = greatest(speech_ms - $2, 0) where day = $1::date";
        let give = sqlx::query(give).bind(&day.0).bind(i64::from(length_ms));
        give.execute(&self.0).await?;
        Ok(())
    }

    /// The same for the units of a summary, before it is sent.
    pub async fn reserve_units(&self, units: u64, limit: u64) -> sqlx::Result<Option<Day>> {
        let count = "insert into service_use as today (day, summary_units)
            select (now() at time zone 'utc')::date, $1 where $1 <= $2
            on conflict (day) do update set summary_units = today.summary_units + $1
            where today.summary_units + $1 <= $2
            returning day::text";
        self.count(count, units, limit).await
    }

    async fn count(
        &self,
        count: &'static str,
        amount: u64,
        limit: u64,
    ) -> sqlx::Result<Option<Day>> {
        // What is too much for the column is too much for every limit.
        let bigint = |number| i64::try_from(number).unwrap_or(i64::MAX);
        let count = sqlx::query_scalar(count)
            .bind(bigint(amount))
            .bind(bigint(limit));
        Ok(count.fetch_optional(&self.0).await?.map(Day))
    }

    /// Once the service has said how many it were.
    pub async fn correct_units(&self, day: &Day, reserved: u64, billed: u64) -> sqlx::Result<()> {
        let correct = "update service_use set summary_units = greatest(summary_units - $2 + $3, 0)
            where day = $1::date";
        let correct = sqlx::query(correct)
            .bind(&day.0)
            .bind(reserved as i64)
            .bind(billed as i64);
        correct.execute(&self.0).await?;
        Ok(())
    }

    /// Before anything else is done with an answer: the service still keeps something of it. Only this key of this owner
    /// can delete it, that of an account or, with None, that of the whole server.
    pub async fn note_leftover(
        &self,
        service: &str,
        id: &str,
        owner: Option<&AccountId>,
        made_with: KeyMark,
    ) -> sqlx::Result<()> {
        let note = "insert into service_leftovers (service, id, account_id, made_with) values ($1, $2, $3, $4)
            on conflict do nothing";
        let note = sqlx::query(note).bind(service).bind(id);
        note.bind(owner.map(|account| &account.0))
            .bind(made_with)
            .execute(&self.0)
            .await?;
        Ok(())
    }

    /// With whose keys something was made that a service still keeps.
    pub async fn owners_of_leftovers(&self) -> sqlx::Result<Vec<Option<AccountId>>> {
        let query = "select distinct account_id from service_leftovers";
        let owners: Vec<Option<String>> = sqlx::query_scalar(query).fetch_all(&self.0).await?;
        Ok(owners.into_iter().map(|id| id.map(AccountId)).collect())
    }

    /// What this service still keeps of that although we have it, each with the mark of the key that it was made with.
    /// Each time in another order, so that a few that it never deletes do not keep it from the others.
    pub async fn leftovers(
        &self,
        service: &str,
        owner: Option<&AccountId>,
    ) -> sqlx::Result<Vec<(String, Option<Vec<u8>>)>> {
        let query = "select id, made_with from service_leftovers
            where service = $1 and account_id is not distinct from $2 order by random()";
        let query = sqlx::query_as(query).bind(service);
        query
            .bind(owner.map(|account| &account.0))
            .fetch_all(&self.0)
            .await
    }

    pub async fn leftover_is_gone(&self, service: &str, id: &str) -> sqlx::Result<()> {
        let gone = "delete from service_leftovers where service = $1 and id = $2";
        let gone = sqlx::query(gone).bind(service).bind(id);
        gone.execute(&self.0).await?;
        Ok(())
    }

    /// Removes those that are older than 30 days, and says how many there were.
    pub async fn give_leftovers_up(&self) -> sqlx::Result<u64> {
        let old = "delete from service_leftovers where since <= now() - interval '30 days'";
        Ok(sqlx::query(old).execute(&self.0).await?.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever prints one of these while looking for a mistake prints it into a log.
    #[test]
    fn nothing_shows_a_name_or_a_term() {
        let said = ["参加者A", "定例"].map(str::to_owned);
        let id = || RecordingId("r1".into());
        let order = TranscriptOrder {
            room: &RoomId("a".into()),
            recording: &id(),
            typed: &said,
            summary: true,
            replace: false,
            asked_by: &AccountId("b".into()),
            today: Today::default(),
        };
        assert_eq!(format!("{order:?}"), "TranscriptOrder(r1, 2 terms)");
        let job = TranscriptJob {
            id: "t1".into(),
            recording: id(),
            host: None,
            speech: "elevenlabs".into(),
            terms: said.to_vec(),
            asked_by: None,
            is_planned: false,
            can_be_read: false,
        };
        assert_eq!(format!("{job:?}"), "TranscriptJob(t1, 2 terms)");
        let file = "participant-1.wav".to_owned();
        let person = Person::new(ParticipantId("p1".into()), &said[0], file);
        assert_eq!(format!("{person:?}"), "Person(p1, participant-1.wav)");
        let voice = Voice {
            person,
            parcels: None,
        };
        let voice = format!("{voice:?}");
        assert!(said.iter().all(|said| !voice.contains(said)), "{voice}");
    }
}
