//! Players that play nothing. A test says what happens to them, and sees what somebody wanted of them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use clowdermeet_desktop::backend::FileOf;
use clowdermeet_desktop::call::pixels::PixelBuffer;
use clowdermeet_desktop::playback::{MakePlayer, Opening, PlayState, Playback, Player, SoundSink};
use tokio::sync::watch;

#[derive(Default)]
pub struct FakePlayers {
    /// Every one that was opened, also those that are gone.
    pub opened: RefCell<Vec<Rc<FakePlayer>>>,
}

pub struct FakePlayer {
    pub of: FileOf,
    /// Where its sound goes during a call.
    pub sound: Option<std::sync::Arc<dyn SoundSink>>,
    pub mute: bool,
    pub playback: watch::Sender<Playback>,
    /// Each place to which somebody went, in seconds.
    pub places: RefCell<Vec<f64>>,
    pub picture: RefCell<Option<PixelBuffer>>,
    is_there: Cell<bool>,
}

/// What the app holds. Dropping it ends the player.
struct Held(Rc<FakePlayer>);

impl FakePlayers {
    pub fn new() -> Rc<Self> {
        Rc::default()
    }

    /// Each plays at once.
    pub fn make(self: &Rc<Self>) -> MakePlayer {
        let players = self.clone();
        Rc::new(move |opening: Opening| {
            let player = Rc::new(FakePlayer {
                of: opening.of,
                sound: opening.sound,
                mute: opening.mute,
                playback: watch::Sender::new(Playback {
                    state: PlayState::Playing,
                    at: 0.,
                    length: Some(opening.seconds),
                }),
                places: Default::default(),
                picture: Default::default(),
                is_there: Cell::new(true),
            });
            players.opened.borrow_mut().push(player.clone());
            Rc::new(Held(player))
        })
    }

    /// The one that was opened last, if it is still there.
    pub fn present(&self) -> Option<Rc<FakePlayer>> {
        let last = self.opened.borrow().last().cloned();
        last.filter(|player| player.is_there())
    }
}

impl FakePlayer {
    /// False once nobody holds it any more.
    pub fn is_there(&self) -> bool {
        self.is_there.get()
    }

    pub fn set_state(&self, state: PlayState) {
        self.playback.send_modify(|playback| playback.state = state);
    }

    /// Plays on until this second. During a call its sound arrives there.
    pub fn play_until(&self, second: f64) {
        self.playback.send_modify(|playback| playback.at = second);
        if let Some(sound) = self.sound.as_ref().filter(|_| self.is_there()) {
            sound.push(&[0; 480], 48_000, 1);
        }
    }
}

impl Player for Held {
    fn watch(&self) -> watch::Receiver<Playback> {
        self.0.playback.subscribe()
    }

    fn play(&self) {
        if self.0.playback.borrow().state == PlayState::Ended {
            self.go_to(0.);
        }
        self.0.set_state(PlayState::Playing);
    }

    fn pause(&self) {
        self.0.set_state(PlayState::Paused);
    }

    fn go_to(&self, second: f64) {
        self.0.places.borrow_mut().push(second);
        self.0.playback.send_modify(|playback| {
            playback.at = second;
            if playback.state == PlayState::Ended {
                playback.state = PlayState::Paused;
            }
        });
    }

    fn picture(&self) -> Option<PixelBuffer> {
        self.0.picture.borrow_mut().take()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.0.is_there.set(false);
    }
}

/// Counts what arrives, in place of the speakers of a call.
#[derive(Default)]
pub struct Heard(AtomicUsize);

impl Heard {
    pub fn samples(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

impl SoundSink for Heard {
    fn push(&self, samples: &[i16], _: u32, _: u32) {
        self.0.fetch_add(samples.len(), Ordering::Relaxed);
    }
}
