use clowdermeet_protocol::{RecordingId, RecordingSummary, RoomId, UnixMillis};
use sqlx::types::Json;

use super::{Store, from_text, to_text};

/// A recording that has been stopped.
#[derive(Clone, Debug)]
pub struct Recorded {
    pub room_id: RoomId,
    pub summary: RecordingSummary,
}

type Row = (
    String,
    String,
    String,
    i64,
    i64,
    bool,
    Json<Vec<clowdermeet_protocol::RecordingFile>>,
);

fn recorded(row: Row) -> sqlx::Result<Recorded> {
    let (room, id, video, started_at, ended_at, interrupted, Json(files)) = row;
    Ok(Recorded {
        room_id: RoomId(room),
        summary: RecordingSummary {
            id: RecordingId(id),
            video: from_text(video)?,
            started_at: UnixMillis(started_at as u64),
            ended_at: UnixMillis(ended_at as u64),
            interrupted,
            files,
        },
    })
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
    /// Remembers a recording that has just begun, for a server that starts again after a crash.
    pub async fn begin_recording(
        &self,
        room: &RoomId,
        id: &RecordingId,
        started_at: UnixMillis,
    ) -> sqlx::Result<()> {
        sqlx::query("insert into recordings (id, room_id, started_at) values ($1, $2, $3)")
            .bind(&id.0)
            .bind(&room.0)
            .bind(started_at.0 as i64)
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

    /// Adds the recording to the list of its room. Called again when its video is there.
    pub async fn save_recording(
        &self,
        room: &RoomId,
        summary: &RecordingSummary,
    ) -> sqlx::Result<()> {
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
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn recording(&self, id: &RecordingId) -> sqlx::Result<Option<Recorded>> {
        let row = sqlx::query_as(
            "select room_id, id, video, started_at, ended_at, interrupted, files
             from recordings where id = $1 and ended_at is not null",
        )
        .bind(&id.0)
        .fetch_optional(&self.0)
        .await?;
        row.map(recorded).transpose()
    }

    /// Oldest first.
    pub async fn recordings_of(&self, room: &RoomId) -> sqlx::Result<Vec<RecordingSummary>> {
        let rows = sqlx::query_as(
            "select room_id, id, video, started_at, ended_at, interrupted, files
             from recordings where room_id = $1 and ended_at is not null order by started_at",
        )
        .bind(&room.0)
        .fetch_all(&self.0)
        .await?;
        rows.into_iter()
            .map(|row| Ok(recorded(row)?.summary))
            .collect()
    }
}
