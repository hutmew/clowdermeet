//! Records every participant of a room to one audio file each, plus one mix and a manifest.
//!
//! All files share sample 0. While a recording runs, its folder already holds playable files and a
//! manifest that are at most a few seconds old, so a crash loses only the end.

mod recording;
mod room;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;
mod timeline;
mod video;
mod wav;

use std::io;
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use clowdermeet_protocol::{LivekitToken, RecordingId, RecordingManifest, RoomId, UnixMillis};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::{JoinHandle, spawn_blocking};

use crate::recording::Recording;
pub use crate::recording::{read_manifest, recover, write_manifest};
pub use crate::video::{finish_video, finished_name, pieces_of, rescued_name};
pub use crate::wav::AudioFile;

#[derive(Clone, Debug)]
pub struct RecorderConfig {
    pub livekit_url: String,
    /// Must allow a hidden participant that subscribes and never publishes.
    pub livekit_token: LivekitToken,
    pub recording_id: RecordingId,
    pub room_id: RoomId,
    /// Folder of this one recording. Created if it is missing.
    pub output_dir: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum RecorderError {
    #[error("cannot join the room: {0}")]
    Join(String),
    #[error("cannot write the recording: {0}")]
    Storage(#[from] io::Error),
    #[error("the recorder crashed")]
    Crashed,
    #[error("the video cannot be played: {0}")]
    BrokenVideo(String),
    #[error("the video began after the end of the audio")]
    VideoTooLate,
    #[error("cannot finish the video: {0}")]
    UnfinishedVideo(String),
}

/// A running recording. Dropping it ends the recording like `stop`, but nobody gets the manifest.
///
/// Finishing the files needs the tokio runtime for a moment. Await `stop` before the runtime ends,
/// also when the program exits, or the end of the recording is lost as in a crash.
#[derive(Debug)]
pub struct RecorderHandle {
    started_at: UnixMillis,
    zero: Instant,
    stop: oneshot::Sender<()>,
    task: JoinHandle<io::Result<RecordingManifest>>,
}

/// Joins the room and returns once recording has begun and everybody who is there can be heard, so that
/// whoever is told of it now is recorded from the first word.
pub async fn start(config: RecorderConfig) -> Result<RecorderHandle, RecorderError> {
    // Before joining, so that a folder that cannot be written is found out first.
    std::fs::create_dir_all(&config.output_dir)?;
    let (room, mut events) = room::join(&config.livekit_url, &config.livekit_token).await?;
    let tracks = room::hear(&room, &mut events).await?;
    let mut recording = Recording::create(
        config.output_dir,
        config.recording_id,
        config.room_id,
        tracks.people(),
    )?;

    let zero = Instant::now();
    let started_at = UnixMillis::from(SystemTime::now());
    recording.started_at = started_at;

    let (stop, stopped) = oneshot::channel();
    let runtime = Handle::current();
    // A thread of its own, because it writes to disk and must not hold up the caller's tasks.
    let task = spawn_blocking(move || {
        runtime.block_on(async {
            let result = room::record(&room, events, tracks, recording, zero, stopped).await;
            room::leave(async move { room.close().await }).await;
            result
        })
    });
    Ok(RecorderHandle {
        started_at,
        zero,
        stop,
        task,
    })
}

impl RecorderHandle {
    /// The moment of sample 0 in every file.
    pub fn started_at(&self) -> UnixMillis {
        self.started_at
    }

    /// The same moment, for measuring the time since then.
    pub fn zero(&self) -> Instant {
        self.zero
    }

    /// Resolves if the recording ends by itself, because the room closed or the disk failed.
    /// `stop` then tells which of the two it was.
    pub async fn ended(&mut self) {
        self.stop.closed().await;
    }

    /// Finishes the files, writes `manifest.json` and leaves the room.
    pub async fn stop(self) -> Result<RecordingManifest, RecorderError> {
        // Fails if the recording has already ended by itself. The result is there all the same.
        let _ = self.stop.send(());
        let manifest = self.task.await.map_err(|_| RecorderError::Crashed)??;
        Ok(manifest)
    }
}
