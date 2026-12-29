use clowdermeet_protocol::{RecordingFileKind, RecordingId, RecordingSummary, RoomId, UnixMillis};
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{PgConnection, Row};

use super::texts::{TextView, texts, texts_columns, texts_tables};
use super::{Store, to_text, word};
use crate::transcripts::{Service, Today};

/// A recording that has been stopped.
#[derive(Clone, Debug)]
pub struct Recorded {
    pub room_id: RoomId,
    pub summary: RecordingSummary,
}

/// The rows that `recorded` reads. The rest of the query follows.
macro_rules! select_recorded {
    ($rest:literal) => {
        concat!(
            "select room_id, recordings.id, video, started_at, ended_at, interrupted, files, ",
            texts_columns!(),
            " from recordings",
            texts_tables!(),
            $rest
        )
    };
}

fn recorded(row: &PgRow, view: TextView) -> sqlx::Result<Recorded> {
    let millis = |column| Ok::<_, sqlx::Error>(UnixMillis(row.try_get::<i64, _>(column)? as u64));
    let Json(files) = row.try_get("files")?;
    Ok(Recorded {
        room_id: RoomId(row.try_get("room_id")?),
        summary: RecordingSummary {
            id: RecordingId(row.try_get("id")?),
            video: word(row, "video")?,
            started_at: millis("started_at")?,
            ended_at: millis("ended_at")?,
            interrupted: row.try_get("interrupted")?,
            files,
            texts: texts(row, view)?,
        },
    })
}

/// None also if it is not over yet. For whoever is in a transaction already.
pub(super) async fn recording_in(
    connection: &mut PgConnection,
    id: &RecordingId,
    view: TextView,
) -> sqlx::Result<Option<Recorded>> {
    let row = sqlx::query(select_recorded!(
        " where recordings.id = $1 and ended_at is not null"
    ));
    let row = row.bind(&id.0).fetch_optional(connection).await?;
    row.map(|row| recorded(&row, view)).transpose()
}

/// A recording that was running or whose video was being finished when the server ended.
#[derive(Clone, Debug)]
pub struct Unfinished {
    pub id: RecordingId,
    pub room_id: RoomId,
    pub started_at: UnixMillis,
    /// None if it was running.
    pub ended_at: Option<UnixMillis>,
    pub interrupted: bool,
    /// The ids and files of its video jobs.
    pub video_jobs: Vec<(String, String)>,
}

