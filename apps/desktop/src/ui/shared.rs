//! What all screens share.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use clowdermeet_protocol::RecordingFile;
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Task, WindowId};

use super::account::Login;
use super::outside::Outside;
use super::toast::Toast;
use crate::api::Failure;
use crate::backend::{Backend, FileOf};
use crate::call::DeviceChoice;
use crate::playback::{Opening, Player, SoundSink};
use crate::saving::Savings;

/// How long quitting waits at most until the others can see that we are gone. gpui itself waits for 200 ms, too short
/// while a join is under way: whoever has been let in by then would stay in the room for another 20 s.
pub const GOODBYE: Duration = Duration::from_secs(2);

/// The same in every window of the app, but for `toast`.
#[derive(Clone)]
pub struct Shared {
    pub backend: Rc<dyn Backend>,
    pub outside: Outside,
    pub login: Entity<Login>,
    pub savings: Entity<Savings>,
    pub calls: Entity<Calls>,
    pub(super) asides: Entity<Asides>,
    /// Of this window: `AppView` gives each its own. The screen that is there draws it.
    pub(super) toast: Entity<Toast>,
}

impl Shared {
    /// Once for the app. It also says goodbye to the others when the app quits.
    pub fn new(backend: Rc<dyn Backend>, outside: Outside, cx: &mut App) -> Self {
        let login = cx.new(|cx| Login::new(backend.clone(), outside.clone(), cx));
        let savings = cx.new(|_| Savings::new(backend.clone(), outside.clone()));
        // The hook of the app and not of a window. The last one is already gone when the app quits.
        let calls = backend.clone();
        App::on_app_quit(cx, move |cx| {
            let goodbye = cx
                .foreground_executor()
                .block_with_timeout(GOODBYE, calls.leave());
            if goodbye.is_err() {
                tracing::warn!("quit before the others could see it");
            }
            std::future::ready(())
        })
        .detach();
        Self {
            backend,
            outside,
            login,
            savings,
            calls: cx.new(|_| Calls::default()),
            asides: cx.new(|_| Asides::default()),
            toast: cx.new(|_| Toast::new()),
        }
    }

    /// Opens a page of the web client in the browser, for what this app does not do itself.
    pub(super) fn open_on_the_web(
        &self,
        path: &'static str,
        cx: &mut App,
    ) -> Task<Result<(), Failure>> {
        let answer = self.backend.web_address();
        let browse = self.outside.browse.clone();
        cx.spawn(async move |cx| {
            let mut address = answer.await?;
            address.set_path(path);
            cx.update(|cx| browse("page", &address, cx));
            Ok(())
        })
    }

    /// Plays a file from its beginning. During a call it is heard through that, and otherwise on the speakers, if
    /// anything may be heard there.
    /// `seconds` is how long the recording was.
    pub fn play(&self, of: FileOf, file: RecordingFile, seconds: f64, cx: &App) -> Rc<dyn Player> {
        let calls = self.calls.read(cx);
        (self.outside.players)(Opening {
            backend: self.backend.clone(),
            of,
            file,
            seconds,
            sound: calls.sound(),
            mute: calls.is_on() || !self.outside.aloud,
            app: cx.to_async(),
        })
    }
}

/// Which windows have one of the pages on which somebody gets a login by proving their address: `Go::Register` and
/// `Go::Forgot`. Nobody needs two of them.
#[derive(Default)]
pub(super) struct Asides {
    /// The one that has it since the shortest time is the last.
    windows: Vec<WindowId>,
    /// A window for one is on its way, and has nothing in it yet.
    is_opening: bool,
}

impl Asides {
    pub fn claim(&mut self, window: WindowId) {
        self.release(window);
        self.windows.push(window);
    }

    pub fn release(&mut self, window: WindowId) {
        self.windows.retain(|one| *one != window);
    }

    pub fn has(&self, window: WindowId) -> bool {
        self.windows.contains(&window)
    }

    pub fn last(&self) -> Option<WindowId> {
        self.windows.last().copied()
    }

    /// False if somebody else does it already.
    pub fn begin_to_open(&mut self) -> bool {
        !std::mem::replace(&mut self.is_opening, true)
    }

    pub fn opened(&mut self) {
        self.is_opening = false;
    }
}

/// Which window has the call. There is one at a time, and it begins with joining.
#[derive(Default)]
pub struct Calls {
    window: Option<WindowId>,
    /// None while somebody is still joining, or coming back.
    call: Option<Call>,
    /// What was chosen last. It counts until the app quits, and never for the next day.
    pub devices: DeviceChoice,
}

struct Call {
    sound: Option<Arc<dyn SoundSink>>,
}

impl Calls {
    /// Another window has one, so this one cannot join.
    pub fn is_elsewhere(&self, window: WindowId) -> bool {
        self.window.is_some_and(|other| other != window)
    }

    /// For joining and for coming back. False if another window was first.
    pub fn claim(&mut self, window: WindowId, cx: &mut Context<Self>) -> bool {
        if self.is_elsewhere(window) {
            return false;
        }
        if self.window.is_none() {
            self.window = Some(window);
            cx.notify();
        }
        true
    }

    /// They are in it. A recording that somebody plays from now on goes to `sound`.
    pub fn begin(
        &mut self,
        window: WindowId,
        sound: Option<Arc<dyn SoundSink>>,
        cx: &mut Context<Self>,
    ) {
        self.window = Some(window);
        self.call = Some(Call { sound });
        cx.notify();
    }

    /// The call of this window is over, or has not come about. Whatever was playing through it has to pause: observe
    /// this entity.
    pub fn release(&mut self, window: WindowId, cx: &mut Context<Self>) {
        if self.window == Some(window) {
            self.window = None;
            self.call = None;
            cx.notify();
        }
    }

    /// Somebody is in a call.
    pub fn is_on(&self) -> bool {
        self.call.is_some()
    }

    pub fn sound(&self) -> Option<Arc<dyn SoundSink>> {
        self.call.as_ref()?.sound.clone()
    }
}
