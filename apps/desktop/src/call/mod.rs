//! The live call: who is there, what they say and show. `livekit.rs` is the only file that knows
//! which media server is behind it.

pub mod camera;
mod capture;
pub mod devices;
pub mod level;
mod livekit;
pub mod pixels;
pub mod playout;
pub mod screen;
pub mod synthetic;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use clowdermeet_protocol::{
    GuestEntry, ParticipantId, RecordingAccess, RecordingState, Role, TextServices,
};
use tokio::sync::{mpsc, oneshot, watch};

use crate::permission::{self, Permission};
use crate::playback::SoundSink;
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

/// What a call is made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Equipment {
    /// The microphone, camera, screen and speakers of this Mac, with echo cancellation.
    Real,
    /// A test tone, and pictures that are drawn with a frame of this colour. Reports which tone arrives. Opens no
    /// device, asks for nothing and plays nothing.
    Synthetic(Colour),
}

/// Tells the pictures of several people apart in a test.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Colour {
    #[default]
    Red,
    Blue,
    Green,
    Yellow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Microphone,
    Camera,
    Speaker,
}

/// Which device somebody has chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DeviceId {
    /// Whatever macOS uses at the moment.
    #[default]
    OfTheSystem,
    /// The name by which macOS knows the device again after it was away.
    Lasting(String),
}

/// Something to choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    /// For people.
    pub name: String,
}

/// The devices of one person. It counts from the page before joining into the call, and until the app quits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceChoice {
    pub microphone: DeviceId,
    pub camera: DeviceId,
    pub speaker: DeviceId,
}

impl DeviceChoice {
    pub fn get(&self, kind: DeviceKind) -> &DeviceId {
        match kind {
            DeviceKind::Microphone => &self.microphone,
            DeviceKind::Camera => &self.camera,
            DeviceKind::Speaker => &self.speaker,
        }
    }

    pub fn set(&mut self, kind: DeviceKind, id: DeviceId) {
        *match kind {
            DeviceKind::Microphone => &mut self.microphone,
            DeviceKind::Camera => &mut self.camera,
            DeviceKind::Speaker => &mut self.speaker,
        } = id;
    }
}

/// What somebody has on and has chosen when they come into a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choices {
    pub microphone: bool,
    pub camera: bool,
    pub devices: DeviceChoice,
}

impl Default for Choices {
    /// A camera never goes on by itself.
    fn default() -> Self {
        Self {
            microphone: true,
            camera: false,
            devices: DeviceChoice::default(),
        }
    }
}

/// Why a device cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaFailure {
    /// macOS does not let us.
    Denied,
    NotFound,
    InUse,
    Other,
}

/// The devices as long as there is no call. During one the microphone and the camera belong to the call, and only the
/// lists are asked for here.
pub trait Devices {
    /// Begins with the one of the system. Empty if there is no such device at all.
    fn list(&self, kind: DeviceKind) -> Vec<Device>;
    /// Whether macOS lets us use the microphone. If nobody has answered that yet, macOS asks now.
    fn microphone(&self) -> watch::Receiver<Permission>;
    /// Whether macOS has already said no to the camera. This asks nobody.
    fn camera_is_refused(&self) -> bool;
    /// 0 to 1, for the meter. The microphone is open as long as somebody holds this.
    fn level(&self, microphone: &DeviceId) -> watch::Receiver<f32>;
    /// The own camera, mirrored. macOS asks first if nobody has answered yet. Dropping it closes the camera.
    fn camera(&self, camera: &DeviceId) -> Preview;
}

/// The own camera before a call.
pub struct Preview {
    pub state: watch::Receiver<PreviewState>,
    /// Dropping it is enough.
    close: oneshot::Sender<()>,
    closed: oneshot::Receiver<()>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PreviewState {
    Opening,
    Showing(VideoFeed),
    Failed(MediaFailure),
}

/// The other end of a `Preview`, for whoever runs the camera.
pub struct PreviewEnd {
    pub state: watch::Sender<PreviewState>,
    /// Resolves when nobody wants the camera any more, in whatever way.
    pub close: oneshot::Receiver<()>,
    /// To be dropped when the camera is closed.
    pub closed: oneshot::Sender<()>,
}

impl Preview {
    pub fn new() -> (Self, PreviewEnd) {
        let (state, shown) = watch::channel(PreviewState::Opening);
        let (close, wants_close) = oneshot::channel();
        let (is_closed, closed) = oneshot::channel();
        let preview = Self {
            state: shown,
            close,
            closed,
        };
        let end = PreviewEnd {
            state,
            close: wants_close,
            closed: is_closed,
        };
        (preview, end)
    }