impl Store {
    /// Remembers a recording that has just begun, for a server that starts again after a crash. `told` are the
    /// services that stand in the metadata of the room since the recording was announced there.
    pub async fn begin_recording(
        &self,
        room: &RoomId,
        id: &RecordingId,
        started_at: UnixMillis,
        told: Today,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "insert into recordings (id, room_id, started_at, told_speech, told_summary)
             values ($1, $2, $3, $4, $5)",
        )
        .bind(&id.0)
        .bind(&room.0)
        .bind(started_at.0 as i64)
        .bind(told.speech.and_then(Service::named))
        .bind(told.summary.and_then(Service::named))
        .execute(&self.0)
        .await?;
        Ok(())
    }

    /// Takes out of the recording that runs in this room what is not in `told`. Nothing is added.
    pub async fn was_told_only(&self, room: &RoomId, told: Today) -> sqlx::Result<()> {
        sqlx::query(
            "update recordings
             set told_speech = case when told_speech = $2 then told_speech end,
                 told_summary = case when told_summary = $3 then told_summary end
             where room_id = $1 and ended_at is null",
        )
        .bind(&room.0)
        .bind(told.speech.and_then(Service::named))
        .bind(told.summary.and_then(Service::named))
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn add_video_job(
        &self,
        recording: &RecordingId,
        job: &str,
        file: &str,
    ) -> sqlx::Result<()> {
        sqlx::query("insert into video_jobs (id, recording_id, file) values ($1, $2, $3)")
            .bind(job)
            .bind(&recording.0)
            .bind(file)
            .execute(&self.0)
            .await?;
        Ok(())
    }

    pub async fn unfinished_recordings(&self) -> sqlx::Result<Vec<Unfinished>> {
        let rows: Vec<(String, String, i64, Option<i64>, bool)> = sqlx::query_as(
            "select id, room_id, started_at, ended_at, interrupted
             from recordings where ended_at is null or video = 'finishing' order by started_at",
        )
        .fetch_all(&self.0)
        .await?;
        let mut unfinished = Vec::new();
        for (id, room, started_at, ended_at, interrupted) in rows {
            let video_jobs = sqlx::query_as(
                "select id, file from video_jobs where recording_id = $1 order by file",
            )
            .bind(&id)
            .fetch_all(&self.0)
            .await?;
            unfinished.push(Unfinished {
                id: RecordingId(id),
                room_id: RoomId(room),
                started_at: UnixMillis(started_at as u64),
                ended_at: ended_at.map(|at| UnixMillis(at as u64)),
                interrupted,
                video_jobs,
            });
        }
        Ok(unfinished)
    }

    /// The files of the video jobs of every recording that was not over at that time.
    pub async fn videos_since(
        &self,
        time: UnixMillis,
    ) -> sqlx::Result<Vec<(RecordingId, Vec<String>)>> {
        let rows: Vec<(String, Vec<String>)> = sqlx::query_as(
            "select id, array(select file from video_jobs where recording_id = recordings.id)
             from recordings where ended_at is null or video = 'finishing' or ended_at > $1",
        )
        .bind(time.0 as i64)
        .fetch_all(&self.0)
        .await?;
        let named = |(id, files)| (RecordingId(id), files);
        Ok(rows.into_iter().map(named).collect())
    }

    /// Adds the recording to the list of its room. Called again when its video is there. `summary.texts` is not looked
    /// at.
    ///
    /// The first time is when it is over, and then it is written down whether everybody whose voice is in it was told
    /// about the services. Later nobody could find that out, because `remove_expired` removes the participants.
    pub async fn save_recording(
        &self,
        room: &RoomId,
        summary: &RecordingSummary,
    ) -> sqlx::Result<()> {
        let mut change = self.0.begin().await?;
        let was_over: Option<bool> = sqlx::query_scalar(
            "select ended_at is not null from recordings where id = $1 for update",
        )
        .bind(&summary.id.0)
        .fetch_optional(&mut *change)
        .await?;
        sqlx::query(
            "insert into recordings (id, room_id, video, started_at, ended_at, interrupted, files)
             values ($1, $2, $3, $4, $5, $6, $7)
             on conflict (id) do update
             set video = excluded.video, ended_at = excluded.ended_at,
                 interrupted = excluded.interrupted, files = excluded.files
             -- One that arrives late does not undo a finished one.
             where recordings.ended_at is null or excluded.video <> 'finishing'",
        )
        .bind(&summary.id.0)
        .bind(&room.0)
        .bind(to_text(&summary.video))
        .bind(summary.started_at.0 as i64)
        .bind(summary.ended_at.0 as i64)
        .bind(summary.interrupted)
        .bind(Json(&summary.files))
        .execute(&mut *change)
        .await?;
        if was_over != Some(true) {
            let voices = summary.files.iter().filter_map(|file| match &file.kind {
                RecordingFileKind::ParticipantAudio { participant_id, .. } => {
                    Some(&*participant_id.0)
                }
                _ => None,
            });
            let voices: Vec<&str> = voices.collect();
            // Also if nobody knows whose voices there are.
            sqlx::query(
                "update recordings set told_speech = null, told_summary = null
                 where id = $1 and (cardinality($2::text[]) = 0 or exists (
                     select from unnest($2::text[]) as voice (id)
                     left join participants on participants.id = voice.id
                     where not coalesce(names_services, false)))",
            )
            .bind(&summary.id.0)
            .bind(voices)
            .execute(&mut *change)
            .await?;
        }
        change.commit().await
    }

    /// None also if it is not over yet.
    pub async fn recording(
        &self,
        id: &RecordingId,
        view: TextView,
    ) -> sqlx::Result<Option<Recorded>> {
        recording_in(&mut *self.0.acquire().await?, id, view).await
    }

    /// Oldest first.
    pub async fn recordings_of(
        &self,
        room: &RoomId,
        view: TextView,
    ) -> sqlx::Result<Vec<RecordingSummary>> {
        let rows = sqlx::query(select_recorded!(
            " where room_id = $1 and ended_at is not null order by started_at"
        ));
        let rows = rows.bind(&room.0).fetch_all(&self.0).await?;
        let summary = |row: &PgRow| Ok(recorded(row, view)?.summary);
        rows.iter().map(summary).collect()
    }
}
