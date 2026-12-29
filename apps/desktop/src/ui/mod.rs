//! The windows of the app: the pages for whoever is logged in, the way into a call, and the call.

pub mod account;
pub mod accounts;
pub mod assistant;
mod backdrop;
pub mod button;
pub mod captions;
pub mod choice;
mod clause;
pub mod create;
pub mod dates;
pub mod devices;
pub mod dialog;
pub mod ended;
pub mod field;
pub mod files;
pub mod forgot;
mod frame;
mod gate;
mod go;
pub mod home;
pub mod icon;
pub mod link;
pub mod login_page;
pub mod meeting;
pub mod menu;
pub mod notes;
pub mod outside;
pub mod own_settings;
mod page;
mod page_state;
pub mod parts;
mod pasted;
mod people_picker;
pub mod player;
pub mod popup;
pub mod prejoin;
pub mod recording;
pub mod records;
pub mod register;
pub mod returning;
pub mod room;
pub mod secret;
pub mod server;
pub mod services;
mod settings;
pub mod shared;
mod space;
mod text;
pub mod theme;
mod toast;
pub mod transcript;
mod video;
pub mod words;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyView, AnyWindowHandle, App, Bounds, Context, Entity, EventEmitter, Subscription, Task,
    Window, WindowBounds, WindowId, WindowOptions,
};

use crate::call::EndReason;
use crate::saving::SavingEvent;
use ended::Ended;
pub use frame::first_size;
use frame::{Frame, least_size, titlebar};
use gate::{Gate, Wanted};
pub use go::{Ending, Entered, First, Go, Pace, Prefill};
use link::LinkPage;
use prejoin::Prejoin;
use records::{Records, RecordsFrom};
use returning::Returning;
use room::RoomView;
use shared::Shared;
use toast::Toast;

/// Opens a window that begins with this: see `AppView::new`.
pub fn open(
    shared: Shared,
    start: impl Into<First>,
    cx: &mut App,
) -> Task<anyhow::Result<Entity<AppView>>> {
    let start = start.into();
    let in_sight = shared.outside.in_sight;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            first_size(),
            cx,
        ))),
        window_min_size: Some(least_size()),
        show: in_sight,
        focus: in_sight,
        titlebar: Some(titlebar("clowdermeet")),
        ..Default::default()
    };
    let opening = gpui_kit::open_window(options, cx, |window, cx| {
        let app = cx.new(|cx| AppView::new(shared, start, window, cx));
        cx.new(|_| Frame::new(app))
    });
    if in_sight {
        // A window behind other windows gets no frames, so nothing would be drawn.
        cx.activate(true);
    }
    cx.spawn(async move |cx| {
        let (_, frame) = opening.await?;
        Ok(cx.update(|cx| frame.read(cx).page().clone()))
    })
}

/// Everything in one window, below the title bar.
pub struct AppView {
    shared: Shared,
    window: WindowId,
    screen: AnyView,
    in_call: bool,
    /// From the command line, for whoever has no account with a name.
    name: Option<String>,
    _goes: Subscription,
    _savings: Subscription,
}

impl AppView {
    pub fn new(
        shared: Shared,
        start: impl Into<First>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // A window that is closed has no call any more.
        cx.on_release(|this, cx| {
            let window = this.window;
            this.shared
                .calls
                .update(cx, |calls, cx| calls.release(window, cx));
        })
        .detach();
        let shared = Shared {
            toast: cx.new(|_| Toast::new()),
            ..shared
        };
        // What becomes of a file that is being saved, also when the list is no longer there.
        let savings = cx.subscribe(&shared.savings, |this, _, event, cx| {
            let text = match event {
                SavingEvent::Saved(_) => words::records::SAVED,
                SavingEvent::Failed(_) => words::records::NOT_SAVED,
            };
            let toast = &this.shared.toast;
            toast.update(cx, |toast, cx| toast.say(text, cx));
        });
        let start = start.into();
        let name = match &start {
            First::Prefill(prefill) => prefill.name.clone(),
            First::Register | First::Forgot => None,
        };
        let mut view = Self {
            shared,
            window: window.window_handle().window_id(),
            screen: cx.new(|_| gpui_kit::Empty).into(),
            in_call: false,
            name,
            _goes: Subscription::new(|| {}),
            _savings: savings,
        };
        let email = String::new();
        match start {
            First::Prefill(prefill) if prefill.link.is_empty() => view.go(Go::Home, window, cx),
            First::Prefill(prefill) => view.go(Go::Prejoin(prefill), window, cx),
            First::Register => {
                let link = None;
                view.begin_aside(&Go::Register { link, email }, window, cx);
            }
            First::Forgot => view.begin_aside(&Go::Forgot { email }, window, cx),
        }
        view
    }

