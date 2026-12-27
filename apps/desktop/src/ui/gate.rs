//! Stands around every page that needs a login, and shows the form for it in the same place until there is one.

use clowdermeet_protocol::{ErrorCode, Meeting, RoomId};
use gpui_kit::prelude::*;
use gpui_kit::{AnyView, Context, Entity, EventEmitter, Subscription, Window, div};

use super::Go;
use super::account::{LoginEvent, Who};
use super::accounts::Accounts;
use super::backdrop::Behind;
use super::create::Create;
use super::home::Home;
use super::login_page::LoginPage;
use super::meeting::MeetingPage;
use super::own_settings::OwnSettings;
use super::page::Page;
use super::records::{Records, RecordsFrom};
use super::shared::Shared;
use crate::api::Failure;

/// The page behind it.
pub enum Wanted {
    Home,
    Create,
    Meeting {
        room: RoomId,
        /// The meeting itself and whether it is new, for the first time only. After another login all of it is asked
        /// for again.
        known: Option<(Box<Meeting>, bool)>,
    },
    Records(RoomId),
    Settings,
    Accounts,
}

pub struct Gate {
    wanted: Wanted,
    shared: Shared,
    shown: Shown,
    _login: [Subscription; 2],
}

enum Shown {
    /// Nobody knows yet whether somebody is logged in.
    Nothing(Box<Page>),
    Page(
        AnyView,
        #[expect(dead_code, reason = "dropping it cancels")] Subscription,
    ),
}

impl EventEmitter<Go> for Gate {}

impl Gate {
    pub fn new(
        wanted: Wanted,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let login = [
            cx.observe_in(&shared.login, window, |this, _, window, cx| {
                if let Shown::Nothing(_) = this.shown {
                    this.look(false, window, cx);
                }
            }),
            cx.subscribe_in(&shared.login, window, |this, _, event, window, cx| {
                // Whatever stood there may be of somebody else.
                this.look(matches!(event, LoginEvent::LoggedOut), window, cx);
            }),
        ];
        let mut gate = Self {
            wanted,
            shown: Shown::Nothing(Box::new(Page::new(Behind::Glow, &shared, cx))),
            shared,
            _login: login,
        };
        gate.look(false, window, cx);
        gate
    }

    /// `is_over` for a login that has ended while they were here.
    fn look(&mut self, is_over: bool, window: &mut Window, cx: &mut Context<Self>) {
        let shared = self.shared.clone();
        if *shared.login.read(cx).who() == Who::Unread {
            return;
        }
        if !shared.login.read(cx).is_logged_in() {
            let why = is_over.then(|| Failure::Refused(ErrorCode::LoginRequired).to_string());
            let form = cx.new(|cx| LoginPage::new(why.map(Into::into), shared, window, cx));
            return self.show(form, window, cx);
        }
        match &mut self.wanted {
            Wanted::Home => {
                let page = cx.new(|cx| Home::new(shared, window, cx));
                self.show(page, window, cx);
            }
            Wanted::Create => {
                let page = cx.new(|cx| Create::new(shared, window, cx));
                self.show(page, window, cx);
            }
            Wanted::Meeting { room, known } => {
                let (room, known) = (room.clone(), known.take());
                let page = cx.new(|cx| MeetingPage::new(room, known, shared, window, cx));
                self.show(page, window, cx);
            }
            Wanted::Records(room) => {
                let from = RecordsFrom::Meeting(room.clone());
                let page = cx.new(|cx| Records::new(from, shared, window, cx));
                self.show(page, window, cx);
            }
            Wanted::Settings => {
                let page = cx.new(|cx| OwnSettings::new(shared, window, cx));
                self.show(page, window, cx);
            }
            Wanted::Accounts => {
                let page = cx.new(|cx| Accounts::new(shared, window, cx));
                self.show(page, window, cx);
            }
        }
    }

    fn show<Screen: Render + EventEmitter<Go>>(
        &mut self,
        page: Entity<Screen>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let goes = cx.subscribe(&page, |_, _, go: &Go, cx| cx.emit(go.clone()));
        self.shown = Shown::Page(page.into(), goes);
        cx.notify();
    }
}

impl Render for Gate {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.shown {
            Shown::Nothing(page) => page
                .render("starting", div(), div(), window, cx)
                .into_any_element(),
            Shown::Page(page, _) => page.clone().into_any_element(),
        }
    }
}
