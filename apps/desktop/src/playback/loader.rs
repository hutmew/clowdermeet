//! Hands the bytes of a recording to macOS, and never far ahead of what is playing. `AVPlayer` takes whatever it gets, as
//! fast as it comes. A long recording would be in memory after a moment, and it would be of no use any more that the
//! server looks all the time whether somebody may still have the file.

mod delegate;
mod index;

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use gpui_kit::{BackgroundExecutor, Task};
use tokio::sync::{OnceCell, watch};

pub use self::delegate::Delegate;
pub use self::index::AHEAD;
use self::index::Index;
use crate::api::{Failure, FileStream};

/// How long an answer of the server may wait for us. Some proxies end a connection on which nothing happens, and
/// whoever goes on after a long pause is looked at anew.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// Before macOS plays anything it looks here and there what kind of file it is. For a WAV that is the last 128 bytes, and
/// from 1.3 GB on a place in the middle, where another kind of file would have its second part. It takes whole blocks of
/// 64 KB for it. So until something plays every question gets this much, wherever it begins.
pub const GLANCE: u64 = 128 * 1024;

/// Asks for a part of the file.
pub type Fetch =
    Arc<dyn Fn(Range<u64>) -> BoxFuture<'static, Result<FileStream, Failure>> + Send + Sync>;

/// Of whoever has asked for a part of the file.
pub trait Answer: Send + 'static {
    /// The next bytes.
    fn give(&mut self, bytes: Vec<u8>);
    /// Nothing comes any more, because this was all or because of a failure.
    fn end(self, is_whole: bool);
}

/// Reads one file for one player. All clones are the same one.
#[derive(Clone)]
pub struct Loader(Arc<Inner>);

struct Inner {
    source: Source,
    seconds: f64,
    index: OnceCell<Index>,
    /// In seconds. None while macOS still opens the file.
    place: watch::Sender<Option<f64>>,
    failure: watch::Sender<Option<Failure>>,
    executor: BackgroundExecutor,
}

struct Source {
    size: u64,
    fetch: Fetch,
}

impl Loader {
    /// `size` and `seconds` are as the server lists them.
    pub fn new(fetch: Fetch, size: u64, seconds: f64, executor: BackgroundExecutor) -> Self {
        Self(Arc::new(Inner {
            source: Source { size, fetch },
            seconds,
            index: OnceCell::new(),
            place: watch::Sender::new(None),
            failure: watch::Sender::new(None),
            executor,
        }))
    }

    pub fn size(&self) -> u64 {
        self.0.source.size
    }

    /// Tells what is playing, or where somebody has gone. Until then nothing but the first `AHEAD` and a `GLANCE` for each
    /// question is read.
    pub fn set_place(&self, second: f64) {
        self.0.place.send_if_modified(|place| {
            let is_new = *place != Some(second);
            *place = Some(second);
            is_new
        });
    }

    /// Dropping the task gives up.
    pub fn answer(&self, part: Range<u64>, mut to: impl Answer) -> Task<()> {
        let inner = self.0.clone();
        self.0.executor.spawn(async move {
            let read = inner.read(part, &mut to).await;
            to.end(read.is_ok());
            if let Err(failure) = read {
                inner.failure.send_replace(Some(failure));
            }
        })
    }

    /// Why some of the file is missing. macOS says nothing about it, it only stands still.
    pub fn failure(&self) -> Option<Failure> {
        self.0.failure.borrow().clone()
    }
}

impl Inner {
    async fn read(&self, part: Range<u64>, to: &mut impl Answer) -> Result<(), Failure> {
        let index = Index::read(&self.source, self.seconds);
        let index = self.index.get_or_try_init(|| index).await?;
        let mut place = self.place.subscribe();
        let glance = part.start.saturating_add(GLANCE);
        let reach = |at, place: Option<f64>| match place {
            Some(second) => index.reach(at, second),
            None => index.reach(at, 0.).max(glance),
        };
        let mut at = part.start;
        let mut pieces: Option<Pieces> = None;
        while at < part.end {
            if pieces.is_none()
                && let Some(known) = index.known(at)
            {
                let length = known.len().min((part.end - at) as usize);
                to.give(known[..length].to_vec());
                at += length as u64;
                continue;
            }
            let end = reach(at, *place.borrow_and_update());
            if end <= at {
                let is_near = |place| reach(at, place) > at;
                self.hold(&mut pieces, &mut place, is_near).await;
                continue;
            }
            let pieces = match &mut pieces {
                Some(pieces) => pieces,
                None => pieces.insert(self.source.pieces(at..part.end).await?),
            };
            let bytes = pieces.next(end.min(part.end) - at).await?;
            at += bytes.len() as u64;
            to.give(bytes);
        }
        Ok(())
    }

    /// Waits until the player has come so far. What has been on its way for too long by then is given up.
    async fn hold(
        &self,
        pieces: &mut Option<Pieces>,
        place: &mut watch::Receiver<Option<f64>>,
        is_near: impl Fn(Option<f64>) -> bool,
    ) {
        {
            let near = place.wait_for(|place| is_near(*place));
            tokio::select! {
                biased;
                _ = near => return,
                () = self.executor.timer(PATIENCE), if pieces.is_some() => {}
            }
        }
        *pieces = None;
        // The sender is ours, so this does not end without a place.
        let _ = place.wait_for(|place| is_near(*place)).await;
    }
}

impl Source {
    async fn pieces(&self, part: Range<u64>) -> Result<Pieces, Failure> {
        let stream = (self.fetch)(part).await?;
        Ok(Pieces {
            stream,
            rest: Vec::new(),
        })
    }

    async fn whole(&self, part: Range<u64>) -> Result<Vec<u8>, Failure> {
        let mut stream = (self.fetch)(part).await?;
        let mut bytes = Vec::new();
        while let Some(piece) = stream.next().await {
            bytes.extend(piece?);
        }
        Ok(bytes)
    }
}

struct Pieces {
    stream: FileStream,
    /// Of a piece that was longer than what may be given.
    rest: Vec<u8>,
}

impl Pieces {
    /// `most` is no more than what is missing.
    async fn next(&mut self, most: u64) -> Result<Vec<u8>, Failure> {
        let mut bytes = std::mem::take(&mut self.rest);
        while bytes.is_empty() {
            let piece = self.stream.next().await;
            bytes = piece.unwrap_or(Err(Failure::Unreachable))?;
        }
        if (bytes.len() as u64) > most {
            self.rest = bytes.split_off(most as usize);
        }
        Ok(bytes)
    }
}
