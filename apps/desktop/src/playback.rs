//! Playing the recordings. What plays them stands behind a trait, so that the tests need no sound and no macOS.

pub mod loader;
pub mod sound;
pub mod system;

use std::rc::Rc;
use std::sync::Arc;

use clowdermeet_protocol::RecordingFile;
use gpui_kit::AsyncApp;
use tokio::sync::watch;

use crate::backend::{Backend, FileOf};
use crate::call::pixels::PixelBuffer;

/// Plays one file. Dropping it ends that: nothing is heard, shown or asked for any more.
pub trait Player {
    fn watch(&self) -> watch::Receiver<Playback>;
    /// After the end it begins again at the start.
    fn play(&self);
    fn pause(&self);
    /// In seconds from the beginning. After the end it stands still there, and `play` goes on from it.
    fn go_to(&self, second: f64);
    /// The picture for now, if there is a new one.
    fn picture(&self) -> Option<PixelBuffer>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playback {
    pub state: PlayState,
    /// In seconds.
    pub at: f64,
    /// None until the file has told it.
    pub length: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    /// It plays as soon as it can.
    Opening,
    Playing,
    Paused,
    Ended,
    /// It cannot be played, or not to its end. It stays like this.
    Failed,
}

/// Where the sound of a recording goes during a call.
pub trait SoundSink: Send + Sync {
    /// The samples of all channels in turn. Comes from a thread that must not wait.
    fn push(&self, samples: &[i16], rate: u32, channels: u32);
}

/// What to play.
pub struct Opening {
    /// Where the bytes come from.
    pub backend: Rc<dyn Backend>,
    pub of: FileOf,
    /// As the server lists it.
    pub file: RecordingFile,
    /// How long the recording was. Counts until the file tells its own length.
    pub seconds: f64,
    /// The one of the call that is going on.
    pub sound: Option<Arc<dyn SoundSink>>,
    /// The player itself makes no sound. So it is during a call, also if that has no place for the sound.
    pub mute: bool,
    /// Runs what the player does beside the UI.
    pub app: AsyncApp,
}

/// Opens a player that begins at once.
pub type MakePlayer = Rc<dyn Fn(Opening) -> Rc<dyn Player>>;