    /// Over when the camera is closed, so that somebody else can open it.
    pub async fn close(self) {
        drop(self.close);
        let _ = self.closed.await;
    }
}

/// Asks macOS, which shows its question only as long as nobody has answered it.
pub type AskForDevice = Arc<dyn Fn() -> watch::Receiver<Permission> + Send + Sync>;

/// How a call gets to know which devices it may use.
#[derive(Clone)]
pub struct Permissions {
    pub microphone: AskForDevice,
    pub camera: AskForDevice,
}

impl Permissions {
    pub fn of(equipment: Equipment) -> Self {
        match equipment {
            Equipment::Real => Self {
                microphone: Arc::new(permission::ask_for_microphone),
                camera: Arc::new(permission::ask_for_camera),
            },
            Equipment::Synthetic(_) => Self::granted(),
        }
    }

    /// Without asking.
    pub fn granted() -> Self {
        let granted = || watch::Sender::new(Permission::Granted).subscribe();
        Self {
            microphone: Arc::new(granted),
            camera: Arc::new(granted),
        }
    }

    /// The microphone as this says, and the camera without asking.
    pub fn for_microphone(answer: watch::Receiver<Permission>) -> Self {
        Self {
            microphone: Arc::new(move || answer.clone()),
            ..Self::granted()
        }
    }
}

/// Resolves when nobody waits any more for the call that would begin with these choices. Whoever does holds the sender.
pub async fn given_up(mut choices: watch::Receiver<Choices>) {
    while choices.changed().await.is_ok() {}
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
    /// Who may see the recordings. The same.
    pub recording_access: RecordingAccess,
    /// Where audio and words may go once something is recorded. None on a server that makes no transcripts.
    pub text_services: Option<TextServices>,
    /// Ours.
    pub camera: Camera,
    /// We show our screen.
    pub sharing: bool,
    /// How good our connection is, from 0 for none to 4.
    pub signal: u8,
    /// What we use, or would use if it were on.
    pub devices: DeviceChoice,
    /// Why the microphone cannot be opened although it is on and macOS lets us. Without one we go on trying.
    pub microphone_failure: Option<MediaFailure>,
    /// The last thing that somebody wanted during this call and did not get.
    pub refused: Option<Refused>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused {
    /// Counts up, so that the same thing is told again if somebody tries it again.
    pub number: u64,
    pub what: Refusal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Somebody switched it on or tried it again.
    Microphone(MediaFailure),
    /// It is off again. `CallState::camera` says the same as long as that is so.
    Camera(MediaFailure),
    /// `Denied` if the person closed the chooser of macOS without choosing anything.
    Screen(MediaFailure),
    /// The device that was used before goes on.
    Device(DeviceKind, MediaFailure),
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
    Unavailable {
        muted: bool,
    },
}

impl Microphone {
    /// By the person, who must not be on air again without wanting it.
    pub fn is_muted(self) -> bool {
        matches!(
            self,
            Self::Muted | Self::Unsent { muted: true } | Self::Unavailable { muted: true }
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Camera {
    #[default]
    Off,
    /// Somebody wants it on, and nobody sees us yet: it takes a second, or macOS is waiting for the person to allow it.
    Opening,
    On,
    /// macOS does not let us use it.
    Refused,
    /// It is off, and somebody wanted it on.
    Failed(MediaFailure),
}

impl Camera {
    /// By the person, who can take that back at any time.
    pub fn is_wanted(self) -> bool {
        matches!(self, Self::Opening | Self::On)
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
    /// None while it is off. Our own is mirrored.
    pub camera: Option<VideoFeed>,
    pub screen: Option<VideoFeed>,
}

impl Member {
    pub fn shares_screen(&self) -> bool {
        self.screen.is_some()
    }

    /// Whoever shows both wants the screen to be seen.
    pub fn video(&self) -> Option<&VideoFeed> {
        self.screen.as_ref().or(self.camera.as_ref())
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
    /// The width in the upper half and the height in the lower one.
    seen_at: AtomicU64,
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

    /// The window shows the pictures in a place of this size, in pixels of the screen. To be called whenever it paints
    /// one: it says which size is worth sending, and that the pictures can be seen at all.
    pub fn seen(&self, width: u32, height: u32) {
        let size = (u64::from(width) << 32) | u64::from(height);
        self.seen_at.fetch_max(size, Ordering::Relaxed);
    }

    /// The widest place since the last call. None if nobody has seen a picture since.
    pub fn take_seen(&self) -> Option<(u32, u32)> {
        let size = self.seen_at.swap(0, Ordering::Relaxed);
        (size > 0).then_some(((size >> 32) as u32, size as u32))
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    SetMuted(bool),
    SetCamera(bool),
    /// macOS lets the person choose what.
    Share,
    StopSharing,
    Choose(DeviceKind, DeviceId),
    /// Asks macOS again and opens the microphone again.
    TryMicrophone,
    /// The person has seen that the microphone is not allowed and goes on without it. It counts as switched off.
    OnlyListen,
    Leave,
}

/// Dropping it leaves the call.
pub struct CallControl {
    commands: mpsc::UnboundedSender<Command>,
    level: watch::Sender<f32>,
    sound: Option<Arc<dyn SoundSink>>,
}

/// What a `CallControl` leads to, for whoever runs the call.
pub struct Inbox {
    pub commands: mpsc::UnboundedReceiver<Command>,
    /// How loud our microphone is, from 0 to 1. Only worth finding out while it has a receiver.
    pub level: watch::Sender<f32>,
}

impl CallControl {
    /// `sound` is where a recording has to play during this call.
    pub fn new(sound: Option<Arc<dyn SoundSink>>) -> (Self, Inbox) {
        let (commands, inbox) = mpsc::unbounded_channel();
        let level = watch::Sender::new(0.);
        let control = Self {
            commands,
            level: level.clone(),
            sound,
        };
        let inbox = Inbox {
            commands: inbox,
            level,
        };
        (control, inbox)
    }

    /// A call that has already ended ignores this.
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// How loud our microphone is, from 0 to 1, and 0 while it is off. Hold it only while it is shown.
    pub fn level(&self) -> watch::Receiver<f32> {
        self.level.subscribe()
    }

    /// Where a recording plays that somebody listens to during this call. Anywhere else the others would hear it
    /// through our microphone. None if the call has no such place: then the recording has to be silent.
    pub fn sound(&self) -> Option<Arc<dyn SoundSink>> {
        self.sound.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_preview_is_closed_when_the_camera_says_so() {
        let (preview, PreviewEnd { close, closed, .. }) = Preview::new();
        let camera = async {
            assert!(close.await.is_err());
            tokio::task::yield_now().await;
            drop(closed);
        };
        tokio::join!(preview.close(), camera);
        // Dropping it closes the camera too.
        let (preview, end) = Preview::new();
        drop(preview);
        assert!(end.close.await.is_err());
    }

    #[test]
    fn the_level_is_only_wanted_while_somebody_holds_it() {
        let (control, inbox) = CallControl::new(None);
        assert_eq!(inbox.level.receiver_count(), 0);
        let level = control.level();
        inbox.level.send_replace(0.5);
        assert_eq!(*level.borrow(), 0.5);
        drop(level);
        assert_eq!(inbox.level.receiver_count(), 0);
    }

    #[test]
    fn the_widest_place_counts_until_somebody_asks() {
        let meter = PictureMeter::default();
        assert_eq!(meter.take_seen(), None);
        meter.seen(320, 180);
        meter.seen(1600, 900);
        meter.seen(640, 360);
        assert_eq!(meter.take_seen(), Some((1600, 900)));
        assert_eq!(meter.take_seen(), None);
    }

    #[test]
    fn each_kind_of_device_has_its_own_choice() {
        let mut choice = DeviceChoice::default();
        choice.set(DeviceKind::Camera, DeviceId::Lasting("b".into()));
        assert_eq!(choice.get(DeviceKind::Microphone), &DeviceId::OfTheSystem);
        assert_eq!(choice.camera, DeviceId::Lasting("b".into()));
        assert_eq!(choice.speaker, DeviceId::OfTheSystem);
    }
}
