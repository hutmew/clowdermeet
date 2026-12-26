//! The live call: who is there, what they say and show. `livekit.rs` is the only file that knows
//! which media server is behind it.

mod livekit;
pub mod pixels;
pub mod synthetic;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use clowdermeet_protocol::{GuestEntry, ParticipantId, RecordingState, Role};
use tokio::sync::{mpsc, watch};

pub use livekit::connect;
use pixels::PixelBuffer;

/// Why we could not enter. The text is shown to the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CallError {
    #[error("通話サーバーに接続できません。通話サーバーが起動しているか確認してください。")]
    Unreachable,
    #[error("通話サーバーに参加を拒否されました。招待リンクから参加し直してください。")]
    Rejected,
    #[error("接続できませんでした。もう一度お試しください。")]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioMode {
    /// The microphone and speakers of this Mac, with echo cancellation.
    Devices,
    /// Sends a test tone and reports which tone arrives. Opens no device and plays nothing.
    Synthetic,
}

pub struct Call {
    pub control: CallControl,
    pub state: watch::Receiver<CallState>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CallState {
    pub connection: Connection,
    pub microphone: Microphone,
    /// Ourselves first, then the others in the order in which they came.
    pub members: Vec<Member>,
    /// None if we cannot read what the server says. That must not look like "not recording".
    pub recording: Option<RecordingState>,
    /// How guests come in. Changes during the call, for everybody at the same time.
    pub guest_entry: GuestEntry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Online,
    Reconnecting,
    Ended(EndReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    WeLeft,
    /// The same participant came in from another place.
    JoinedElsewhere,
    Removed,
    RoomClosed,
    ConnectionLost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Microphone {
    On,
    Muted,
    /// macOS does not let us use it.
    Refused,
    /// macOS is waiting for the person to allow it.
    Undecided,
    /// Nobody hears us, because the media server has not taken our track. We go on trying.
    Unsent {
        muted: bool,
    },
    /// No audio device could be opened, so we do not hear the others either.
    Unavailable,
}

impl Microphone {
    /// By the person, who must not be on air again without wanting it.
    pub fn is_muted(self) -> bool {
        matches!(self, Self::Muted | Self::Unsent { muted: true })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub id: ParticipantId,
    pub name: String,
    /// As the server says, and it can change during the call. Whoever has none counts as a guest.
    pub role: Role,
    pub is_self: bool,
    pub voice: Voice,
    pub video: Option<VideoFeed>,
}

impl Member {
    pub fn shares_screen(&self) -> bool {
        self.video.as_ref().is_some_and(|feed| feed.is_screen)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    /// Sends no audio at all.
    Absent,
    Muted,
    Quiet,
    Speaking,
}

/// Always holds the newest picture only: a slow reader skips pictures instead of falling behind.
#[derive(Clone, Debug)]
pub struct VideoFeed {
    pub track: String,
    /// What somebody shares of their screen, which has to be seen up to its edges. Otherwise it is
    /// their camera.
    pub is_screen: bool,
    pub pictures: watch::Receiver<Option<Picture>>,
    pub meter: Arc<PictureMeter>,
}

impl PartialEq for VideoFeed {
    fn eq(&self, other: &Self) -> bool {
        self.track == other.track
    }
}

#[derive(Clone, Debug)]
pub struct Picture {
    pub pixels: PixelBuffer,
    /// Counts up by one for each picture that came out of the decoder.
    pub number: u64,
}

/// Counts what happens to pictures between the decoder and the window.
#[derive(Debug, Default)]
pub struct PictureMeter {
    decoded: AtomicU64,
    copied: AtomicU64,
    painted: AtomicU64,
    skipped: AtomicU64,
    longest_gap_us: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PictureCounts {
    pub decoded: u64,
    /// Not in a format that the GPU can read directly, so we copied them.
    pub copied: u64,
    pub painted: u64,
    /// Replaced by a newer picture before the window drew them.
    pub skipped: u64,
    pub longest_gap_us: u64,
}

impl PictureMeter {
    pub fn decoded(&self, copied: bool) {
        self.decoded.fetch_add(1, Ordering::Relaxed);
        self.copied.fetch_add(copied.into(), Ordering::Relaxed);
    }

    pub fn painted(&self, skipped: u64, gap: std::time::Duration) {
        self.painted.fetch_add(1, Ordering::Relaxed);
        self.skipped.fetch_add(skipped, Ordering::Relaxed);
        self.longest_gap_us
            .fetch_max(gap.as_micros() as u64, Ordering::Relaxed);
    }

    /// The counts since the last call.
    pub fn take(&self) -> PictureCounts {
        let take = |counter: &AtomicU64| counter.swap(0, Ordering::Relaxed);
        PictureCounts {
            decoded: take(&self.decoded),
            copied: take(&self.copied),
            painted: take(&self.painted),
            skipped: take(&self.skipped),
            longest_gap_us: take(&self.longest_gap_us),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    SetMuted(bool),
    Leave,
}

/// Dropping it leaves the call.
pub struct CallControl {
    commands: mpsc::UnboundedSender<Command>,
}

impl CallControl {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<Command>) {
        let (commands, inbox) = mpsc::unbounded_channel();
        (Self { commands }, inbox)
    }

    /// A call that has already ended ignores this.
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}