    /// One of the pages that lead to a login, and after it the first page.
    fn begin_aside(&mut self, go: &Go, window: &mut Window, cx: &mut Context<Self>) {
        let shared = self.shared.clone();
        let gate = cx.new(|cx| {
            let mut gate = Gate::new(Wanted::Home, shared, window, cx);
            gate.go(go, window, cx);
            gate
        });
        self.show(gate, window, cx);
    }

    fn go(&mut self, go: Go, window: &mut Window, cx: &mut Context<Self>) {
        let shared = self.shared.clone();
        match go {
            Go::Home if self.in_call => self.open_beside(cx),
            Go::Home if !shared.login.read(cx).is_offered() => self.go(Go::Link, window, cx),
            Go::Home => self.open_gate(Wanted::Home, window, cx),
            Go::Link => {
                let link = cx.new(|cx| LinkPage::new(shared, window, cx));
                self.show(link, window, cx);
            }
            Go::Create => self.open_gate(Wanted::Create, window, cx),
            Go::Meeting { meeting, is_new } => {
                let room = meeting.room_id.clone();
                let known = Some((meeting, is_new));
                self.open_gate(Wanted::Meeting { room, known }, window, cx);
            }
            Go::Records(room) => self.open_gate(Wanted::Records(room), window, cx),
            Go::RecordsAfterCall(ending) => {
                self.say_no_more(cx);
                let from = RecordsFrom::Call(ending);
                let records = cx.new(|cx| Records::new(from, shared, window, cx));
                self.show(records, window, cx);
            }
            Go::Transcript { ending, recording } => {
                self.say_no_more(cx);
                let from = RecordsFrom::Call(ending);
                let records = cx.new(|cx| {
                    let mut records = Records::new(from, shared, window, cx);
                    records.read(recording, window, cx);
                    records
                });
                self.show(records, window, cx);
            }
            Go::Settings => self.open_gate(Wanted::Settings, window, cx),
            Go::Accounts => self.open_gate(Wanted::Accounts, window, cx),
            Go::Server => self.open_gate(Wanted::Server, window, cx),
            // Every other page has a `Gate` around it, which does not let these three out.
            Go::Register { .. } => self.open_aside(First::Register, cx),
            Go::Forgot { .. } => self.open_aside(First::Forgot, cx),
            Go::LogIn => self.go(Go::Home, window, cx),
            Go::LogOut => {
                // The next page is there because of this, so it does not have to ask for a login.
                shared.login.update(cx, |login, cx| login.log_out(cx));
                self.go(Go::Home, window, cx);
            }
            Go::Prejoin(prefill) => self.come_in(*prefill, window, cx),
            Go::Joined(entered) => {
                if let Some(entered) = entered.take() {
                    let room = cx.new(|cx| RoomView::new(entered, shared, window, cx));
                    self.stand(room, window, cx);
                    self.in_call = true;
                }
            }
            Go::Ended(ending) => {
                if ending.reason == EndReason::ConnectionLost && self.has_place(&ending.again) {
                    self.come_in(ending.again.clone(), window, cx);
                } else {
                    self.say_no_more(cx);
                    let ended = cx.new(|cx| Ended::new(ending, shared, window, cx));
                    self.show(ended, window, cx);
                }
            }
        }
    }

