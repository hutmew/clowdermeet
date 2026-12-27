//! The player of macOS. It plays everything that a recording has, and brings its own decoders.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use block2::RcBlock;
use clowdermeet_protocol::RecordingFileKind;
use futures_util::FutureExt as _;
use gpui_kit::{AsyncApp, Task};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{AnyThread as _, MainThreadMarker};
use objc2_av_foundation::{
    AVAssetTrack, AVMediaTypeAudio, AVPlayer, AVPlayerItem, AVPlayerItemStatus,
    AVPlayerItemVideoOutput, AVPlayerTimeControlStatus, AVURLAsset,
};
use objc2_core_foundation::CFString;
use objc2_core_media::{CMPersistentTrackID, CMTime, CMTimeFlags, kCMTimeZero};
use objc2_core_video::{
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL};
use tokio::sync::{mpsc, oneshot, watch};

use super::loader::{Delegate, Fetch, Loader};
use super::sound::Tap;
use super::{MakePlayer, Opening, PlayState, Playback, Player, SoundSink};
use crate::api::{Failure, FileStream};
use crate::backend::{Backend, FileOf};
use crate::call::pixels::PixelBuffer;

/// How often we look what macOS does. Nobody sees a shorter time.
const LOOK: Duration = Duration::from_millis(100);

/// The end of a file may be told a little too late.
const ROUNDED: f64 = 0.3;

/// Parts of a second in the times for macOS.
const TIMES: i32 = 48_000;

/// macOS gives us the sound about 0.3 seconds before its place, so more than this is from another place.
const EARLIEST: f64 = 0.5;

pub fn players() -> MakePlayer {
    Rc::new(|opening| Rc::new(SystemPlayer::open(opening)))
}

pub struct SystemPlayer {
    inner: Rc<Inner>,
    _looking: Task<()>,
}

struct Inner {
    player: Retained<AVPlayer>,
    item: Retained<AVPlayerItem>,
    asset: Retained<AVURLAsset>,
    /// The asset itself does not keep it.
    delegate: Retained<Delegate>,
    loader: Loader,
    /// None for a file without pictures.
    output: Option<Retained<AVPlayerItemVideoOutput>>,
    tap: RefCell<Option<Tap>>,
    playback: watch::Sender<Playback>,
    /// macOS can go to a place from then on.
    is_ready: Cell<bool>,
    /// Where somebody wants to go, until it is there.
    going_to: Cell<Option<f64>>,
    on_the_way: Arc<AtomicUsize>,
}

impl SystemPlayer {
    pub fn open(opening: Opening) -> Self {
        let Opening {
            backend,
            of,
            file,
            seconds,
            sound,
            mute,
            app,
        } = opening;
        let main_thread = MainThreadMarker::new().expect("players are opened by the UI");
        let has_pictures = file.kind == RecordingFileKind::CompositeVideo;
        let content_type = match has_pictures {
            true => "public.mpeg-4",
            false => "com.microsoft.waveform-audio",
        };
        let fetch = fetch(backend, of, &app);
        let executor = app.background_executor().clone();
        let loader = Loader::new(fetch, file.size_bytes, seconds, executor);

        // Nobody but the delegate can do anything with this address.
        let address = NSURL::URLWithString(&NSString::from_str("clowdermeet-recording://file"));
        let address = address.expect("it is an address");
        // SAFETY: there are no options. All of this happens on the main thread.
        let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&address, None) };
        let delegate = Delegate::serve(&asset, loader.clone(), content_type);
        // SAFETY: as above.
        let (player, item) = unsafe {
            let player = AVPlayer::new(main_thread);
            player.setMuted(mute);
            // It cannot foresee anything about bytes that come from a loader. Instead `look` starts it again.
            player.setAutomaticallyWaitsToMinimizeStalling(false);
            (
                player,
                AVPlayerItem::playerItemWithAsset(&asset, main_thread),
            )
        };
        let output = has_pictures.then(|| {
            let output = pictures_for_drawing();
            // SAFETY: the output belongs to no other item.
            unsafe { item.addOutput(&output) };
            output
        });
        let opening = Playback {
            state: PlayState::Opening,
            at: 0.,
            length: None,
        };
        let inner = Rc::new(Inner {
            player,
            item,
            asset,
            delegate,
            loader,
            output,
            tap: Default::default(),
            playback: watch::Sender::new(opening),
            is_ready: Cell::new(false),
            going_to: Cell::new(None),
            on_the_way: Arc::default(),
        });
        let looking = app.spawn({
            let inner = inner.clone();
            async move |app| inner.run(sound, app).await
        });
        Self {
            inner,
            _looking: looking,
        }
    }

    /// How many seconds macOS has beyond the place that is playing.
    pub fn ahead(&self) -> f64 {
        self.inner.ahead()
    }

    pub fn is_mute(&self) -> bool {
        // SAFETY: the player lives on this thread.
        unsafe { self.inner.player.isMuted() }
    }

    /// At this very moment. `Playback` says it a few times a second.
    pub fn place(&self) -> f64 {
        self.inner.place()
    }
}

