//! Types shared by the server, the recorder, the desktop app and the web client.
//!
//! Rust is the source. `cargo run -p clowdermeet-protocol --bin generate-ts` writes the TypeScript
//! version to `apps/web/src/generated/protocol.ts`.
//!
//! # Routes
//!
//! Every address begins with `/api`. A session is what joining gives: its `SessionToken` is sent as
//! `Authorization: Bearer`. It is good for one room and has the role of the invite. Whoever is not
//! allowed gets an `ApiError`: 401 without a session that works, 403 with one that is not enough.
//!
//! | Route | Who may use it | Request | Answer |
//! |---|---|---|---|
//! | `POST /rooms` | everybody who reaches the server | [`CreateRoomRequest`] | [`CreateRoomResponse`] |
//! | `GET /invites/{invite}` | who has the invite | | [`InviteInfo`] |
//! | `POST /invites/{invite}/join` | who has the invite | [`JoinRequest`] | [`JoinResponse`] |
//! | `POST /rooms/{room_id}/rejoin` | every session of the room | | [`JoinResponse`] |
//! | `POST /rooms/{room_id}/guest-invites` | host, co-hosts | | [`Invite`] |
//! | `PUT /rooms/{room_id}/recording-access` | host | [`RecordingAccessSetting`] | [`RecordingAccessSetting`] |
//! | `PUT /rooms/{room_id}/recording` | host, co-hosts | [`StartRecordingRequest`] | [`RecordingState`] |
//! | `DELETE /rooms/{room_id}/recording` | host, co-hosts | | [`RecordingState`] |
//! | `GET /rooms/{room_id}/recordings` | host, co-hosts, and guests if [`RecordingAccess`] says so | | [`RecordingList`] |
//! | `GET /recordings/{id}/files/{name}` | the same, see [`RecordingFile`] | | the file |
//! | `POST /livekit/webhook` | the media server, with its signature | | |
//! | `POST /egress/clock` | the page that Egress records, with its token for the media server | | [`RecordingClock`] |

mod error;
mod ids;
mod manifest;
mod recording;
mod room;
pub mod typescript;

pub use error::{ApiError, ErrorCode};
pub use ids::{
    InviteToken, LivekitToken, ParticipantId, RecordingId, RoomId, SessionToken, UnixMillis,
};
pub use manifest::{AudioTrack, CompositeVideo, Gap, RecordingManifest};
pub use recording::{
    FailureReason, RecordedVideo, RecordingClock, RecordingFile, RecordingFileKind, RecordingList,
    RecordingMode, RecordingState, RecordingSummary, StartRecordingRequest,
};
pub use room::{
    CreateRoomRequest, CreateRoomResponse, Invite, InviteInfo, JoinRequest, JoinResponse,
    NamedInvite, ParticipantAttributes, RecordingAccess, RecordingAccessSetting, Role, RoomInvites,
    RoomMetadata,
};
