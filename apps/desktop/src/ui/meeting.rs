//! The page of a meeting, for its host and the co-hosts.

use clowdermeet_protocol::{ErrorCode, Meeting, RoomId};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, Role, SharedString, Subscription, Task,
    TestSupportExt as _, Window, div, px,
};

use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::icon::Icon;
use super::page::{Page, column, hint, home_button};
use super::settings::{MeetingSettings, SettingsEvent};
use super::shared::Shared;
use super::space::Space;
use super::theme::{self, Type, Typed as _};
use super::words::{self, RECORDINGS, SETTINGS};
use super::{Go, Prefill, page_state};
use crate::api::Failure;

pub struct MeetingPage {
    room: RoomId,
    shared: Shared,
    content: Content,
    /// It has just been made, and nobody has the link yet.
    is_new: bool,
    page: Page,
    _activation: Subscription,
}

enum Content {
    Loading(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    Failed(Failure),
    /// The meeting is not for this account, or not any more.
    Forbidden,
    Here {
        settings: Entity<MeetingSettings>,
        _subscriptions: [Subscription; 2],
    },
}

impl EventEmitter<Go> for MeetingPage {}

impl MeetingPage {
    /// `known` is the meeting as the server had it a moment ago, and whether it is new.
    pub fn new(
        room: RoomId,
        known: Option<(Box<Meeting>, bool)>,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let page = Page::new(Behind::Glow, &shared, cx);
        page.focus.focus(window, cx);
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active()
                && let Content::Here { settings, .. } = &this.content
            {
                settings.update(cx, |settings, cx| settings.look_again(window, cx));
            }
        });
        let mut this = Self {
            room,
            shared,
            content: Content::Forbidden,
            is_new: false,
            page,
            _activation: activation,
        };
        match known {
            None => this.load(window, cx),
            Some((meeting, is_new)) => {
                this.is_new = is_new;
                this.show(*meeting, window, cx);
                if let (false, Content::Here { settings, .. }) = (is_new, &this.content) {
                    // The dashboard has had it for up to ten seconds.
                    settings.update(cx, |settings, cx| settings.look_again(window, cx));
                }
            }
        }
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = self.shared.backend.meeting(self.room.clone());
        self.content = Content::Loading(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(meeting) if meeting.control.is_some() => this.show(meeting, window, cx),
                    Ok(_) | Err(Failure::Refused(ErrorCode::Forbidden | ErrorCode::NotFound)) => {
                        this.content = Content::Forbidden;
                    }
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

    fn show(&mut self, meeting: Meeting, window: &mut Window, cx: &mut Context<Self>) {
        let (shared, toast) = (self.shared.clone(), self.page.toast.clone());
        let settings = cx.new(|cx| MeetingSettings::new(meeting, shared, toast, window, cx));
        let subscriptions = [
            cx.subscribe(&settings, |this, _, SettingsEvent::Gone, cx| {
                this.content = Content::Forbidden;
                cx.notify();
            }),
            cx.observe(&settings, |_, _, cx| cx.notify()),
        ];
        self.content = Content::Here {
            settings,
            _subscriptions: subscriptions,
        };
    }
}

impl Render for MeetingPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let account = self.page.account(space, cx);
        let settings = match &self.content {
            Content::Here { settings, .. } => settings.clone(),
            Content::Loading(_) => {
                let content = page_state::loading(window);
                return self
                    .page
                    .render("meeting-page", account, content, window, cx);
            }
            Content::Failed(failure) => {
                let this = cx.entity();
                let reload = move |window: &mut Window, cx: &mut gpui_kit::App| {
                    this.update(cx, |this, cx| this.load(window, cx));
                };
                let content = page_state::failed(failure.to_string(), reload, window);
                return self
                    .page
                    .render("meeting-page", account, content, window, cx);
            }
            Content::Forbidden => {
                let content = page_state::forbidden(&self.page, window);
                return self
                    .page
                    .render("meeting-page", account, content, window, cx);
            }
        };
        let meeting = settings.read(cx).meeting();
        let title = SharedString::from(meeting.title);
        let heading = Type::new(if space.is_small() { 21. } else { 26. }, 700., 1.4);
        let top = div()
            .flex()
            .justify_between()
            .gap(px(8.))
            .map(|top| match theme::is_narrow(window) {
                true => top.items_center(),
                false => top.items_end(),
            })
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
            .child(self.page.leads(home_button(), Go::Home));
        let room = &self.room;
        let id = |what: &str| SharedString::from(format!("{what}-{room}"));
        let join = Button::new(id("join"), "参加する", PRIMARY)
            .min_h(px(38.))
            .px(px(17.))
            .icon(Icon::Camera, px(18.))
            .child("参加する");
        let join = self.page.leads(
            join,
            Go::prejoin(Prefill {
                link: meeting.url,
                ..Prefill::default()
            }),
        );
        let recordings = Button::new(id("recordings"), RECORDINGS, Skin::NORMAL)
            .min_h(px(38.))
            .px(px(15.))
            .icon(Icon::Folder, px(18.))
            .child(RECORDINGS);
        let recordings = self.page.leads(recordings, Go::Records(room.clone()));
        let parts: [AnyElement; 1] = [settings.clone().into_any_element()];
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
                    .child(recordings),
            )
            .child(self.page.form(window, parts));
        let question = settings.update(cx, |settings, cx| settings.render_question(window, cx));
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