    /// The words that are still there belong to the page before.
    fn say_no_more(&self, cx: &mut Context<Self>) {
        self.shared.toast.update(cx, Toast::clear);
    }

    /// They were in the call a short while ago.
    fn has_place(&self, prefill: &Prefill) -> bool {
        let stay = prefill.lost.as_ref().and_then(|lost| lost.stay);
        stay.is_some_and(|stay| !stay.is_over((self.shared.outside.now)()))
    }

    fn come_in(&mut self, mut prefill: Prefill, window: &mut Window, cx: &mut Context<Self>) {
        let shared = self.shared.clone();
        let own_window = self.window;
        let comes_back = self.has_place(&prefill)
            && shared
                .calls
                .update(cx, |calls, cx| calls.claim(own_window, cx));
        if comes_back {
            let returning = cx.new(|cx| Returning::new(prefill, shared, window, cx));
            self.stand(returning, window, cx);
        } else {
            if shared.login.read(cx).name().is_none() {
                prefill.name = prefill.name.or_else(|| self.name.clone());
            }
            let prejoin = cx.new(|cx| Prejoin::new(prefill, shared, window, cx));
            self.show(prejoin, window, cx);
        }
    }

    fn open_gate(&mut self, wanted: Wanted, window: &mut Window, cx: &mut Context<Self>) {
        let shared = self.shared.clone();
        let gate = cx.new(|cx| Gate::new(wanted, shared, window, cx));
        self.show(gate, window, cx);
    }

    /// For every screen that has no call.
    fn show<Screen: Render + EventEmitter<Go>>(
        &mut self,
        screen: Entity<Screen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own_window = self.window;
        self.shared
            .calls
            .update(cx, |calls, cx| calls.release(own_window, cx));
        self.stand(screen, window, cx);
    }

    fn stand<Screen: Render + EventEmitter<Go>>(
        &mut self,
        screen: Entity<Screen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._goes = cx.subscribe_in(&screen, window, |this, _, go, window, cx| {
            this.go(go.clone(), window, cx);
        });
        self.screen = screen.into();
        self.in_call = false;
        cx.notify();
    }

    /// Everything outside the call works in the other window. The call goes on in this one.
    fn open_beside(&self, cx: &mut Context<Self>) {
        let mut windows = cx.windows().into_iter();
        let asides = self.shared.asides.read(cx);
        let other = windows.find(|other| {
            let window = other.window_id();
            // Somebody is about to get a login there, and that is not the first page.
            window != self.window && !asides.has(window)
        });
        let Some(other) = other else {
            let start = Prefill {
                name: self.name.clone(),
                ..Prefill::default()
            };
            return open(self.shared.clone(), start, cx).detach_and_log_err(cx);
        };
        self.bring_to_front(other, cx);
    }

    /// Somebody wants an account, or a new password, in a dialog over the page before joining or over the call. Nothing
    /// changes in this window.
    fn open_aside(&self, first: First, cx: &mut Context<Self>) {
        let asides = &self.shared.asides;
        if let Some(there) = asides.read(cx).last() {
            // As it is: something may be half typed in it.
            let mut windows = cx.windows().into_iter();
            if let Some(there) = windows.find(|other| other.window_id() == there) {
                self.bring_to_front(there, cx);
            }
            return;
        }
        if !asides.update(cx, |asides, _| asides.begin_to_open()) {
            return;
        }
        let asides = asides.clone();
        let opening = open(self.shared.clone(), first, cx);
        cx.spawn(async move |_, cx| {
            let opened = opening.await;
            cx.update(|cx| asides.update(cx, |asides, _| asides.opened()));
            opened.map(drop)
        })
        .detach_and_log_err(cx);
    }

    fn bring_to_front(&self, window: AnyWindowHandle, cx: &mut Context<Self>) {
        if self.shared.outside.in_sight {
            // Not while this window is still being worked on.
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            });
        }
    }
}

impl Render for AppView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        theme::page().child(self.screen.clone())
    }
}