impl Player for SystemPlayer {
    fn watch(&self) -> watch::Receiver<Playback> {
        self.inner.playback.subscribe()
    }

    fn play(&self) {
        let state = match self.inner.state() {
            PlayState::Failed => return,
            PlayState::Ended => {
                self.go_to(0.);
                PlayState::Playing
            }
            _ if self.inner.is_ready.get() => PlayState::Playing,
            _ => PlayState::Opening,
        };
        self.inner.set_state(state);
        // SAFETY: the player lives on this thread.
        unsafe { self.inner.player.play() };
    }

    fn pause(&self) {
        if matches!(self.inner.state(), PlayState::Opening | PlayState::Playing) {
            self.inner.set_state(PlayState::Paused);
            // SAFETY: as above.
            unsafe { self.inner.player.pause() };
        }
    }

    fn go_to(&self, second: f64) {
        self.inner.go_to(second);
    }

    fn picture(&self) -> Option<PixelBuffer> {
        self.inner.picture()
    }
}

impl Drop for SystemPlayer {
    fn drop(&mut self) {
        self.inner.close();
    }
}

impl Inner {
    async fn run(self: Rc<Self>, sound: Option<Arc<dyn SoundSink>>, app: &mut AsyncApp) {
        if let Some(sink) = sound
            && let Some(track) = self.sound_track().await
        {
            match Tap::new(&self.item, track, sink) {
                Ok(tap) => *self.tap.borrow_mut() = Some(tap),
                Err(error) => tracing::warn!(%error, "a recording cannot be heard in the call"),
            }
        }
        // SAFETY: the item belongs to no other player, and this is the main thread.
        unsafe {
            self.player
                .replaceCurrentItemWithPlayerItem(Some(&self.item));
            if self.state() == PlayState::Opening {
                self.player.play();
            }
        }
        while self.state() != PlayState::Failed {
            self.look();
            app.background_executor().timer(LOOK).await;
        }
    }

    /// The first track with sound. None also if the file cannot be read, which `look` finds out.
    async fn sound_track(&self) -> Option<CMPersistentTrackID> {
        let (found, track) = oneshot::channel();
        let found = Mutex::new(Some(found));
        let told = RcBlock::new(move |tracks: *mut NSArray<AVAssetTrack>, _: *mut NSError| {
            // SAFETY: macOS gives us a list or null.
            let track = unsafe { tracks.as_ref() }.and_then(|tracks| tracks.firstObject());
            // SAFETY: the id of a track that is loaded never changes.
            let track = track.map(|track| unsafe { track.trackID() });
            let found = found.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(found) = found {
                let _ = found.send(track);
            }
        });
        // SAFETY: the block may be called from any thread.
        unsafe {
            let sound = AVMediaTypeAudio.expect("macOS has it");
            self.asset
                .loadTracksWithMediaType_completionHandler(sound, &told);
        }
        track.await.ok().flatten()
    }

    fn state(&self) -> PlayState {
        self.playback.borrow().state
    }

    fn set_state(&self, state: PlayState) {
        self.tell(|playback| playback.state = state);
    }

    fn tell(&self, change: impl FnOnce(&mut Playback)) {
        self.playback.send_if_modified(|playback| {
            let before = *playback;
            change(playback);
            *playback != before
        });
    }

    fn look(&self) {
        // SAFETY: this and everything below happens on the main thread.
        let (status, control) = unsafe { (self.item.status(), self.player.timeControlStatus()) };
        if self.loader.failure().is_some() || status == AVPlayerItemStatus::Failed {
            self.fail();
            return;
        }
        if status != AVPlayerItemStatus::ReadyToPlay {
            return;
        }
        let length = seconds(unsafe { self.item.duration() });
        if !self.is_ready.replace(true)
            && let Some(second) = self.going_to.get()
        {
            self.go_to(second.min(length.unwrap_or(second)));
        }
        if self.on_the_way.load(Ordering::Acquire) == 0 {
            self.going_to.set(None);
        }
        let at = self.going_to.get().unwrap_or_else(|| self.place());
        self.loader.set_place(at);
        let mut state = self.state();
        match (state, control) {
            (PlayState::Opening, AVPlayerTimeControlStatus::Playing) => state = PlayState::Playing,
            (PlayState::Opening | PlayState::Playing, AVPlayerTimeControlStatus::Paused)
                if self.going_to.get().is_none() =>
            {
                if length.is_some_and(|length| at + ROUNDED >= length) {
                    state = PlayState::Ended;
                } else {
                    // What there was has run out.
                    unsafe { self.player.play() };
                }
            }
            _ => {}
        }
        self.tell(|playback| *playback = Playback { state, at, length });
    }

    fn go_to(&self, second: f64) {
        let Playback { state, length, .. } = *self.playback.borrow();
        if state == PlayState::Failed {
            return;
        }
        let second = second.clamp(0., length.unwrap_or(f64::MAX));
        self.going_to.set(Some(second));
        self.tell(|playback| {
            playback.at = second;
            if state == PlayState::Ended {
                playback.state = PlayState::Paused;
            }
        });
        if self.is_ready.get() {
            self.seek(second);
        }
    }

