//! What we show of ourselves: the camera and the screen.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use livekit::options::{TrackPublishOptions, VideoCodec, VideoEncoding, VideoPreset};
use livekit::prelude::*;
use livekit::webrtc::video_frame::{I420Buffer, VideoBuffer as _, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_source::{RtcVideoSource, VideoResolution};
use tokio::runtime::Handle;
use tokio::task::{JoinError, JoinSet};

use super::{TRY_AGAIN_AFTER, feeds};
use crate::call::capture::{Capture, OwnPictures};
use crate::call::pixels::CameraBuffer;
use crate::call::{
    AskForDevice, Camera, DeviceId, DeviceKind, Equipment, MediaFailure, Refusal, VideoFeed,
    camera, screen,
};

/// The same as the web client sends.
fn options(source: TrackSource, size: VideoResolution) -> TrackPublishOptions {
    let (layers, max_bitrate, pictures) = match source {
        TrackSource::Screenshare => {
            let pictures = f64::from(screen::PICTURES_A_SECOND);
            let (width, height) = (size.width / 2, size.height / 2);
            let half = VideoPreset::new(width, height, 625_000, pictures);
            (vec![half], 2_500_000, pictures)
        }
        _ => {
            let pictures = f64::from(camera::PICTURES_A_SECOND);
            let low = VideoPreset::new(320, 180, 160_000, 15.);
            let middle = VideoPreset::new(640, 360, 450_000, pictures);
            (vec![low, middle], 1_700_000, pictures)
        }
    };
    TrackPublishOptions {
        source,
        video_codec: VideoCodec::VP8,
        simulcast: true,
        simulcast_layers: Some(layers),
        video_encoding: Some(VideoEncoding {
            max_bitrate,
            max_framerate: pictures,
        }),
        ..Default::default()
    }
}

/// A track of ours, and the work of telling the media server about it.
struct Sent {
    source: TrackSource,
    /// The one that is sent, or that we are trying to send, and the number of the pictures in it.
    track: Option<(u64, LocalVideoTrack)>,
    /// Of its own, because the call has to go on meanwhile: without an answer it takes 10 s.
    work: JoinSet<RoomResult<()>>,
    /// Before the next attempt.
    pause: Duration,
}

enum Wanted<'a> {
    Nothing,
    /// The others see that it is off.
    Paused,
    Live(u64, &'a NativeVideoSource),
}

impl Sent {
    fn new(source: TrackSource) -> Self {
        Self {
            source,
            track: None,
            work: JoinSet::new(),
            pause: Duration::ZERO,
        }
    }

    fn check(&mut self, result: Result<RoomResult<()>, JoinError>) {
        let error = match result {
            Ok(Ok(())) => return,
            Ok(Err(error)) => error.to_string(),
            Err(error) => error.to_string(),
        };
        tracing::warn!(error, source = ?self.source, "the media server does not know what we show, trying again");
        self.pause = TRY_AGAIN_AFTER;
    }

    /// Brings the media server closer to what is wanted. To be called whenever something may have changed: also livekit
    /// loses a track now and then, when it had to connect anew.
    fn tend(&mut self, us: &LocalParticipant, wanted: Wanted<'_>) {
        if let Some((_, track)) = &self.track {
            // If it is not sent yet, livekit tells it as soon as it is.
            let is_on = matches!(wanted, Wanted::Live(..));
            match track.is_muted() {
                true if is_on => track.unmute(),
                false if !is_on => track.mute(),
                _ => {}
            }
        }
        if !self.work.is_empty() {
            return;
        }
        let mut publications = us.track_publications().into_values();
        let sent = publications.find(|own| own.source() == self.source);
        let number = self.track.as_ref().map(|(number, _)| *number);
        let is_other = |wanted| number != Some(wanted);
        let (us, pause) = (us.clone(), std::mem::take(&mut self.pause));
        match (wanted, sent) {
            (Wanted::Live(number, pictures), None) => {
                let name = match self.source {
                    TrackSource::Screenshare => "screen",
                    _ => "camera",
                };
                let source = RtcVideoSource::Native(pictures.clone());
                let track = LocalVideoTrack::create_video_track(name, source);
                self.track = Some((number, track.clone()));
                let options = options(self.source, pictures.video_resolution());
                self.work.spawn(async move {
                    tokio::time::sleep(pause).await;
                    us.publish_track(LocalTrack::Video(track), options).await?;
                    Ok(())
                });
            }
            (Wanted::Live(number, _), Some(old)) if is_other(number) => {
                self.take_away(us, old.sid(), pause);
            }
            (Wanted::Nothing, Some(old)) => self.take_away(us, old.sid(), pause),
            _ => {}
        }
    }

    fn take_away(&mut self, us: LocalParticipant, sid: TrackSid, pause: Duration) {
        self.work.spawn(async move {
            tokio::time::sleep(pause).await;
            us.unpublish_track(&sid).await?;
            Ok(())
        });
    }
}

/// Our own camera, from the wish to be seen to the track.
pub(super) struct OwnCamera {
    equipment: Equipment,
    ask: AskForDevice,
    /// The one that is used, or would be.
    pub chosen: DeviceId,
    in_use: Option<Capture>,
    opening: Option<Opening>,
    /// How many were opened so far.
    count: u64,
    failure: Option<MediaFailure>,
    /// The same as long as the camera is on, whichever it is.
    outlet: Option<(Arc<CameraOutlet>, VideoFeed)>,
    /// Lives on while the camera is off, because the track does.
    to_others: Option<NativeVideoSource>,
    sent: Sent,
    pub refusal: Option<Refusal>,
}

struct Opening {
    id: DeviceId,
    /// Of its pictures.
    number: u64,
    why: Why,
    work: BoxFuture<'static, Result<Capture, MediaFailure>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    SwitchedOn,
    /// Another one goes on until this one gives pictures.
    Chosen,
    /// The one before was unplugged. Nobody has to know that yet.
    Lost,
}

impl OwnCamera {
    pub fn new(equipment: Equipment, ask: AskForDevice, chosen: DeviceId) -> Self {
        Self {
            equipment,
            ask,
            chosen,
            in_use: None,
            opening: None,
            count: 0,
            failure: None,
            outlet: None,
            to_others: None,
            sent: Sent::new(TrackSource::Camera),
            refusal: None,
        }
    }

    pub fn switch(&mut self, on: bool) {
        self.failure = None;
        if !on {
            (self.opening, self.in_use, self.outlet) = (None, None, None);
        } else if self.in_use.is_none() && self.opening.is_none() {
            let to_others = self.to_others.get_or_insert_with(|| {
                let (width, height) = camera::SIZE;
                NativeVideoSource::new(VideoResolution { width, height }, false)
            });
            let (own, feed) = OwnPictures::new(false);
            let outlet = CameraOutlet {
                to_others: to_others.clone(),
                own: Mutex::new(own),
                in_use: AtomicU64::new(0),
            };
            self.outlet = Some((Arc::new(outlet), feed));
            self.open(self.chosen.clone(), Why::SwitchedOn);
        }
    }

    pub fn choose(&mut self, id: DeviceId) {
        let is_known = self.chosen == id;
        match (&self.in_use, &self.opening) {
            (Some(_), _) if is_known => self.opening = None,
            (Some(_), _) => self.open(id, Why::Chosen),
            (None, Some(opening)) => {
                let why = opening.why;
                self.chosen = id.clone();
                self.open(id, why);
            }
            // If it is not there when it is wanted, the one of the system takes over.
            (None, None) => self.chosen = id,
        }
    }

    fn open(&mut self, id: DeviceId, why: Why) {
        let Some((outlet, _)) = self.outlet.clone() else {
            return;
        };
        let (equipment, ask, camera) = (self.equipment, self.ask.clone(), id.clone());
        self.count += 1;
        let number = self.count;
        let work = async move {
            camera::allowed(equipment, &ask).await?;
            let take = Box::new(move |picture| outlet.take(number, &picture));
            let mut capture = camera::open(equipment, &camera, take);
            capture.opened().await?;
            Ok(capture)
        };
        self.opening = Some(Opening {
            id,
            number,
            why,
            work: work.boxed(),
        });
    }

    /// Waits until something happens to the camera, and does what follows from it.
    pub async fn step(&mut self) {
        tokio::select! {
            opened = opened(&mut self.opening) => self.take_over(opened),
            failure = failed(&mut self.in_use) => self.lose(failure),
            Some(result) = self.sent.work.join_next() => self.sent.check(result),
        }
    }

    fn take_over(&mut self, opened: Result<Capture, MediaFailure>) {
        let Some(Opening {
            id, number, why, ..
        }) = self.opening.take()
        else {
            return;
        };
        match opened {
            Ok(camera) => {
                if let Some((outlet, _)) = &self.outlet {
                    outlet.in_use.store(number, Ordering::Relaxed);
                }
                // This closes the one before.
                self.in_use = Some(camera);
                self.chosen = id;
            }
            Err(failure) if why == Why::Chosen => {
                self.refusal = Some(Refusal::Device(DeviceKind::Camera, failure));
            }
            Err(MediaFailure::NotFound) if id != DeviceId::OfTheSystem => {
                self.chosen = DeviceId::OfTheSystem;
                self.open(DeviceId::OfTheSystem, why);
            }
            Err(failure) => {
                self.outlet = None;
                self.failure = Some(failure);
                self.refusal = Some(Refusal::Camera(failure));
            }
        }
    }

    fn lose(&mut self, failure: MediaFailure) {
        tracing::warn!(?failure, "the camera gives no pictures any more");
        self.in_use = None;
        match &mut self.opening {
            Some(opening) => opening.why = Why::Lost,
            None => {
                self.chosen = DeviceId::OfTheSystem;
                self.open(DeviceId::OfTheSystem, Why::Lost);
            }
        }
    }

    fn is_on(&self) -> bool {
        let is_lost = |opening: &Opening| opening.why == Why::Lost;
        self.in_use.is_some() || self.opening.as_ref().is_some_and(is_lost)
    }

    pub fn state(&self) -> Camera {
        match self.failure {
            Some(MediaFailure::Denied) => Camera::Refused,
            Some(failure) => Camera::Failed(failure),
            None if self.is_on() => Camera::On,
            None if self.opening.is_some() => Camera::Opening,
            None => Camera::Off,
        }
    }

    pub fn feed(&self) -> Option<VideoFeed> {
        let (_, feed) = self.outlet.as_ref().filter(|_| self.is_on())?;
        Some(feed.clone())
    }

    pub fn tend(&mut self, us: &LocalParticipant) {
        let wanted = match &self.to_others {
            Some(pictures) if self.is_on() => Wanted::Live(0, pictures),
            _ => Wanted::Paused,
        };
        self.sent.tend(us, wanted);
    }
}

async fn opened(opening: &mut Option<Opening>) -> Result<Capture, MediaFailure> {
    match opening {
        Some(opening) => (&mut opening.work).await,
        None => std::future::pending().await,
    }
}

async fn failed(capture: &mut Option<Capture>) -> MediaFailure {
    match capture {
        Some(capture) => capture.failed().await,
        None => std::future::pending().await,
    }
}

/// Where the pictures of our camera go.
struct CameraOutlet {
    to_others: NativeVideoSource,
    own: Mutex<OwnPictures>,
    /// The number of the camera that was taken over last.
    in_use: AtomicU64,
}

impl CameraOutlet {
    fn take(&self, camera: u64, picture: &CameraBuffer) {
        // While another one opens, both give pictures for a moment, and it may be closed again without having been used.
        if self.in_use.load(Ordering::Relaxed) != camera {
            return;
        }
        self.to_others
            .capture_frame(&camera::for_the_others(picture));
        let mut own = self.own.lock().expect("whoever shows them does not panic");
        own.show(|copier| copier.mirror(picture));
    }
}

/// Our own screen, from the chooser of macOS to the track.
pub(super) struct OwnScreen {
    equipment: Equipment,
    shared: Option<Shared>,
    /// How many were shared so far.
    count: u64,
    sent: Sent,
    pub refusal: Option<Refusal>,
}

struct Shared {
    capture: Capture,
    /// Something was chosen, and its first picture is there.
    is_running: bool,
    number: u64,
    outlet: Arc<ScreenOutlet>,
    feed: VideoFeed,
}

impl OwnScreen {
    pub fn new(equipment: Equipment) -> Self {
        Self {
            equipment,
            shared: None,
            count: 0,
            sent: Sent::new(TrackSource::Screenshare),
            refusal: None,
        }
    }

    /// Nothing happens if the chooser is open already.
    pub fn share(&mut self) {
        if self.shared.is_some() {
            return;
        }
        self.count += 1;
        let (own, feed) = OwnPictures::new(true);
        let outlet = Arc::new(ScreenOutlet {
            runtime: Handle::current(),
            to_others: OnceLock::new(),
            own: Mutex::new(own),
        });
        let take = {
            let outlet = outlet.clone();
            Box::new(move |picture| outlet.take(picture))
        };
        self.shared = Some(Shared {
            capture: screen::open(self.equipment, take),
            is_running: false,
            number: self.count,
            outlet,
            feed,
        });
    }

    pub fn stop(&mut self) {
        self.shared = None;
    }

    /// Waits until something happens to the shared screen, and does what follows from it.
    pub async fn step(&mut self) {
        tokio::select! {
            result = changed(&mut self.shared) => self.follow(result),
            Some(result) = self.sent.work.join_next() => self.sent.check(result),
        }
    }

    fn follow(&mut self, result: Result<(), MediaFailure>) {
        match (result, &mut self.shared) {
            (Ok(()), Some(shared)) => shared.is_running = true,
            (Err(failure), Some(shared)) => {
                // Once it runs, stopping it in the menu bar is nothing that went wrong.
                self.refusal = (!shared.is_running).then_some(Refusal::Screen(failure));
                self.shared = None;
            }
            (_, None) => {}
        }
    }

    fn running(&self) -> Option<&Shared> {
        self.shared.as_ref().filter(|shared| shared.is_running)
    }

    pub fn is_sharing(&self) -> bool {
        self.running().is_some()
    }

    pub fn feed(&self) -> Option<VideoFeed> {
        self.running().map(|shared| shared.feed.clone())
    }

    pub fn tend(&mut self, us: &LocalParticipant) {
        let running = self.shared.as_ref().filter(|shared| shared.is_running);
        let live = running.and_then(|shared| {
            let pictures = shared.outlet.to_others.get()?;
            Some(Wanted::Live(shared.number, pictures))
        });
        self.sent.tend(us, live.unwrap_or(Wanted::Nothing));
    }
}

/// The first picture, or the end of them.
async fn changed(shared: &mut Option<Shared>) -> Result<(), MediaFailure> {
    match shared {
        Some(shared) if shared.is_running => Err(shared.capture.failed().await),
        Some(shared) => shared.capture.opened().await,
        None => std::future::pending().await,
    }
}

/// Where the pictures of our screen go.
struct ScreenOutlet {
    runtime: Handle,
    /// Made for the first picture, because the layers that are sent depend on its size.
    to_others: OnceLock<NativeVideoSource>,
    own: Mutex<OwnPictures>,
}

impl ScreenOutlet {
    fn take(&self, picture: I420Buffer) {
        let picture = VideoFrame::new(VideoRotation::VideoRotation0, picture);
        let to_others = self.to_others.get_or_init(|| {
            // livekit starts a task for each source.
            let _inside = self.runtime.enter();
            let size = VideoResolution {
                width: picture.buffer.width(),
                height: picture.buffer.height(),
            };
            NativeVideoSource::new(size, true)
        });
        to_others.capture_frame(&picture);
        let mut own = self.own.lock().expect("whoever shows them does not panic");
        own.show(|copier| copier.copy(&feeds::planes(&picture.buffer)));
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::watch;

    use super::*;
    use crate::call::Colour;
    use crate::call::synthetic::devices;
    use crate::permission::Permission;

    /// The person has said yes, and `answer` changes that.
    fn camera(answer: &watch::Sender<Permission>, chosen: DeviceId) -> OwnCamera {
        let answer = answer.clone();
        let ask: AskForDevice = Arc::new(move || answer.subscribe());
        OwnCamera::new(Equipment::Synthetic(Colour::Red), ask, chosen)
    }

    fn second() -> DeviceId {
        devices(DeviceKind::Camera)[1].id.clone()
    }

    #[tokio::test]
    async fn if_a_camera_is_unplugged_the_one_of_the_system_goes_on() {
        let answer = watch::Sender::new(Permission::Granted);
        let mut camera = camera(&answer, second());
        camera.switch(true);
        assert_eq!((camera.state(), camera.feed()), (Camera::Opening, None));
        camera.step().await;
        assert_eq!(camera.state(), Camera::On);
        let feed = camera.feed();
        assert!(feed.is_some());

        camera.lose(MediaFailure::NotFound);
        // Nobody notices anything, and their pictures go on in the same place.
        assert_eq!((camera.state(), camera.feed()), (Camera::On, feed.clone()));
        camera.step().await;
        assert_eq!((camera.state(), camera.feed()), (Camera::On, feed));
        assert_eq!(camera.chosen, DeviceId::OfTheSystem);
        assert_eq!(camera.refusal, None);
    }

    #[tokio::test]
    async fn if_no_other_camera_opens_it_is_off_and_that_is_said() {
        let answer = watch::Sender::new(Permission::Granted);
        let mut camera = camera(&answer, DeviceId::OfTheSystem);
        camera.switch(true);
        camera.step().await;
        answer.send_replace(Permission::Refused);
        camera.lose(MediaFailure::NotFound);
        camera.step().await;
        assert_eq!((camera.state(), camera.feed()), (Camera::Refused, None));
        let refusal = Refusal::Camera(MediaFailure::Denied);
        assert_eq!(camera.refusal.take(), Some(refusal));
        // Whoever switches it on again finds out again.
        camera.switch(true);
        assert_eq!(camera.state(), Camera::Opening);
        camera.step().await;
        assert_eq!(camera.refusal.take(), Some(refusal));
        camera.switch(false);
        assert_eq!(camera.state(), Camera::Off);
    }

    #[tokio::test]
    async fn a_choice_that_is_gone_becomes_the_one_of_the_system() {
        let answer = watch::Sender::new(Permission::Granted);
        let mut camera = camera(&answer, DeviceId::Lasting("unplugged".into()));
        camera.switch(true);
        camera.step().await;
        camera.step().await;
        assert_eq!(camera.state(), Camera::On);
        assert_eq!(camera.chosen, DeviceId::OfTheSystem);
        assert_eq!(camera.refusal, None);
    }

    #[tokio::test]
    async fn whoever_changes_their_mind_while_it_opens_is_not_seen() {
        let answer = watch::Sender::new(Permission::Undecided);
        let mut camera = camera(&answer, DeviceId::OfTheSystem);
        camera.switch(true);
        // macOS is still asking.
        assert!(camera.step().now_or_never().is_none());
        assert_eq!(camera.state(), Camera::Opening);
        camera.switch(false);
        assert_eq!(camera.state(), Camera::Off);
        answer.send_replace(Permission::Granted);
        assert!(camera.step().now_or_never().is_none());
        assert_eq!((camera.state(), camera.feed()), (Camera::Off, None));
    }

    #[tokio::test]
    async fn the_camera_in_use_goes_on_if_somebody_goes_back_to_it() {
        let answer = watch::Sender::new(Permission::Granted);
        let mut camera = camera(&answer, DeviceId::OfTheSystem);
        camera.switch(true);
        camera.step().await;
        let feed = camera.feed().unwrap();
        let mut pictures = feed.pictures.clone();
        camera.choose(second());
        // The other one gives pictures already, and nobody has taken it over yet.
        let opening = camera.opening.as_mut().unwrap();
        assert!((&mut opening.work).now_or_never().is_none());
        tokio::time::sleep(Duration::from_millis(300)).await;
        camera.choose(DeviceId::OfTheSystem);
        assert_eq!(camera.state(), Camera::On);
        pictures.mark_unchanged();
        for _ in 0..5 {
            feed.meter.seen(1280, 720);
            let next = tokio::time::timeout(Duration::from_secs(1), pictures.changed());
            next.await.expect("there are pictures").unwrap();
        }
    }

    #[tokio::test]
    async fn another_choice_counts_while_the_camera_is_off_and_while_it_opens() {
        let answer = watch::Sender::new(Permission::Undecided);
        let mut camera = camera(&answer, DeviceId::OfTheSystem);
        camera.choose(second());
        assert_eq!(camera.chosen, second());
        // macOS is still asking.
        camera.switch(true);
        camera.choose(DeviceId::OfTheSystem);
        camera.choose(second());
        answer.send_replace(Permission::Granted);
        camera.step().await;
        assert_eq!((camera.state(), &camera.chosen), (Camera::On, &second()));
    }
}
