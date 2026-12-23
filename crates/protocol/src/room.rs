use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{InviteToken, LivekitToken, ParticipantId, RecordingState, RoomId, SessionToken};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum Role {
    Host,
    CoHost,
    Guest,
}

impl Role {
    /// Start, upgrade and stop.
    pub fn can_control_recording(self) -> bool {
        match self {
            Self::Host | Self::CoHost => true,
            Self::Guest => false,
        }
    }

    /// See the list and have the files.
    pub fn can_see_recordings(self, access: RecordingAccess) -> bool {
        match self {
            Self::Host | Self::CoHost => true,
            Self::Guest => access == RecordingAccess::Everyone,
        }
    }

    /// The host alone, not the co-hosts.
    pub fn can_change_recording_access(self) -> bool {
        self == Self::Host
    }
}

/// Who may see and download the recordings of a room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum RecordingAccess {
    /// The host and the co-hosts.
    #[default]
    Hosts,
    /// All participants.
    Everyone,
}

/// `PUT /api/rooms/{room_id}/recording-access`, and the answer to it. The server obeys it from then on,
/// and everybody in the call finds it in `RoomMetadata`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RecordingAccessSetting {
    pub recording_access: RecordingAccess,
}

/// The server writes this as JSON into the media room's metadata, where every client reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RoomMetadata {
    pub recording: RecordingState,
    pub recording_access: RecordingAccess,
}

impl RoomMetadata {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("strings, numbers and unit variants always serialize")
    }

    /// A room whose metadata was never set has an empty string there.
    pub fn from_json(metadata: &str) -> serde_json::Result<Self> {
        if metadata.is_empty() {
            return Ok(Self::default());
        }
        serde_json::from_str(metadata)
    }
}

/// The attributes of a participant in the media room, where every client reads them. Only the server
/// can set them. The recorders in the room have none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct ParticipantAttributes {
    pub role: Role,
}

/// `POST /api/rooms`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct CreateRoomRequest {
    pub title: String,
    pub host_name: String,
    pub co_host_names: Vec<String>,
    pub recording_access: RecordingAccess,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct CreateRoomResponse {
    pub room_id: RoomId,
    pub invites: RoomInvites,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RoomInvites {
    pub host: NamedInvite,
    /// In the order of `co_host_names`.
    pub co_hosts: Vec<NamedInvite>,
    /// Shared by all guests.
    pub guest: Invite,
}

/// Also the answer to `POST /api/rooms/{room_id}/guest-invites`, which makes one more link for guests. The
/// server cannot repeat the first one, because it does not keep the tokens. All of them work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Invite {
    pub token: InviteToken,
    /// The page to open or share: `{WEB_ORIGIN}/join/{token}`.
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct NamedInvite {
    pub name: String,
    pub token: InviteToken,
    /// Same form as in `Invite`.
    pub url: String,
}

/// `GET /api/invites/{invite}`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct InviteInfo {
    pub room_title: String,
    pub role: Role,
    /// `RecordingState::is_active`, so that a person knows before joining.
    pub recording_active: bool,
}

/// `POST /api/invites/{invite}/join`: comes in as somebody new.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct JoinRequest {
    pub display_name: String,
}

/// Also the answer to `POST /api/rooms/{room_id}/rejoin`, with which somebody comes back as the same
/// participant after a reload or a lost connection. Name, role and session stay, the session is good for
/// its whole time again, and a recording goes on in the same audio file. Should this participant still be
/// connected, that connection ends.
///
/// Keep the session token where a reload finds it but no other tab does, such as `sessionStorage`. Two
/// tabs with one session would throw each other out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct JoinResponse {
    pub room_id: RoomId,
    pub room_title: String,
    pub participant_id: ParticipantId,
    pub role: Role,
    pub session_token: SessionToken,
    pub livekit_url: String,
    pub livekit_token: LivekitToken,
    pub recording: RecordingState,
    pub recording_access: RecordingAccess,
}
