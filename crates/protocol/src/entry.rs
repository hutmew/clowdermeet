//! Guests who ask to come in, and the answers they get.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{EntryRequestId, RequestToken, UnixMillis};

/// `POST /api/invites/{invite}/requests`: asks to come in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct EntryRequestForm {
    pub display_name: String,
}

/// The answer to `POST /api/invites/{invite}/requests`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct EntryRequestCreated {
    pub request: RequestToken,
}

/// `POST /api/invites/{invite}/requests/check`, which is also the sign that somebody still waits, and
/// `POST /api/invites/{invite}/requests/withdraw`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct EntryRequestProof {
    pub request: RequestToken,
}

/// The answer to `POST /api/invites/{invite}/requests/check`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum EntryAnswer {
    Waiting,
    /// Joining works now, with the same request.
    LetIn {
        /// `RecordingState::is_active`, so that a person knows before joining.
        recording_active: bool,
    },
    Refused,
    /// Guests cannot come in any more.
    Closed,
    /// Nobody has answered in time, or it was let in and not used, or taken back.
    Ended,
}

/// `GET /api/rooms/{room_id}/requests`: who waits, the first one first. Also the answer to
/// `POST /api/rooms/{room_id}/requests/answer`, as it is then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct EntryRequestList {
    pub requests: Vec<EntryRequest>,
}

/// A request as the host and the co-hosts see it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct EntryRequest {
    pub id: EntryRequestId,
    /// Typed by whoever asks. Proves nothing.
    pub display_name: String,
    /// Name of the account, if they are logged in.
    pub account_name: Option<String>,
    pub asked_at: UnixMillis,
}

/// `POST /api/rooms/{room_id}/requests/answer`: one answer for all of these. Those that nobody waits for any
/// more are skipped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct EntryDecision {
    pub requests: Vec<EntryRequestId>,
    /// `false` refuses them.
    pub let_in: bool,
}
