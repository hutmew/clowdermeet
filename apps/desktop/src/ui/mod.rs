//! The window: the dashboard and its pages for whoever is logged in, the lobby, and the room.

pub mod account;
pub mod assistant;
mod backdrop;
pub mod button;
pub mod captions;
mod choice;
mod clause;
pub mod create;
mod dates;
mod dialog;
mod field;
pub mod frame;
pub mod home;
pub mod icon;
pub mod lobby;
mod meeting;
pub mod menu;
pub mod notes;
pub mod outside;
mod page;
pub mod parts;
mod people_picker;
pub mod popup;
pub mod recording;
pub mod room;
mod settings;
mod space;
mod text;
pub mod theme;
mod toast;
mod video;
pub mod words;

use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{ErrorCode, Meeting, Role};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Subscription, Window, div};

use crate::api::Failure;
use crate::backend::{Backend, Joined};
use crate::call::EndReason;
use account::{Login, LoginEvent, Who};
use assistant::Assistant;
use backdrop::Behind;
use create::{Create, CreateEvent};
use home::{Home, HomeEvent};
use lobby::{Lobby, LobbyEvent, Pace, Prefill};
use meeting::{MeetingEvent, MeetingPage};
use outside::Outside;
use page::Page;
use room::{RoomEvent, RoomView};
use words::NOT_YOURS;

/// How long quitting waits at most until the others can see that we are gone. gpui itself waits for
/// 200 ms, too short while a join is under way: whoever has been let in by then would stay in the room
/// for another 20 s.
pub const GOODBYE: Duration = Duration::from_secs(2);

/// The whole window, below the title bar.
pub struct AppView {
    backend: Rc<dyn Backend>,
    login: Entity<Login>,
    screen: Screen,
    /// Link and name of the last call, to make coming back easy.
    last: Option<(String, String)>,
    _screen_events: Subscription,
    _login_events: [Subscription; 2],
}

enum Screen {
    /// Nobody knows yet whether somebody is logged in. What the lobby gets if nobody is.
    Starting(Box<(Page, Prefill)>),
    Home(Entity<Home>),
    Create(Entity<Create>),
    Meeting(Entity<MeetingPage>),
    Lobby(Entity<Lobby>),
    Room(Entity<RoomView>),
}

impl AppView {
    /// Starts in the lobby if there is a link, and otherwise on the dashboard if somebody is logged in.
    pub fn new(
        backend: Rc<dyn Backend>,
        outside: Outside,
        prefill: Prefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let login = cx.new(|cx| Login::new(backend.clone(), outside, cx));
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
        let login_events = [
            cx.observe_in(&login, window, |this, _, window, cx| this.start(window, cx)),
            cx.subscribe_in(&login, window, |this, _, event, window, cx| {
                if let LoginEvent::LoggedOut { by_server } = event {
                    this.on_logged_out(*by_server, window, cx);
                }
            }),
        ];
        let has_link = prefill.link.is_some();
        let empty = Page::new(Behind::Glow, cx);
        let mut view = Self {
            backend,
            login,
            screen: Screen::Starting(Box::new((empty, prefill))),
            last: None,
            _screen_events: Subscription::new(|| {}),
            _login_events: login_events,
        };
        if has_link {
            view.open_first_lobby(window, cx);
        }
        view
    }

