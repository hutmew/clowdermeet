//! The HTTP routes about recordings.

use std::io;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Body;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use clowdermeet_protocol::{
    ErrorCode, LivekitToken, RecordingClock, RecordingId, RecordingList, RecordingState, RoomId,
    SessionToken, StartRecordingRequest,
};
use futures_util::StreamExt;
use tower_http::services::ServeFile;

use super::control::ControlError;
use crate::http::{Failure, bearer, body, require_control, require_room};
use crate::store::{Member, to_text};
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

fn require_recordings(member: &Member, room: &RoomId) -> Result<(), Failure> {
    require_room(member, room)?;
    if !member.role.can_see_recordings(member.room.recording_access) {
        return Err(Failure::new(
            ErrorCode::Forbidden,
            "the host has not opened the recordings to guests",
        ));
    }
    Ok(())
}

async fn start_recording(
    State(app): State<Arc<App>>,
    member: Member,
    Path(room_id): Path<String>,
    request: Result<Json<StartRecordingRequest>, JsonRejection>,
) -> Result<Json<RecordingState>, Failure> {
    let room_id = RoomId(room_id);
    require_control(&member, &room_id)?;
    let mode = body(request)?.mode;
    Ok(Json(app.control.record(&room_id, mode).await?))
}

async fn stop_recording(
    State(app): State<Arc<App>>,
    member: Member,
    Path(room_id): Path<String>,
) -> Result<Json<RecordingState>, Failure> {
    let room_id = RoomId(room_id);
    require_control(&member, &room_id)?;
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
    member: Member,
    Path(room_id): Path<String>,
) -> Result<Json<RecordingList>, Failure> {
    let room_id = RoomId(room_id);
    require_recordings(&member, &room_id)?;
    let recordings = app.store.recordings_of(&room_id).await?;
    Ok(Json(RecordingList { recordings }))
}

/// Leaves the session with the browser, for the requests that its players and downloads make on their own.
/// One for each room and role, so that a host who tries the guest link in another tab stays the host.
pub fn file_cookie(member: &Member, config: &Config) -> HeaderValue {
    let https = config.web_origin.starts_with("https://");
    let cookie = format!(
        "{}{}={}; Path=/api/recordings; Max-Age={}; HttpOnly; SameSite=Strict{}",
        cookie_prefix(&member.room.id),
        to_text(&member.role),
        member.session.0,
        config.session_ttl.as_secs(),
        if https { "; Secure" } else { "" },
    );
    HeaderValue::from_str(&cookie).expect("ids, roles and tokens are plain letters and digits")
}

fn cookie_prefix(room: &RoomId) -> String {
    format!("clowdermeet-{room}-")
}

/// Those that may be meant for this room.
fn sessions(headers: &HeaderMap, room: &RoomId) -> Vec<SessionToken> {
    if let Some(session) = bearer(headers) {
        return vec![session];
    }
    let prefix = cookie_prefix(room);
    let cookies = headers.get_all(header::COOKIE).iter();
    cookies
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split("; "))
        .filter(|cookie| cookie.starts_with(&prefix))
        .filter_map(|cookie| cookie.split_once('='))
        .map(|(_, token)| SessionToken(token.to_owned()))
        .collect()
}

/// Serves only names that are in the recording's own list, so no path comes from the request.
async fn recording_file(
    State(app): State<Arc<App>>,
    Path((id, name)): Path<(String, String)>,
    request: Request,
) -> Result<Response, Failure> {
    let missing = || Failure::new(ErrorCode::NotFound, "no such file");
    let recording = app.store.recording(&RecordingId(id)).await?;
    let recording = recording.ok_or_else(missing)?;
    let room = recording.room_id;
    let mut members = Vec::new();
    for session in sessions(request.headers(), &room) {
        members.extend(app.store.member(session).await?);
    }
    let first = members.first().ok_or_else(Failure::no_session)?;
    let allowed = |member: &&Member| require_recordings(member, &room).is_ok();
    let member = members.iter().find(allowed).unwrap_or(first);
    require_recordings(member, &room)?;

    let summary = recording.summary;
    let file = summary
        .files
        .iter()
        .find(|file| file.name == name)
        .ok_or_else(missing)?;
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
    let session = member.session.clone();
    Ok(response.map(|file| while_allowed(app, session, room, Body::new(file))))
}

/// Breaks off soon after the permission is gone. A player can read a whole show through one request.
fn while_allowed(app: Arc<App>, session: SessionToken, room: RoomId, file: Body) -> Body {
    let mut checked = Instant::now();
    Body::from_stream(file.into_data_stream().then(move |chunk| {
        let due = checked.elapsed() >= app.config.timing.file_check;
        if due {
            checked = Instant::now();
        }
        let check = due.then(|| (app.clone(), session.clone(), room.clone()));
        async move {
            if let Some((app, session, room)) = check {
                let member = app.store.member(session).await.map_err(io::Error::other)?;
                if !member.is_some_and(|member| require_recordings(&member, &room).is_ok()) {
                    return Err(io::Error::from(io::ErrorKind::PermissionDenied));
                }
            }
            chunk.map_err(io::Error::other)
        }
    }))
}
