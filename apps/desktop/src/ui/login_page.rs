//! Where somebody logs in who opens the app, or wants a page that needs it.

use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, EventEmitter, SharedString, Subscription, Window};

use super::Go;
use super::account::form::{LoginForm, Stands};
use super::backdrop::Behind;
use super::icon::Icon;
use super::page::{Page, beside, hint, intro, landing};
use super::shared::Shared;
use super::words::account::LOG_IN;
use super::words::entry::BY_LINK;

pub struct LoginPage {
    why: Option<SharedString>,
    form: Entity<LoginForm>,
    page: Page,
    _goes: Subscription,
}

impl EventEmitter<Go> for LoginPage {}

impl LoginPage {
    /// `why` stands above the form for somebody whose login has ended.
    pub fn new(
        why: Option<SharedString>,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let page = Page::new(Behind::Lines, &shared, cx);
        page.focus.focus(window, cx);
        let form = cx.new(|cx| LoginForm::new(Stands::OnPage, shared, window, cx));
        let goes = cx.subscribe(&form, |_, _, go: &Go, cx| cx.emit(go.clone()));
        Self {
            why,
            form,
            page,
            _goes: goes,
        }
    }
}

impl Render for LoginPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let why = self.why.clone().map(|why| hint("login-ended", why));
        let parts = why
            .map(IntoElement::into_any_element)
            .into_iter()
            .chain([self.form.clone().into_any_element()]);
        let intro = intro(Icon::People, "アカウント", LOG_IN, None::<&str>, window);
        let content = landing(intro, self.page.form(window, parts), window);
        let by_link = beside("by-link", BY_LINK, Icon::Link);
        let by_link = self.page.leads(by_link, Go::Link);
        self.page
            .render("login-page", by_link, content, window, cx)
            .track_focus(&self.page.focus)
    }
}
