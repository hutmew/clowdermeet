//! The page of a meeting, for its host and the co-hosts.

use std::rc::Rc;

use clowdermeet_protocol::Meeting;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, Role, SharedString, Subscription,
    TestSupportExt as _, Window, div, px,
};

use super::account::view::account_menu;
use super::account::{Login, Page as BrowserPage};
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::icon::Icon;
use super::page::{Page, column, hint, home_button};
use super::settings::{MeetingSettings, SettingsEvent};
use super::space::Space;
use super::theme::{self, Type, Typed as _};
use super::words::{self, SETTINGS};
use crate::backend::Backend;

pub struct MeetingPage {
    login: Entity<Login>,
    settings: Entity<MeetingSettings>,
    /// It has just been made, and nobody has the link yet.
    is_new: bool,
    page: Page,
    _subscriptions: [Subscription; 3],
}

pub enum MeetingEvent {
    /// Back to the dashboard.
    Home,
    /// The meeting is not for this account any more.
    Gone,
    /// Somebody wants to join with this link.
    Join(String),
}

impl EventEmitter<MeetingEvent> for MeetingPage {}

impl MeetingPage {
    pub fn new(
        meeting: Meeting,
        is_new: bool,
        backend: Rc<dyn Backend>,
        login: Entity<Login>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let page = Page::new(Behind::Glow, cx);
        page.focus.focus(window, cx);
        let settings = cx.new(|cx| {
            let toast = page.toast.clone();
            let mut settings =
                MeetingSettings::new(meeting, backend, login.clone(), toast, window, cx);
            if !is_new {
                // The dashboard has had it for up to ten seconds.
                settings.look_again(window, cx);
            }
            settings
        });
        let subscriptions = [
            cx.subscribe(&settings, |_, _, SettingsEvent::Gone, cx| {
                cx.emit(MeetingEvent::Gone);
            }),
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.settings
                        .update(cx, |settings, cx| settings.look_again(window, cx));
                }
            }),
        ];
        Self {
            login,
            settings,
            is_new,
            page,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for MeetingPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let meeting = self.settings.read(cx).meeting();
        let title = SharedString::from(meeting.title);
        let heading = Type::new(if space.is_small() { 21. } else { 26. }, 700., 1.4);
        let top = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .typed(theme::SMALL)
                            .text_color(theme::QUIET)
                            .child(SETTINGS),
                    )
                    .child(
                        div()
                            .id("title")
                            .role(Role::Heading)
                            .aria_label(title.clone())
                            .test_support()
                            .typed(heading)
                            .child(title),
                    ),
            )
            .child(home_button().on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::Home))));
        let room = meeting.room_id;
        let id = |what: &str| SharedString::from(format!("{what}-{room}"));
        let url = meeting.url;
        let join = Button::new(id("join"), "参加する", PRIMARY)
            .min_h(px(38.))
            .px(px(17.))
            .icon(Icon::Camera, px(18.))
            .child("参加する")
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(MeetingEvent::Join(url.clone()))));
        // The browser is told which account it has to have, so that has to be known.
        let is_known = self.login.read(cx).account().is_some();
        let recordings = is_known.then(|| {
            let room = room.clone();
            Button::new(id("recordings"), "録画一覧", Skin::NORMAL)
                .min_h(px(38.))
                .px(px(15.))
                .icon(Icon::Folder, px(18.))
                .child("録画一覧")
                .icon(Icon::Link, px(14.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let page = BrowserPage::Recordings(room.clone());
                    let toast = this.page.toast.clone();
                    this.login
                        .update(cx, |login, cx| login.open(page, &toast, cx));
                }))
        });
        let parts: [AnyElement; 1] = [self.settings.clone().into_any_element()];
        let content = column(44., 620., window)
            .gap(px(22.))
            .child(top)
            .when(self.is_new, |page| {
                page.child(hint("created", words::meeting::CREATED))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(join)
                    .children(recordings),
            )
            .child(self.page.form(window, parts));
        let question = self
            .settings
            .update(cx, |settings, cx| settings.render_question(window, cx));
        let account = account_menu(&self.login, &self.page.toast, space, cx);
        self.page
            .render("meeting-page", account, content, window, cx)
            .track_focus(&self.page.focus)
            .children(question)
    }
}

/// Its words are no larger than those of the button beside it.
const PRIMARY: Skin = Skin {
    words: Type::new(13., 650., 1.4),
    ..Skin::PRIMARY
};
