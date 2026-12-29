use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    InvitedId, LivekitToken, ParticipantId, Person, RecordingState, RequestToken, RoomId,
    SessionToken, TextServices, UnixMillis,
};

/// How many people a meeting can have on its list, co-hosts among them.
pub const MAX_INVITED: usize = 100;
/// How many of the invited people can have the mark `co_host`.
pub const MAX_CO_HOSTS: usize = 10;

/// Follows from the login alone. Without one that has a place in the meeting, everybody is a guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum Role {
    /// The account that made the meeting.
    Host,
    /// An invited account with the mark `co_host`.
    CoHost,
    /// An invited account without the mark. In the call it can do what a guest can.
    Invited,
    /// Everybody else, also somebody with an account.
    Guest,
}

impl Role {
    /// Start, upgrade and stop, and everything that makes, changes or removes a transcript or a summary.
    pub fn can_control_recording(self) -> bool {
        match self {
            Self::Host | Self::CoHost => true,
            Self::Invited | Self::Guest => false,
        }
    }

    /// See the list and have the files, the transcripts and the summaries.
    pub fn can_see_recordings(self, access: RecordingAccess) -> bool {
        match self {
            Self::Host | Self::CoHost => true,
            Self::Invited | Self::Guest => access == RecordingAccess::Everyone,
        }
    }

    /// Answer requests to come in, change guest entry and replace the link.
    pub fn can_manage_entry(self) -> bool {
        match self {
            Self::Host | Self::CoHost => true,
            Self::Invited | Self::Guest => false,
        }
    }

    /// Take somebody whose role is `other` out of the call.
    pub fn can_remove(self, other: Self) -> bool {
        match self {
            Self::Host => other != Self::Host,
            Self::CoHost => other == Self::Guest,
            Self::Invited | Self::Guest => false,
        }
    }

    /// The host alone, not the co-hosts. This also decides who changes the invited people.
    pub fn can_change_recording_access(self) -> bool {
        self == Self::Host
    }
}

/// How somebody comes in who is neither the host nor invited, with an account or without. Changing it touches
/// nobody who is in the call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum GuestEntry {
    /// Whoever has the link comes in.
    Open,
    /// They ask, and the host or a co-host lets them in.
    #[default]
    Ask,
    /// They can neither come in nor ask.
    Closed,
}

/// `PUT /api/rooms/{room_id}/guest-entry`. Everybody in the call finds it in `RoomMetadata` from then on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct GuestEntrySetting {
    pub guest_entry: GuestEntry,
}

/// Who may see and download the recordings of a room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum RecordingAccess {
    /// The host and the co-hosts.
    #[default]
    Hosts,
    /// The invited people too, and everybody who has come in as a guest.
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
    /// Can be missing in a room that is older than this field. It counts as `ask` then.
    #[serde(default)]
    pub guest_entry: GuestEntry,
    /// Where the audio and what is said may go once something is recorded. Clients tell everybody, from the state
    /// `starting` on. Null if no transcripts are made for this meeting, and missing in a room that is older than this
    /// field. It can change during the call.
    #[serde(default)]
    pub text_services: Option<TextServices>,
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
/// can set them, and it changes them during the call when the role changes. The recorders in the room have
/// none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct ParticipantAttributes {
    pub role: Role,
}

/// `POST /api/rooms`. The answer is the `Meeting`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct CreateRoomRequest {
    pub title: String,
    pub invited: Vec<InvitedAddress>,
    pub guest_entry: GuestEntry,
    pub recording_access: RecordingAccess,
}

/// Whoever has this address, or will prove it later. Also the body of `POST /api/rooms/{room_id}/invited`, which
/// puts somebody on the list. An address that is there already keeps its mark, which [`InvitedSetting`] changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct InvitedAddress {
    pub email: String,
    pub co_host: bool,
}

/// `PUT /api/rooms/{room_id}/invited/{invited_id}`: changes the mark of somebody on the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct InvitedSetting {
    pub co_host: bool,
}

/// A meeting as its host and the invited people see it. The answer to `GET /api/rooms/{room_id}` and to most
/// changes of a meeting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Meeting {
    pub room_id: RoomId,
    pub title: String,
    /// The one link, for everybody: `{WEB_ORIGIN}/join/{invite}`.
    pub url: String,
    pub created_at: UnixMillis,
    /// When somebody last came in. At first the same as `created_at`.
    pub last_used_at: UnixMillis,
    /// Of whoever asks, never `guest`.
    pub role: Role,
    pub host: Person,
    pub recording_access: RecordingAccess,
    /// In the call now, to within a few seconds.
    pub people_inside: u32,
    /// Whether its recordings get texts with what is set now, or some have texts from before.
    #[serde(default)]
    pub texts: bool,
    /// Null for somebody who is only invited.
    pub control: Option<MeetingControl>,
}