    /// Leaves the empty page as soon as it is known who is logged in.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let login = self.login.read(cx);
        if !matches!(self.screen, Screen::Starting(_)) || *login.who() == Who::Unread {
            return;
        }
        match login.is_logged_in() {
            true => self.open_home(window, cx),
            false => self.open_first_lobby(window, cx),
        }
    }

    fn open_first_lobby(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Screen::Starting(starting) = &mut self.screen {
            let prefill = std::mem::take(&mut starting.1);
            self.open_lobby(prefill, window, cx);
        }
    }

    /// Those pages need a login. The lobby and the call go on without one.
    fn on_logged_out(&mut self, by_server: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.screen {
            Screen::Home(_) | Screen::Create(_) | Screen::Meeting(_) => {}
            Screen::Starting(_) | Screen::Lobby(_) | Screen::Room(_) => return,
        }
        self.open_lobby(Prefill::default(), window, cx);
        if let (Screen::Lobby(lobby), true) = (&self.screen, by_server) {
            let why = Failure::Refused(ErrorCode::LoginRequired).to_string();
            lobby.update(cx, |lobby, cx| lobby.say(why, cx));
        }
    }

    fn go_to(&mut self, screen: Screen, events: Subscription, cx: &mut Context<Self>) {
        // Whoever waits for the browser sees that on the page that they leave.
        self.login.update(cx, |login, cx| login.cancel(cx));
        self.screen = screen;
        self._screen_events = events;
        cx.notify();
    }

    fn open_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, login) = (self.backend.clone(), self.login.clone());
        let home = cx.new(|cx| Home::new(backend, login, window, cx));
        let events = cx.subscribe_in(&home, window, |this, _, event, window, cx| match event {
            HomeEvent::New => this.open_create(window, cx),
            HomeEvent::Join(link) => this.open_lobby_with(link.clone(), window, cx),
            HomeEvent::Settings(meeting) => {
                this.open_meeting(Meeting::clone(meeting), false, window, cx);
            }
        });
        self.go_to(Screen::Home(home), events, cx);
    }

    fn open_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, login) = (self.backend.clone(), self.login.clone());
        let create = cx.new(|cx| Create::new(backend, login, window, cx));
        let events = cx.subscribe_in(&create, window, |this, _, event, window, cx| match event {
            CreateEvent::Created(meeting) => {
                this.open_meeting(Meeting::clone(meeting), true, window, cx);
            }
            CreateEvent::Home => this.open_home(window, cx),
        });
        self.go_to(Screen::Create(create), events, cx);
    }

    fn open_meeting(
        &mut self,
        meeting: Meeting,
        is_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (backend, login) = (self.backend.clone(), self.login.clone());
        let page = cx.new(|cx| MeetingPage::new(meeting, is_new, backend, login, window, cx));
        let events = cx.subscribe_in(&page, window, |this, _, event, window, cx| match event {
            MeetingEvent::Home => this.open_home(window, cx),
            MeetingEvent::Gone => {
                this.open_home(window, cx);
                if let Screen::Home(home) = &this.screen {
                    home.update(cx, |home, cx| home.say(NOT_YOURS, cx));
                }
            }
            MeetingEvent::Join(link) => this.open_lobby_with(link.clone(), window, cx),
        });
        self.go_to(Screen::Meeting(page), events, cx);
    }

    fn open_lobby_with(&mut self, link: String, window: &mut Window, cx: &mut Context<Self>) {
        let prefill = Prefill {
            link: Some(link),
            ..Prefill::default()
        };
        self.open_lobby(prefill, window, cx);
    }

    fn open_lobby(&mut self, prefill: Prefill, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, login) = (self.backend.clone(), self.login.clone());
        let lobby = cx.new(|cx| Lobby::new(backend, prefill, login, window, cx));
        let events = cx.subscribe_in(&lobby, window, |this, lobby, event, window, cx| {
            let joined = match event {
                LobbyEvent::Home => return this.open_home(window, cx),
                LobbyEvent::Joined(joined) => joined.take(),
            };
            if let Some(joined) = joined {
                let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
                let lobby = lobby.read(cx);
                this.last = Some((text(lobby.link_input()), text(lobby.name_input())));
                let assistant = lobby.assistant().cloned();
                this.enter_room(joined, assistant, window, cx);
            }
        });
        self.go_to(Screen::Lobby(lobby), events, cx);
    }

    fn enter_room(
        &mut self,
        joined: Joined,
        assistant: Option<Assistant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (backend, login) = (self.backend.clone(), self.login.clone());
        let room = cx.new(|cx| RoomView::new(backend, joined, assistant, login, window, cx));
        let events = cx.subscribe_in(&room, window, |this, room, event, window, cx| {
            let RoomEvent::Ended(reason) = event;
            let (link, name) = this.last.take().unzip();
            // Whoever leaves knows why. Every other end needs its reason, and the way back in.
            if *reason == EndReason::WeLeft && this.login.read(cx).is_logged_in() {
                return this.open_home(window, cx);
            }
            let prefill = Prefill {
                link,
                name,
                join_when_ready: false,
                lost: (*reason == EndReason::ConnectionLost).then(|| room.read(cx).lost_call()),
                ended: Some(*reason),
                assistant: room.read(cx).assistant().cloned(),
                pace: Pace::default(),
            };
            this.open_lobby(prefill, window, cx);
        });
        self.go_to(Screen::Room(room), events, cx);
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        theme::page().map(|page| match &self.screen {
            Screen::Starting(starting) => {
                page.child(starting.0.render("starting", div(), div(), window, cx))
            }
            Screen::Home(home) => page.child(home.clone()),
            Screen::Create(create) => page.child(create.clone()),
            Screen::Meeting(meeting) => page.child(meeting.clone()),
            Screen::Lobby(lobby) => page.child(lobby.clone()),
            Screen::Room(room) => page.child(room.clone()),
        })
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Host => "ホスト",
        Role::CoHost => "共同ホスト",
        Role::Invited => "招待メンバー",
        Role::Guest => "ゲスト",
    }
}
