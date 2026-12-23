use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Body of every response with a 4xx or 5xx status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct ApiError {
    pub code: ErrorCode,
    /// For people reading logs. Clients decide on `code`.
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum ErrorCode {
    /// 400
    InvalidRequest,
    /// 401: the session token is missing or unknown.
    Unauthorized,
    /// 403: the session is valid but its role or room does not allow this.
    Forbidden,
    /// 404: also the answer to an unknown invite.
    NotFound,
    /// 409: not possible in the current state, such as starting while the last recording stops.
    Conflict,
    /// 500
    Internal,
    /// 503: the media server or the recorder does not answer.
    Unavailable,
}
