use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ParticipantId, RecordingId, RoomId, UnixMillis};

/// Content of `manifest.json` in a recording folder.
///
/// Sample 0 of every audio file is the same moment, `started_at`. Times inside the files are
/// counted in samples because milliseconds are too coarse to cut and align audio with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RecordingManifest {
    pub recording_id: RecordingId,
    pub room_id: RoomId,
    pub started_at: UnixMillis,
    /// Of every audio file in this recording.
    pub sample_rate: u32,
    pub duration_samples: u64,
    pub participants: Vec<AudioTrack>,
    pub mixed_file: String,
    /// In the order in which they began. There are several if video was lost and then added again.
    /// The recorder leaves this empty. The server fills it in when it has finished them. A video that
    /// could not get its sound is not here.
    pub videos: Vec<CompositeVideo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AudioTrack {
    pub participant_id: ParticipantId,
    pub display_name: String,
    pub file: String,
    /// Where this person's audio begins. The file holds silence up to here.
    pub offset_samples: u64,
    /// Silence written after `offset_samples` because no audio arrived.
    pub gaps: Vec<Gap>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Gap {
    /// Counted from the start of the file.
    pub start_sample: u64,
    pub length_samples: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct CompositeVideo {
    pub file: String,
    /// The moment of time 0 in the file. What is at `t` ms in the video is in the audio files at
    /// `started_at - manifest.started_at + t` ms, from the first to the last second. Its sound is that
    /// of `mixed_file`.
    pub started_at: UnixMillis,
}