/// What only the host and the co-hosts know about a meeting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct MeetingControl {
    pub guest_entry: GuestEntry,
    pub invited: Vec<InvitedPerson>,
    /// Null while the meeting has its first link.
    pub link_replaced: Option<LinkReplaced>,
    /// How many requests to come in wait now.
    pub waiting: u32,
}

/// An entry in the list of invited people.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct InvitedPerson {
    pub id: InvitedId,
    /// As people write it, with a Japanese domain in its letters. Only for the host, co-hosts get null. For the host it
    /// is null too, once somebody else has the address: this entry still means the person who had it before.
    pub email: Option<String>,
    /// Null until they have come into a meeting of this host. With an address that the host has not used for them
    /// before, null until they come again. Whoever asks always finds their own.
    pub display_name: Option<String>,
    pub co_host: bool,
}

/// Who replaced the link last, and when. Whoever has sent the old one around has to know.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct LinkReplaced {
    pub by: Person,
    pub at: UnixMillis,
}

/// `GET /api/rooms?count=20`: the last used first. `count` is 20 if it is not given, and 500 at most.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct MeetingList {
    pub meetings: Vec<Meeting>,
    /// There are others behind them.
    pub more: bool,
}

/// `POST /api/rooms/{room_id}/removals`: takes somebody out of the call. An invited person also leaves the
/// list, with all their devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RemovalRequest {
    pub participant_id: ParticipantId,
    /// Sets guest entry in the same step. Null leaves it.
    pub guest_entry: Option<GuestEntry>,
}

/// `GET /api/invites/{invite}`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct InviteInfo {
    pub room_title: String,
    /// The one that joining would give now, with the login that was sent along.
    pub role: Role,
    /// What it takes to come in for whoever asks now. Always `open` for the host and for invited people.
    pub entry: GuestEntry,
    /// `RecordingState::is_active`, so that a person knows before joining. Null as long as `entry` is not
    /// `open`, which does not mean that nothing is recorded.
    pub recording_active: Option<bool>,
    /// Name of the account, if a login that works was sent along.
    pub logged_in_as: Option<String>,
    /// As in `RoomMetadata`, for whoever is about to come in while something is recorded.
    pub text_services: Option<TextServices>,
}

/// `POST /api/invites/{invite}/join`: comes in as somebody new.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct JoinRequest {
    pub display_name: String,
    /// Of somebody who was let in. Then the name of the request counts and not the one here.
    pub request: Option<RequestToken>,
    /// Whether this client shows people to whom their audio and what they say may go, before joining and in the call.
    /// One from before does not, and does not say it.
    #[serde(default)]
    pub names_services: bool,
}

/// `POST /api/rooms/{room_id}/rejoin`. The body can be missing, and counts as `false` then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RejoinRequest {
    /// As in `JoinRequest`.
    #[serde(default)]
    pub names_services: bool,
}

/// Also the answer to `POST /api/rooms/{room_id}/rejoin`, with which somebody comes back as the same
/// participant after a reload or a lost connection. Name and session stay, the role is worked out again from
/// the login that is sent along, and a recording goes on in the same audio file. Whoever connects with the
/// new `livekit_token` ends a connection that this participant still has. So somebody who has logged in during
/// a call asks for this too, and goes on with the connection they have.
///
/// A session ends 24 hours after coming in, and nothing renews it. A guest who was away for more than 10
/// minutes needs guest entry again.
///
/// Keep the session token where a reload finds it but no other tab does, such as `sessionStorage`. Two
/// tabs with one session would throw each other out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct JoinResponse {
    pub room_id: RoomId,
    pub room_title: String,
    pub participant_id: ParticipantId,
    /// The one at this moment. Later changes arrive as the participant's own `ParticipantAttributes`.
    pub role: Role,
    /// Name of the account, if a login that works was sent along.
    pub logged_in_as: Option<String>,
    pub session_token: SessionToken,
    pub livekit_url: String,
    pub livekit_token: LivekitToken,
    pub recording: RecordingState,
    pub recording_access: RecordingAccess,
    pub guest_entry: GuestEntry,
}
