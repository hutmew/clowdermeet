//! The window: first the lobby, then the room.

pub mod assistant;
mod backdrop;
pub mod button;
pub mod captions;
mod clause;
mod field;
pub mod frame;
pub mod icon;
pub mod lobby;
pub mod menu;
pub mod notes;
pub mod parts;
pub mod popup;
pub mod recording;
pub mod room;
mod space;
mod text;
pub mod theme;
mod toast;
mod video;

use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::Role;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Subscription, Window};

use crate::backend::{Backend, Joined};
use crate::call::EndReason;
use assistant::Assistant;
use lobby::{Lobby, LobbyEvent, Prefill};
use room::{RoomEvent, RoomView};

/// How long quitting waits at most until the others can see that we are gone. gpui itself waits for
/// 200 ms, too short while a join is under way: whoever has been let in by then would stay in the room
/// for another 20 s.
pub const GOODBYE: Duration = Duration::from_secs(2);

pub struct Meeting {
    backend: Rc<dyn Backend>,
    screen: Screen,
    /// Link and name of the last call, to make coming back easy.
    last: Option<(String, String)>,
    _screen_events: Subscription,
}

enum Screen {
    Lobby(Entity<Lobby>),
    Room(Entity<RoomView>),
}

impl Meeting {
    pub fn new(
        backend: Rc<dyn Backend>,
        prefill: Prefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (screen, events) = Self::open_lobby(&backend, prefill, window, cx);
        // The hook of the app and not of this view, which is already gone when the app quits because
        // its window was closed.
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
            screen,
            last: None,
            _screen_events: events,
        }
    }

    fn open_lobby(
        backend: &Rc<dyn Backend>,
        prefill: Prefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Screen, Subscription) {
        let lobby = cx.new(|cx| Lobby::new(backend.clone(), prefill, window, cx));
        let events = cx.subscribe_in(&lobby, window, |this, lobby, event, window, cx| {
            let LobbyEvent::Joined(joined) = event;
            if let Some(joined) = joined.take() {
                let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
                let lobby = lobby.read(cx);
                this.last = Some((text(lobby.link_input()), text(lobby.name_input())));
                let assistant = lobby.assistant().cloned();
                this.enter_room(joined, assistant, window, cx);
            }
        });
        (Screen::Lobby(lobby), events)
    }

    fn enter_room(
        &mut self,
        joined: Joined,
        assistant: Option<Assistant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let backend = self.backend.clone();
        let room = cx.new(|cx| RoomView::new(backend, joined, assistant, window, cx));
        self._screen_events = cx.subscribe_in(&room, window, |this, room, event, window, cx| {
            let RoomEvent::Ended(reason) = event;
            let (link, name) = this.last.take().unzip();
            let prefill = Prefill {
                link,
                name,
                join_when_ready: false,
                lost: (*reason == EndReason::ConnectionLost).then(|| room.read(cx).lost_call()),
                ended: Some(*reason),
                assistant: room.read(cx).assistant().cloned(),
            };
            (this.screen, this._screen_events) =
                Self::open_lobby(&this.backend, prefill, window, cx);
            cx.notify();
        });
        self.screen = Screen::Room(room);
        cx.notify();
    }
}

impl Render for Meeting {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        theme::page().map(|page| match &self.screen {
            Screen::Lobby(lobby) => page.child(lobby.clone()),
            Screen::Room(room) => page.child(room.clone()),
        })
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Host => "ホスト",
        Role::CoHost => "共同ホスト",
        Role::Guest => "ゲスト",
    }
}
