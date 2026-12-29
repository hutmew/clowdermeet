use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ParticipantId, RecordingId, RecordingTexts, TextServices, UnixMillis};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum RecordingMode {
    Audio,
    Video,
}

/// `PUT /api/rooms/{room_id}/recording`. The answer to PUT and DELETE is the new `RecordingState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct StartRecordingRequest {
    pub mode: RecordingMode,
}

/// The answer to `POST /api/egress/clock`, with which the page that Egress records asks where the audio
/// files are right now. It writes that into every picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RecordingClock {
    /// Since sample 0.
    pub position_ms: f64,
}

/// Part of `RoomMetadata`, where every client reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum RecordingState {
    #[default]
    Idle,
    Starting,
    Recording {
        /// What was asked for.
        mode: RecordingMode,
        started_at: UnixMillis,
        /// Null in audio mode, and in video mode until the video is really being recorded. The manifest
        /// has the exact time at which the file begins.
        video_started_at: Option<UnixMillis>,
        /// Some video of this recording is lost while the audio goes on. Stays true when video is
        /// added again.
        video_lost: bool,
    },
    Stopping,
    Failed {
        reason: FailureReason,
    },
}

/// What went wrong with the last recording. If several things did, this is the first of them in
/// the order below. The list of recordings has the files that were saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum FailureReason {
    /// Nothing was recorded.
    CouldNotStart,
    /// Some of the audio is missing.
    AudioIncomplete,
    /// The recording ended by itself with people still in the room. The audio up to then is saved.
    Interrupted,
    /// Some or all of the video is missing. The audio is complete.
    VideoLost,
}

impl RecordingState {
    /// Whether people have to be told that they may be recorded right now.
    pub fn is_active(&self) -> bool {
        match self {
            Self::Starting | Self::Recording { .. } | Self::Stopping => true,
            Self::Idle | Self::Failed { .. } => false,
        }
    }
}

/// `GET /api/rooms/{room_id}/recordings`: those that have been stopped. The video of the last ones may
/// still be on its way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RecordingList {
    pub recordings: Vec<RecordingSummary>,
    /// Those of the meeting's host at this moment. Null: no transcripts are made for it now. Some from before can be
    /// there all the same.
    pub text_services: Option<TextServices>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RecordingSummary {
    pub id: RecordingId,
    pub video: RecordedVideo,
    pub started_at: UnixMillis,
    pub ended_at: UnixMillis,
    /// It broke off with people still in the room, for instance because the server crashed or was shut
    /// down. The files have what was recorded until then.
    pub interrupted: bool,
    /// Those that are finished. A video is added when it is.
    pub files: Vec<RecordingFile>,
    /// What there is of it as text, for whoever asks.
    pub texts: RecordingTexts,
}

/// What became of the video of a recording that has been stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum RecordedVideo {
    /// Only audio was recorded.
    None,
    /// It is still being finished. Ask again.
    Finishing,
    Complete,
    /// Its sound could not be added. The files have the pictures as they were recorded, and all of the
    /// audio.
    WithoutSound,
    /// Some or all of it is missing. What could be saved is in the files.
    Lost,
}

/// Served at `GET /api/recordings/{id}/files/{name}`, also in byte ranges.
///
/// A web page gives this address to a media element or a download link as it is. The browser sends the
/// login cookie along by itself. A guest may have no login, so joining also leaves the session token
/// with the browser as a cookie that scripts cannot read and that is sent for `/api/recordings` only.
/// The server looks at the permission again for every request and every few seconds during one, so
/// whoever loses it loses a running transfer too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RecordingFile {
    pub name: String,
    pub size_bytes: u64,
    pub kind: RecordingFileKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum RecordingFileKind {
    ParticipantAudio {
        participant_id: ParticipantId,
        display_name: String,
    },
    MixedAudio,
    CompositeVideo,
    Manifest,
}
