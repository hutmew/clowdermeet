//! The HTTP routes about recordings.

use std::io;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Body;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use clowdermeet_protocol::{
    ErrorCode, LivekitToken, RecordingClock, RecordingId, RecordingList, RecordingState, Role,
    RoomId, SessionToken, StartRecordingRequest,
};
use futures_util::StreamExt;
use tower_http::services::ServeFile;

use super::control::ControlError;
use crate::http::{Credentials, Failure, Path, bearer, body, cookie, require};
use crate::store::{Member, Recorded, TextView};
use crate::transcripts::Chosen;
use crate::{App, Config};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(
            "/api/rooms/{room_id}/recording",
            put(start_recording).delete(stop_recording),
        )
        .route("/api/rooms/{room_id}/recordings", get(list_recordings))
        .route("/api/recordings/{id}/files/{name}", get(recording_file))
        .route("/api/egress/clock", post(recording_clock))
}

impl From<ControlError> for Failure {
    fn from(error: ControlError) -> Self {
        let code = match error {
            ControlError::Conflict(_) => ErrorCode::Conflict,
            ControlError::Unavailable(_) => ErrorCode::Unavailable,
            ControlError::Internal => ErrorCode::Internal,
        };
        Self::new(code, error.to_string())
    }
}

/// The host or a co-host.
pub async fn require_control(app: &App, who: &Credentials, room: &RoomId) -> Result<(), Failure> {
    let may = |role: Role, _| role.can_control_recording();
    require(app, who, room, may, "only for the host and co-hosts").await?;
    Ok(())
}

/// What whoever sees the recordings of the room may hear about their texts, and what makes them there now.
pub async fn require_recordings(
    app: &App,
    who: &Credentials,
    room: &RoomId,
) -> Result<(TextView, Chosen), Failure> {
    let otherwise = "the host has not opened the recordings to guests";
    let role = require(app, who, room, Role::can_see_recordings, otherwise).await?;
    let chosen = app.sources.of_room(room).await?;
    let view = TextView {
        today: chosen.today(),
        controls: role.can_control_recording(),
    };
    Ok((view, chosen))
}

async fn start_recording(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(room_id): Path<String>,
    request: Result<Json<StartRecordingRequest>, JsonRejection>,
) -> Result<Json<RecordingState>, Failure> {
    let room_id = RoomId(room_id);
    require_control(&app, &who, &room_id).await?;
    let mode = body(request)?.mode;
    Ok(Json(app.control.record(&room_id, mode).await?))
}

async fn stop_recording(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(room_id): Path<String>,
) -> Result<Json<RecordingState>, Failure> {
    let room_id = RoomId(room_id);
    require_control(&app, &who, &room_id).await?;
    Ok(Json(app.control.stop(&room_id).await?))
}

async fn recording_clock(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<Json<RecordingClock>, Failure> {
    let refused = || {
        Failure::new(
            ErrorCode::Unauthorized,
            "only for the page that Egress records",
        )
    };
    let token = bearer(&headers).ok_or_else(refused)?;
    let (room, job) = app
        .media
        .video_job(&LivekitToken(token.0))
        .ok_or_else(refused)?;
    let clock = app.control.clock(&room, job);
    let clock = clock.ok_or_else(|| Failure::new(ErrorCode::NotFound, "nothing is recorded"))?;
    Ok(Json(clock))
}

async fn list_recordings(
    State(app): State<Arc<App>>,
    who: Credentials,
    Path(room_id): Path<String>,
) -> Result<Json<RecordingList>, Failure> {
    let room_id = RoomId(room_id);
    let (view, chosen) = require_recordings(&app, &who, &room_id).await?;
    let recordings = app.store.recordings_of(&room_id, view).await?;
    Ok(Json(RecordingList {
        recordings,
        text_services: chosen.offered(),
    }))
}

/// Leaves the session with the browser, for the requests that its players and downloads make on their own. A
/// login is there with its own cookie anyway, so this is for guests.
pub fn file_cookie(member: &Member, config: &Config) -> HeaderValue {
    let cookie = format!(
        "{}={}; Path=/api/recordings; Max-Age={}; HttpOnly; SameSite=Strict{}",
        file_cookie_name(&member.room.id),
        member.session.0,
        config.session_ttl.as_secs(),
        if config.has_https() { "; Secure" } else { "" },
    );
    HeaderValue::from_str(&cookie).expect("ids and tokens are plain letters and digits")
}

fn file_cookie_name(room: &RoomId) -> String {
    format!("clowdermeet-files-{room}")
}

/// For whatever is saved from a recording: its room, once whoever asks may see it. Their session can come with the
/// cookie for files.
pub async fn require_file_of(
    app: &App,
    who: &mut Credentials,
    headers: &HeaderMap,
    recording: &RecordingId,
    missing: &'static str,
) -> Result<(Recorded, TextView), Failure> {
    let missing = || Failure::new(ErrorCode::NotFound, missing);
    // Nothing of its texts is told before it is known who asks.
    let recording = app.store.recording(recording, TextView::default()).await?;
    let recording = recording.ok_or_else(missing)?;
    let session = who.session.take();
    let in_cookie = || cookie(headers, &file_cookie_name(&recording.room_id)).map(SessionToken);
    who.session = session.or_else(in_cookie);
    let (view, _) = require_recordings(app, who, &recording.room_id).await?;
    Ok((recording, view))
}

/// Serves only names that are in the recording's own list, so no path comes from the request.
async fn recording_file(
    State(app): State<Arc<App>>,
    mut who: Credentials,
    Path((id, name)): Path<(String, String)>,
    request: Request,
) -> Result<Response, Failure> {
    const MISSING: &str = "no such file";
    let id = RecordingId(id);
    let found = require_file_of(&app, &mut who, request.headers(), &id, MISSING).await?;
    let (
        Recorded {
            room_id: room,
            summary,
        },
        _,
    ) = found;
    let file = summary.files.iter().find(|file| file.name == name);
    let file = file.ok_or_else(|| Failure::new(ErrorCode::NotFound, MISSING))?;
    let path = app
        .config
        .recordings_dir
        .join(&summary.id.0)
        .join(&file.name);
    let mut response = ServeFile::new(path)
        .try_call(request)
        .await
        .map_err(Failure::internal)?;
    // A copy in the browser would outlive the permission.
    let no_copy = HeaderValue::from_static("private, no-store");
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, no_copy);
    Ok(response.map(|file| while_allowed(app, who, room, Body::new(file))))
}

/// Breaks off soon after the permission is gone. A player can read a whole show through one request.
fn while_allowed(app: Arc<App>, who: Credentials, room: RoomId, file: Body) -> Body {
    let mut checked = Instant::now();
    Body::from_stream(file.into_data_stream().then(move |chunk| {
        let due = checked.elapsed() >= app.config.timing.file_check;
        if due {
            checked = Instant::now();
        }
        let check = due.then(|| (app.clone(), who.clone(), room.clone()));
        async move {
            if let Some((app, who, room)) = check
                && require_recordings(&app, &who, &room).await.is_err()
            {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            chunk.map_err(io::Error::other)
        }
    }))
}
