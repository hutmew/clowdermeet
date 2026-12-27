//! Where somebody logs in who opens the app, or wants a page that needs it.

use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, EventEmitter, SharedString, Window, px};

use super::Go;
use super::account::form::{LoginForm, Stands};
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::icon::{self, Icon};
use super::page::{Page, hint, intro, landing};
use super::shared::Shared;
use super::theme::Type;
use super::words::account::LOG_IN;
use super::words::entry::BY_LINK;

/// Not the first thing to look at here.
const BESIDE: Skin = Skin {
    words: Type::new(13., 400., 1.6),
    ..Skin::QUIET
};

pub struct LoginPage {
    why: Option<SharedString>,
    form: Entity<LoginForm>,
    page: Page,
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
        Self {
            form: cx.new(|cx| LoginForm::new(Stands::OnPage, shared, window, cx)),
            why,
            page,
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
        // Its words end where the page does, as the name of an account does there.
        let by_link = Button::new("by-link", BY_LINK, BESIDE)
            .min_h(px(38.))
            .px(px(12.))
            .mr(px(-12.))
            .icon(Icon::Link, icon::SMALL)
            .child(BY_LINK);
        let by_link = self.page.leads(by_link, Go::Link);
        self.page
            .render("login-page", by_link, content, window, cx)
            .track_focus(&self.page.focus)
    }
}
