//! What administrators set for the whole server: which services make the texts of recordings.

use clowdermeet_protocol::ErrorCode;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, EventEmitter, Subscription, Task, Window, px};

use super::account::parts::{top, with_account};
use super::backdrop::Behind;
use super::page::{Page, column};
use super::services::{Forbidden, Services};
use super::shared::Shared;
use super::space::Space;
use super::words::account::SERVER;
use super::{Go, page_state};
use crate::api::Failure;
use crate::backend::ServicesOf;

pub struct ServerPage {
    shared: Shared,
    content: Content,
    page: Page,
    _login: Subscription,
}

enum Content {
    Loading(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    Failed(Failure),
    /// Not an administrator, or not any more.
    Forbidden,
    Here {
        services: Entity<Services>,
        _subscriptions: [Subscription; 2],
    },
}

impl EventEmitter<Go> for ServerPage {}

impl ServerPage {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = Page::new(Behind::Glow, &shared, cx);
        let login = cx.observe(&shared.login, |_, _, cx| cx.notify());
        let mut this = Self {
            shared,
            content: Content::Forbidden,
            page,
            _login: login,
        };
        this.load(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page.focus.focus(window, cx);
        let backend = &self.shared.backend;
        let answer = with_account(&**backend, backend.services(ServicesOf::Everybody));
        self.content = Content::Loading(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok((account, settings)) => {
                        this.shared
                            .login
                            .update(cx, |login, cx| login.changed(account, cx));
                        let shared = this.shared.clone();
                        let services =
                            cx.new(|cx| Services::new(ServicesOf::Everybody, settings, shared, cx));
                        let subscriptions = [
                            cx.observe(&services, |_, _, cx| cx.notify()),
                            cx.subscribe_in(&services, window, |this, _, Forbidden, window, cx| {
                                this.forbid(window, cx);
                            }),
                        ];
                        this.content = Content::Here {
                            services,
                            _subscriptions: subscriptions,
                        };
                    }
                    Err(Failure::Refused(ErrorCode::Forbidden)) => this.forbid(window, cx),
                    Err(failure) => {
                        this.shared
                            .login
                            .update(cx, |login, cx| login.heard(&failure, cx));
                        this.content = Content::Failed(failure);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Whoever is no administrator any more sees nothing of it.
    fn forbid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.content = Content::Forbidden;
        self.shared
            .login
            .update(cx, |login, cx| login.look_again(cx));
        self.page.focus.focus(window, cx);
        cx.notify();
    }

    fn is_forbidden(&self, cx: &App) -> bool {
        let account = self.shared.login.read(cx).account();
        account.is_some_and(|account| !account.is_admin)
    }
}

impl Render for ServerPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let mut dialog = None;
        let content: AnyElement = match &self.content {
            _ if self.is_forbidden(cx) => {
                page_state::forbidden(&self.page, window).into_any_element()
            }
            Content::Forbidden => page_state::forbidden(&self.page, window).into_any_element(),
            Content::Loading(_) => page_state::loading(window).into_any_element(),
            Content::Failed(failure) => {
                let this = cx.entity();
                let reload = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.load(window, cx));
                };
                page_state::failed(failure.to_string(), reload, window).into_any_element()
            }
            Content::Here { services, .. } => {
                dialog = services.read(cx).dialog();
                let services = services.clone().into_any_element();
                column(44., 620., window)
                    .gap(px(22.))
                    .child(top(SERVER, &self.page, space))
                    .child(self.page.form(window, [services]))
                    .into_any_element()
            }
        };
        let account = self.page.account(space, cx);
        self.page
            .render("server-page", account, content, window, cx)
            .track_focus(&self.page.focus)
            .children(dialog)
    }
}
