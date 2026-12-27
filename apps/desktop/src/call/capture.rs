//! What the camera and the shared screen have in common: a thread that captures for as long as somebody wants it, and our
//! own pictures on their way to the window.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use tokio::sync::{oneshot, watch};

use super::pixels::{Copier, PixelBuffer};
use super::{MediaFailure, Picture, PictureMeter, VideoFeed};

/// How long our own pictures count as seen after the window has painted one. Meanwhile each of them is copied, and
/// otherwise one in this time, so that a picture that comes into sight is no older.
const SEEN_FOR: Duration = Duration::from_secs(1);

/// Something that captures pictures on a thread of its own. Dropping it ends that.
pub struct Capture {
    progress: watch::Receiver<Progress>,
    /// Dropping it is enough.
    stop: mpsc::Sender<()>,
    over: oneshot::Receiver<()>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Progress {
    Opening,
    Running,
    /// Also when it ran before.
    Failed(MediaFailure),
}

/// The other end of a `Capture`, for whoever does the work.
pub struct CaptureEnd {
    progress: watch::Sender<Progress>,
    stop: mpsc::Receiver<()>,
}

impl Capture {
    /// It is over as soon as `work` returns.
    pub fn start(name: &str, work: impl FnOnce(&CaptureEnd) + Send + 'static) -> Self {
        let (progress, shown) = watch::channel(Progress::Opening);
        let (stop, stopped) = mpsc::channel();
        let (is_over, over) = oneshot::channel();
        let end = CaptureEnd {
            progress,
            stop: stopped,
        };
        let thread = std::thread::Builder::new().name(name.into());
        let started = thread.spawn(move || {
            work(&end);
            drop(end);
            drop(is_over);
        });
        if let Err(error) = started {
            // Whoever waits for it hears of it, because the end is gone.
            tracing::error!(%error, "no thread for capturing");
        }
        Self {
            progress: shown,
            stop,
            over,
        }
    }

    /// Resolves with the first picture.
    pub async fn opened(&mut self) -> Result<(), MediaFailure> {
        let told = |progress: &Progress| *progress != Progress::Opening;
        match self.progress.wait_for(told).await.as_deref() {
            Ok(Progress::Failed(failure)) => Err(*failure),
            Ok(_) => Ok(()),
            Err(_) => Err(MediaFailure::Other),
        }
    }

    /// Resolves when it ends without anybody having wanted that.
    pub async fn failed(&mut self) -> MediaFailure {
        let has_failed = |progress: &Progress| matches!(progress, Progress::Failed(_));
        match self.progress.wait_for(has_failed).await.as_deref() {
            Ok(Progress::Failed(failure)) => *failure,
            _ => MediaFailure::Other,
        }
    }

    /// Resolves when the device is closed, so that somebody else can open it.
    pub async fn close(self) {
        drop(self.stop);
        let _ = self.over.await;
    }
}

impl CaptureEnd {
    /// Waits, and says whether somebody still wants the pictures. If nobody does, it returns at once.
    pub fn is_wanted_after(&self, pause: Duration) -> bool {
        self.stop.recv_timeout(pause) == Err(RecvTimeoutError::Timeout)
    }

    /// To be called for the first picture, and harmless for all others. The thread that this is given to may be another
    /// one than the one that waits.
    pub fn on_picture(&self) -> impl Fn() + Send + 'static {
        let progress = self.progress.clone();
        move || {
            progress.send_if_modified(|progress| {
                let is_first = *progress == Progress::Opening;
                if is_first {
                    *progress = Progress::Running;
                }
                is_first
            });
        }
    }

    pub fn is_running(&self) -> bool {
        *self.progress.borrow() == Progress::Running
    }

    pub fn fail(&self, failure: MediaFailure) {
        self.progress.send_replace(Progress::Failed(failure));
    }
}

/// Our own pictures on their way to the window. Each costs a copy, so there are hardly any while nobody sees them.
pub struct OwnPictures {
    pictures: watch::Sender<Option<Picture>>,
    meter: Arc<PictureMeter>,
    copier: Copier,
    number: u64,
    last_seen: Option<Instant>,
    last_copied: Option<Instant>,
}

