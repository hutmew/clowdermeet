//! What the server needs from the media server and the two recorders.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use clowdermeet_protocol::{
    LivekitToken, ParticipantAttributes, ParticipantId, RecordingId, RecordingManifest, Role,
    RoomId, RoomMetadata, UnixMillis,
};
pub use clowdermeet_recorder::pieces_of;
use clowdermeet_recorder::{RecorderConfig, RecorderHandle};

/// Something in the media room changed. Only a hint: the server then looks for itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomEvent {
    pub room_id: RoomId,
    pub someone_joined: bool,
}

#[derive(Debug, thiserror::Error)]
#[error("the webhook is not signed by the media server or cannot be read")]
pub struct BadWebhook;

/// Who is in a media room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Occupants {
    /// With the role that everybody sees next to them, if there is one. Recorders are no people.
    pub people: HashMap<ParticipantId, Option<Role>>,
    /// Ids of the video jobs that have joined the room to record it. They stay for a while after they
    /// have ended.
    pub video_jobs: Vec<String>,
}

impl Occupants {
    pub fn records(&self, job: &str) -> bool {
        self.video_jobs.iter().any(|id| id == job)
    }
}

#[async_trait]
pub trait MediaServer: Send + Sync {
    fn join_token(
        &self,
        room: &RoomId,
        participant: &ParticipantId,
        name: &str,
        attributes: &ParticipantAttributes,
    ) -> anyhow::Result<LivekitToken>;

    /// For a hidden participant that only subscribes.
    fn recorder_token(&self, room: &RoomId, identity: &str) -> anyhow::Result<LivekitToken>;

    /// Creates the room if it does not exist.
    async fn open_room(&self, room: &RoomId) -> anyhow::Result<()>;

    /// Those that exist, also some that this server does not know, and what people there were told last.
    async fn rooms(&self) -> anyhow::Result<Vec<(RoomId, RoomMetadata)>>;

    /// Succeeds without doing anything if the room does not exist: then nobody has to be told.
    async fn set_metadata(&self, room: &RoomId, metadata: &str) -> anyhow::Result<()>;

    /// Nobody, if the room does not exist.
    async fn occupants(&self, room: &RoomId) -> anyhow::Result<Occupants>;

    /// Changes what everybody sees about a participant. Does nothing if nobody with this id is in the room.
    async fn set_attributes(
        &self,
        room: &RoomId,
        participant: &ParticipantId,
        attributes: &ParticipantAttributes,
    ) -> anyhow::Result<()>;

    /// Ends the connection of a participant and stops the tokens that they have. Succeeds too if they are not
    /// there.
    async fn remove(&self, room: &RoomId, participant: &ParticipantId) -> anyhow::Result<()>;

    /// The room and the id of the video job whose page has this token.
    fn video_job(&self, token: &LivekitToken) -> Option<(RoomId, String)>;

    fn read_webhook(
        &self,
        body: &str,
        authorization: &str,
    ) -> Result<Option<RoomEvent>, BadWebhook>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VideoStatus {
    Starting,
    Active {
        /// When the job noticed that it is recording, about a second after it began.
        started_at: UnixMillis,
    },
    Ending,
    /// The file is written.
    Complete,
    Failed {
        reason: String,
    },
    /// Ended before the first picture was recorded, for instance by stopping at once.
    Aborted,
    /// The media server does not know the job, as after a power failure. Then it has ended, unless it is
    /// still in the room.
    Forgotten,
}

impl VideoStatus {
    pub fn has_ended(&self) -> bool {
        match self {
            Self::Complete | Self::Failed { .. } | Self::Aborted => true,
            Self::Starting | Self::Active { .. } | Self::Ending | Self::Forgotten => false,
        }
    }
}

/// The composite video of a room.
#[async_trait]
pub trait VideoRecorder: Send + Sync {
    /// Writes `file` into the folder of the recording, and its pieces, and returns the job id. An
    /// error does not mean that no video is being recorded: only the answer may be lost.
    async fn start(
        &self,
        room: &RoomId,
        recording: &RecordingId,
        file: &str,
    ) -> anyhow::Result<String>;

    async fn status(&self, job: &str) -> anyhow::Result<VideoStatus>;

    /// Asks the job itself whether it still works, if there is doubt. `status` goes on repeating the last
    /// thing that a job has said.
    async fn answers(&self, job: &str) -> bool;

    /// Asks the job to finish. `status` tells when it has.
    async fn stop(&self, job: &str) -> anyhow::Result<()>;
}

#[async_trait]
pub trait AudioRecorder: Send + Sync {
    async fn start(&self, config: RecorderConfig) -> anyhow::Result<Box<dyn AudioRecording>>;
}

#[async_trait]
pub trait AudioRecording: Send {
    fn started_at(&self) -> UnixMillis;
    /// The same moment, sample 0, for measuring the time since then.
    fn zero(&self) -> Instant;
    /// True if it ended by itself: the room closed or the disk failed. `stop` then tells which.
    async fn has_ended(&mut self) -> bool;
    async fn stop(self: Box<Self>) -> anyhow::Result<RecordingManifest>;
}

/// The `clowdermeet-recorder` crate.
pub struct Recorder;

#[async_trait]
impl AudioRecorder for Recorder {
    async fn start(&self, config: RecorderConfig) -> anyhow::Result<Box<dyn AudioRecording>> {
        Ok(Box::new(clowdermeet_recorder::start(config).await?))
    }
}

#[async_trait]
impl AudioRecording for RecorderHandle {
    fn started_at(&self) -> UnixMillis {
        RecorderHandle::started_at(self)
    }

    fn zero(&self) -> Instant {
        RecorderHandle::zero(self)
    }

    async fn has_ended(&mut self) -> bool {
        // Polls once.
        tokio::time::timeout(Duration::ZERO, self.ended())
            .await
            .is_ok()
    }

    async fn stop(self: Box<Self>) -> anyhow::Result<RecordingManifest> {
        Ok(RecorderHandle::stop(*self).await?)
    }
}
