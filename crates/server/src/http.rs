//! What the routes of both parts of the server need.

use std::sync::Arc;

use axum::Json;
use axum::extract::FromRequestParts;
use axum::extract::rejection::JsonRejection;
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use clowdermeet_protocol::{ApiError, ErrorCode, RoomId, SessionToken};

use crate::App;
use crate::store::Member;

pub struct Failure(ApiError);

impl Failure {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self(ApiError {
            code,
            message: message.into(),
        })
    }

    pub fn internal(error: impl std::fmt::Display) -> Self {
        tracing::error!(%error, "request failed");
        Self::new(ErrorCode::Internal, "something went wrong on the server")
    }

    pub fn no_session() -> Self {
        Self::new(ErrorCode::Unauthorized, "join the room first")
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let status = match self.0.code {
            ErrorCode::InvalidRequest => StatusCode::BAD_REQUEST,
            ErrorCode::Unauthorized => StatusCode::UNAUTHORIZED,
            ErrorCode::Forbidden => StatusCode::FORBIDDEN,
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::Conflict => StatusCode::CONFLICT,
            ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        };
        (status, Json(self.0)).into_response()
    }
}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        if is_away(&error) {
            tracing::error!(%error, "cannot reach the database");
            return Self::new(ErrorCode::Unavailable, "the database does not answer");
        }
        Self::internal(error)
    }
}

/// Whether the database is gone, restarting or out of room, as opposed to a mistake of ours.
fn is_away(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::PoolTimedOut | sqlx::Error::Io(_) => true,
        // PostgreSQL's classes for lost connections, lacking resources and being stopped. A connection
        // that it ends for a restart says so this way.
        sqlx::Error::Database(error) => error.code().is_some_and(|code| {
            ["08", "53", "57"]
                .iter()
                .any(|class| code.starts_with(class))
        }),
        _ => false,
    }
}

pub fn bearer(headers: &HeaderMap) -> Option<SessionToken> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    Some(SessionToken(value.strip_prefix("Bearer ")?.to_owned()))
}

/// Whoever sends a session token that is known and has not expired.
impl FromRequestParts<Arc<App>> for Member {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Failure> {
        let session = bearer(&parts.headers).ok_or_else(Failure::no_session)?;
        let member = app.store.member(session).await?;
        member.ok_or_else(Failure::no_session)
    }
}

pub fn require_room(member: &Member, room: &RoomId) -> Result<(), Failure> {
    if member.room.id != *room {
        return Err(Failure::new(ErrorCode::Forbidden, "not your room"));
    }
    Ok(())
}

/// The host or a co-host.
pub fn require_control(member: &Member, room: &RoomId) -> Result<(), Failure> {
    require_room(member, room)?;
    if !member.role.can_control_recording() {
        return Err(Failure::new(
            ErrorCode::Forbidden,
            "only for the host and co-hosts",
        ));
    }
    Ok(())
}

pub fn body<T>(json: Result<Json<T>, JsonRejection>) -> Result<T, Failure> {
    json.map(|Json(value)| value)
        .map_err(|error| Failure::new(ErrorCode::InvalidRequest, error.body_text()))
}
