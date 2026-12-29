//! The HTTP routes about transcripts and summaries. Who may use which one is written down in crates/protocol/src/lib.rs.
//!
//! The order in which a request is looked at is the same everywhere: who asks, whether the recording is one of this room
//! and over, what the body says, how often this account has ordered something, and only then what is there.

use std::sync::Arc;
use std::time::Instant;

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use clowdermeet_protocol::unseen::on_one_line;
use clowdermeet_protocol::{
    AccountId, Correction, CorrectionRequest, ErrorCode, MAX_CORRECTIONS, MAX_LINE_LENGTH,
    MakeTranscriptRequest, RecordingId, RecordingTexts, RoomId, TextOrder, TranscriptState,
    clean_terms,
};
use serde::Deserialize;

use crate::App;
use crate::http::{Credentials, Failure, Path, body};
use crate::media::{require_control, require_file_of, require_recordings};
use crate::store::TextView;
use crate::store::transcripts::{NotNow, TranscriptOrder};
use crate::transcripts::{Today, file};

pub fn routes() -> Router<Arc<App>> {
    let transcript = "/api/rooms/{room_id}/recordings/{recording_id}/transcript";
    let summary = "/api/rooms/{room_id}/recordings/{recording_id}/summary";
    Router::new()
        .route(
            transcript,
            get(read_transcript)
                .post(make_transcript)
                .delete(delete_transcript),
        )
        .route(&format!("{transcript}/retry"), post(retry_transcript))
        .route(&format!("{transcript}/making"), delete(stop_transcript))
        .route(&format!("{transcript}/lines"), put(correct_lines))
        .route(summary, post(make_summary).delete(delete_summary))
        .route(&format!("{summary}/making"), delete(stop_summary))
        .route(
            "/api/recordings/{recording_id}/transcript.txt",
            get(save_transcript),
        )
}

impl From<NotNow> for Failure {
    fn from(NotNow(why): NotNow) -> Self {
        Self::new(ErrorCode::Conflict, why)
    }
}

const NO_RECORDING: &str = "no such recording";
const NOT_TODAYS: NotNow = NotNow("the services are not those any more that were shown");

/// Together with everything in which there is something that was said. A copy in the browser would outlive the
/// permission.
const NO_COPY: (header::HeaderName, &str) = (header::CACHE_CONTROL, "private, no-store");

/// The recording that the address is about, for the host and the co-hosts.
async fn controlled(
    app: &App,
    who: &Credentials,
    (room, recording): (String, String),
) -> Result<(RoomId, RecordingId), Failure> {
    let room = RoomId(room);
    require_control(app, who, &room).await?;
    let recording = RecordingId(recording);
    let found = app.store.recording(&recording, TextView::default()).await?;
    // One that is still running, or that belongs to another room, is not there.
    match found.filter(|found| found.room_id == room) {
        Some(_) => Ok((room, recording)),
        None => Err(Failure::new(ErrorCode::NotFound, NO_RECORDING)),
    }
}

/// Tells the worker that something was ordered, stopped or deleted, and answers with what there is now. The worker asks
/// the database, so this comes after the change.
async fn ordered(
    app: &App,
    recording: &RecordingId,
    today: Today,
) -> Result<(StatusCode, Json<RecordingTexts>), Failure> {
    app.worker.look();
    // Only the host and the co-hosts can order something.
    let for_hosts = TextView {
        today,
        controls: true,
    };
    let found = app.store.recording(recording, for_hosts).await?;
    let found = found.ok_or_else(|| Failure::new(ErrorCode::NotFound, NO_RECORDING))?;
    Ok((StatusCode::ACCEPTED, Json(found.summary.texts)))
}

/// Before anything that costs money, whatever comes of it. Whoever may order something has a login.
async fn count_order(app: &App, who: &Credentials) -> Result<AccountId, Failure> {
    let login = who.login.as_ref().ok_or_else(Failure::no_session)?;
    let account = app.store.account(login).await?;
    let (account, _) = account.ok_or_else(Failure::no_session)?;
    app.limits.order_text(&account.id, Instant::now())?;
    Ok(account.id)
}

type InAddress = Path<(String, String)>;
type Body<T> = Result<Json<T>, JsonRejection>;

async fn read_transcript(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path((room, recording)): InAddress,
) -> Result<Response, Failure> {
    let room = RoomId(room);
    let (view, chosen) = require_recordings(&app, &who, &room).await?;
    let recording = RecordingId(recording);
    let found = app.store.transcript(&room, &recording, view).await?;
    let mut transcript = found.ok_or_else(|| Failure::new(ErrorCode::NotFound, NO_RECORDING))?;
    transcript.text_services = chosen.offered();
    Ok(([NO_COPY], Json(transcript)).into_response())
}

async fn make_transcript(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(address): InAddress,
    request: Body<MakeTranscriptRequest>,
) -> Result<(StatusCode, Json<RecordingTexts>), Failure> {
    let (room, recording) = controlled(&app, &who, address).await?;
    let request = body(request)?;
    let terms = clean_terms(&request.terms);
    let terms = terms.map_err(|problem| Failure::invalid(problem.to_string()))?;
    let account = count_order(&app, &who).await?;
    let chosen = app.sources.of_room(&room).await?;
    if !chosen.are_shown(&request.shown, request.summary) {
        return Err(NOT_TODAYS.into());
    }
    let today = chosen.today();
    if request.summary && today.summary.is_none() {
        return Err(NotNow("no summaries are made here").into());
    }
    let order = TranscriptOrder {
        room: &room,
        recording: &recording,
        typed: &terms,
        summary: request.summary,
        replace: request.replace,
        asked_by: &account,
        today,
    };
    app.store.order_transcript(order).await??;
    ordered(&app, &recording, today).await
}