impl OwnPictures {
    pub fn new(is_screen: bool) -> (Self, VideoFeed) {
        // The window takes another feed for another place to draw in, so each has a name of its own.
        static OPENED: AtomicU64 = AtomicU64::new(1);
        let (pictures, shown) = watch::channel(None);
        let meter = Arc::<PictureMeter>::default();
        let feed = VideoFeed {
            track: format!("own-{}", OPENED.fetch_add(1, Ordering::Relaxed)),
            is_screen,
            pictures: shown,
            meter: meter.clone(),
        };
        let own = Self {
            pictures,
            meter,
            copier: Copier::default(),
            number: 0,
            last_seen: None,
            last_copied: None,
        };
        (own, feed)
    }

    /// Shows what `copy` makes of the newest picture, if that is worth it.
    pub fn show(&mut self, copy: impl FnOnce(&mut Copier) -> anyhow::Result<PixelBuffer>) {
        if !self.is_worth_a_copy(Instant::now()) {
            return;
        }
        match copy(&mut self.copier) {
            Ok(pixels) => {
                self.number += 1;
                self.meter.decoded(true);
                let number = self.number;
                self.pictures.send_replace(Some(Picture { pixels, number }));
            }
            Err(error) => tracing::warn!(%error, "skipped an own picture"),
        }
    }

    fn is_worth_a_copy(&mut self, now: Instant) -> bool {
        if self.pictures.is_closed() {
            return false;
        }
        if self.meter.take_seen().is_some() {
            self.last_seen = Some(now);
        }
        let is_recent = |time: Option<Instant>| time.is_some_and(|time| now - time < SEEN_FOR);
        let is_worth_it = is_recent(self.last_seen) || !is_recent(self.last_copied);
        if is_worth_it {
            self.last_copied = Some(now);
        }
        is_worth_it
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_millis(5);

    #[tokio::test]
    async fn a_capture_runs_from_its_first_picture_until_nobody_wants_it() {
        let mut capture = Capture::start("test", |end| {
            let on_picture = end.on_picture();
            while end.is_wanted_after(SOON) {
                on_picture();
            }
        });
        assert_eq!(capture.opened().await, Ok(()));
        capture.close().await;
    }

    #[tokio::test]
    async fn a_capture_tells_why_it_did_not_open_or_did_not_last() {
        let mut denied = Capture::start("test", |end| end.fail(MediaFailure::Denied));
        assert_eq!(denied.opened().await, Err(MediaFailure::Denied));
        // It has ended by itself, and closing it is still fine.
        denied.close().await;

        let mut unplugged = Capture::start("test", |end| {
            end.on_picture()();
            end.is_wanted_after(SOON);
            end.fail(MediaFailure::NotFound);
        });
        assert_eq!(unplugged.failed().await, MediaFailure::NotFound);

        let mut silent = Capture::start("test", |_| {});
        assert_eq!(silent.opened().await, Err(MediaFailure::Other));
    }

    #[test]
    fn own_pictures_are_copied_while_somebody_sees_them_and_otherwise_once_a_second() {
        let (mut own, feed) = OwnPictures::new(false);
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        // The first comes into the window at once.
        assert!(own.is_worth_a_copy(after(0)));
        assert!(!own.is_worth_a_copy(after(33)));
        assert!(!own.is_worth_a_copy(after(990)));
        assert!(own.is_worth_a_copy(after(1000)));
        feed.meter.seen(320, 180);
        assert!(own.is_worth_a_copy(after(1033)));
        assert!(own.is_worth_a_copy(after(2000)));
        // Nobody has painted one for a second.
        assert!(!own.is_worth_a_copy(after(2050)));
        drop(feed);
        assert!(!own.is_worth_a_copy(after(9000)));
    }

    #[test]
    fn each_feed_of_our_own_has_another_name() {
        let ((_, one), (_, other)) = (OwnPictures::new(false), OwnPictures::new(true));
        assert_ne!(one, other);
        assert!(other.is_screen);
    }
}