    fn seek(&self, second: f64) {
        self.loader.set_place(second);
        self.on_the_way.fetch_add(1, Ordering::AcqRel);
        let on_the_way = self.on_the_way.clone();
        // Called for each, also for those that a later one has overtaken.
        let arrived = RcBlock::new(move |_: Bool| {
            on_the_way.fetch_sub(1, Ordering::AcqRel);
        });
        // SAFETY: the item is ready, and the block may be called from any thread.
        unsafe {
            self.player
                .seekToTime_toleranceBefore_toleranceAfter_completionHandler(
                    CMTime::with_seconds(second, TIMES),
                    kCMTimeZero,
                    kCMTimeZero,
                    &arrived,
                );
        }
    }

    fn picture(&self) -> Option<PixelBuffer> {
        let output = self.output.as_ref()?;
        let place = self.place();
        let is_playing = self.state() == PlayState::Playing;
        let heard = self.tap.borrow().as_ref().and_then(Tap::heard);
        let heard = heard.filter(|heard| is_playing && (place..place + EARLIEST).contains(heard));
        // SAFETY: on the main thread. The buffer is alive while we take a reference of our own.
        unsafe {
            let at = CMTime::with_seconds(heard.unwrap_or(place), TIMES);
            if !output.hasNewPixelBufferForItemTime(at) {
                return None;
            }
            let new = output.copyPixelBufferForItemTime_itemTimeForDisplay(at, ptr::null_mut())?;
            PixelBuffer::from_decoder(Retained::as_ptr(&new).cast_mut().cast())
        }
    }

    fn place(&self) -> f64 {
        // SAFETY: the player lives on this thread.
        seconds(unsafe { self.player.currentTime() }).unwrap_or(0.)
    }

    fn ahead(&self) -> f64 {
        // SAFETY: on the main thread. The values are time ranges.
        unsafe {
            let now = self.place();
            let ranges = self.item.loadedTimeRanges();
            let ranges = ranges.iter().filter_map(|range| {
                use objc2_av_foundation::NSValueAVFoundationExtensions as _;
                let range = range.CMTimeRangeValue();
                Some(seconds(range.start)?..=seconds(range.start.add(range.duration))?)
            });
            let here = ranges.filter(|range| range.contains(&now));
            here.fold(0., |most: f64, range| most.max(range.end() - now))
        }
    }

    fn fail(&self) {
        self.close();
        self.set_state(PlayState::Failed);
    }

    /// Nothing is heard, shown or asked for any more, from this moment on.
    fn close(&self) {
        self.tap.borrow_mut().take();
        self.delegate.close();
        // SAFETY: on the main thread, as always.
        unsafe {
            self.player.pause();
            self.player.replaceCurrentItemWithPlayerItem(None);
            self.item.setAudioMix(None);
            self.asset.cancelLoading();
        }
    }
}

/// None for the times that are no numbers, such as the length of a file that is not open yet.
fn seconds(time: CMTime) -> Option<f64> {
    let is_known = CMTimeFlags::Valid | CMTimeFlags::ImpliedValueFlagsMask;
    // SAFETY: it only computes.
    (time.flags & is_known == CMTimeFlags::Valid).then(|| unsafe { time.seconds() })
}

/// The backend is asked on the thread of the UI, and the loader reads on others.
fn fetch(backend: Rc<dyn Backend>, of: FileOf, app: &AsyncApp) -> Fetch {
    type Answer = oneshot::Sender<Result<FileStream, Failure>>;
    let (asking, mut asked) = mpsc::unbounded_channel::<(Range<u64>, Answer)>();
    app.spawn(async move |app| {
        while let Some((part, mut answer)) = asked.recv().await {
            if answer.is_closed() {
                continue;
            }
            let reply = backend.file(of.clone(), part);
            app.spawn(async move |_| {
                let reply = tokio::select! {
                    reply = reply => reply,
                    () = answer.closed() => return,
                };
                let _ = answer.send(reply);
            })
            .detach();
        }
    })
    .detach();
    Arc::new(move |part| {
        let (answer, answered) = oneshot::channel();
        let _ = asking.send((part, answer));
        async move { answered.await.unwrap_or(Err(Failure::Unreachable)) }.boxed()
    })
}

/// In the format that gpui draws.
fn pictures_for_drawing() -> Retained<AVPlayerItemVideoOutput> {
    let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
    let surface = NSDictionary::<NSString, AnyObject>::new();
    let metal = NSNumber::new_bool(true);
    // SAFETY: these are constants of CoreVideo, and the values have the documented types. A CFString is an NSString.
    unsafe {
        let keys = [
            kCVPixelBufferPixelFormatTypeKey,
            kCVPixelBufferIOSurfacePropertiesKey,
            kCVPixelBufferMetalCompatibilityKey,
        ]
        .map(|key| &*ptr::from_ref::<CFString>(key).cast::<NSString>());
        let values: [&AnyObject; 3] = [&format, &surface, &metal];
        let wanted = NSDictionary::from_slices(&keys, &values);
        AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
            AVPlayerItemVideoOutput::alloc(),
            Some(&wanted),
        )
    }
}