async fn retry_transcript(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(address): InAddress,
    request: Body<TextOrder>,
) -> Result<(StatusCode, Json<RecordingTexts>), Failure> {
    let (room, recording) = controlled(&app, &who, address).await?;
    let TextOrder { shown } = body(request)?;
    let account = count_order(&app, &who).await?;
    let chosen = app.sources.of_room(&room).await?;
    // The lines may go to the summary service afterwards, so that one counts too.
    if !chosen.are_shown(&shown, true) {
        return Err(NOT_TODAYS.into());
    }
    let today = chosen.today();
    let retried = app.store.retry_transcript(&recording, &account, today);
    retried.await??;
    ordered(&app, &recording, today).await
}

async fn stop_transcript(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(address): InAddress,
) -> Result<StatusCode, Failure> {
    let (_, recording) = controlled(&app, &who, address).await?;
    app.store.stop_transcript(&recording).await?;
    app.worker.look();
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_transcript(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(address): InAddress,
) -> Result<StatusCode, Failure> {
    let (_, recording) = controlled(&app, &who, address).await?;
    app.store.delete_transcript(&recording).await?;
    app.worker.look();
    Ok(StatusCode::NO_CONTENT)
}

async fn correct_lines(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(address): InAddress,
    request: Body<CorrectionRequest>,
) -> Result<Response, Failure> {
    let (_, recording) = controlled(&app, &who, address).await?;
    let CorrectionRequest { lines } = body(request)?;
    if !(1..=MAX_CORRECTIONS).contains(&lines.len()) {
        let refused = format!("lines needs 1 to {MAX_CORRECTIONS} of them");
        return Err(Failure::invalid(refused));
    }
    let mut ids: Vec<_> = lines.iter().map(|line| line.id).collect();
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(Failure::invalid("a line is there twice"));
    }
    if (lines.iter()).any(|line| line.text.trim().chars().count() > MAX_LINE_LENGTH) {
        let refused = format!("a line has {MAX_LINE_LENGTH} letters at most");
        return Err(Failure::invalid(refused));
    }
    let lines: Vec<Correction> = lines
        .into_iter()
        .map(|line| Correction {
            // One of which nothing can be seen is an empty one.
            text: on_one_line(&line.text),
            ..line
        })
        .collect();
    let corrected = app.store.correct_lines(&recording, &lines).await??;
    Ok(([NO_COPY], Json(corrected)).into_response())
}

async fn make_summary(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(address): InAddress,
    request: Body<TextOrder>,
) -> Result<(StatusCode, Json<RecordingTexts>), Failure> {
    let (room, recording) = controlled(&app, &who, address).await?;
    let TextOrder { shown } = body(request)?;
    let account = count_order(&app, &who).await?;
    let chosen = app.sources.of_room(&room).await?;
    if !chosen.are_shown(&shown, true) {
        return Err(NOT_TODAYS.into());
    }
    let today = chosen.today();
    let ordering = app.store.order_summary(&recording, &account, today);
    ordering.await??;
    ordered(&app, &recording, today).await
}

async fn stop_summary(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(address): InAddress,
) -> Result<StatusCode, Failure> {
    let (_, recording) = controlled(&app, &who, address).await?;
    app.store.stop_summary(&recording).await?;
    app.worker.look();
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_summary(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(address): InAddress,
) -> Result<StatusCode, Failure> {
    let (_, recording) = controlled(&app, &who, address).await?;
    app.store.delete_summary(&recording).await?;
    app.worker.look();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Clock {
    /// How many minutes the clock of whoever saves the file is ahead of UTC.
    #[serde(default)]
    utc_offset: i32,
}

/// From the last place on earth where a day begins to the first one.
const UTC_OFFSETS: std::ops::RangeInclusive<i32> = -840..=840;

async fn save_transcript(
    State(app): State<Arc<App>>,
    mut who: Credentials,
    Path(recording): Path<String>,
    headers: HeaderMap,
    clock: Result<Query<Clock>, QueryRejection>,
) -> Result<Response, Failure> {
    let recording = RecordingId(recording);
    let file = require_file_of(&app, &mut who, &headers, &recording, NO_RECORDING);
    let (recorded, view) = file.await?;
    let Query(Clock { utc_offset }) = clock.map_err(|error| Failure::invalid(error.body_text()))?;
    if !UTC_OFFSETS.contains(&utc_offset) {
        return Err(Failure::invalid("utc_offset is -840 to 840"));
    }
    let found = app.store.transcript(&recorded.room_id, &recording, view);
    let can_be_read = |state| matches!(state, TranscriptState::Complete { .. });
    let found = found.await?;
    let transcript = found
        .filter(|found| can_be_read(found.recording.texts.transcript))
        .ok_or_else(|| Failure::new(ErrorCode::NotFound, "there is no transcript to save"))?;
    let name = file::name_of(transcript.recording.started_at, utc_offset);
    let headers = [NO_COPY, (header::CONTENT_TYPE, "text/plain; charset=utf-8")];
    // The name is made of numbers.
    let as_file = [(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{name}\""),
    )];
    let text = file::text_of(&transcript, utc_offset);
    Ok((headers, as_file, text).into_response())
}
