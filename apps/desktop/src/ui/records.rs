//! The page with the recordings of a meeting.

use std::rc::Rc;

use clowdermeet_protocol::{ErrorCode, RoomId};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, Role, SharedString, Subscription, Task,
    TestSupportExt as _, Window, div, px,
};

use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::files::{Files, Place, Right};
use super::icon::{self, Icon};
use super::page::{Page, column, home_button};
use super::shared::Shared;
use super::space::Space;
use super::text::spaced;
use super::theme::{self, Type, Typed as _};
use super::words::RECORDINGS;
use super::words::records::BACK_TO_END;
use super::{Ending, Go, page_state};
use crate::api::Failure;
use crate::backend::RecordingsOf;

pub struct Records {
    from: RecordsFrom,
    shared: Shared,
    content: Content,
    page: Page,
}

pub enum RecordsFrom {
    /// The dashboard or the page of the meeting. The account decides whether they may be seen.
    Meeting(RoomId),
    /// The page after the call, to which it leads back.
    Call(Rc<Ending>),
}

enum Content {
    /// The meeting tells its title, and who may see its recordings.
    Loading(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    Failed(Failure),
    Forbidden,
    Here {
        /// Of the meeting.
        title: SharedString,
        files: Entity<Files>,
        /// False while the server refuses the list.
        is_seen: bool,
        _changes: Subscription,
    },
}

impl EventEmitter<Go> for Records {}

impl Records {
    pub fn new(
        from: RecordsFrom,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let page = Page::new(Behind::Glow, &shared, cx);
        page.focus.focus(window, cx);
        let mut this = Self {
            from,
            shared,
            content: Content::Forbidden,
            page,
        };
        this.load(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let room = match &self.from {
            RecordsFrom::Meeting(room) => room.clone(),
            RecordsFrom::Call(ending) => {
                let ending = ending.clone();
                let of = RecordingsOf {
                    room: ending.access.room.clone(),
                    session: Some(ending.access.session.clone()),
                };
                let right = Right {
                    role: ending.role,
                    access: ending.recording_access,
                };
                return self.show(ending.title.clone(), of, right, window, cx);
            }
        };
        let answer = self.shared.backend.meeting(room.clone());
        self.content = Content::Loading(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(meeting) => {
                        let of = RecordingsOf {
                            room,
                            session: None,
                        };
                        let right = Right {
                            role: meeting.role,
                            access: meeting.recording_access,
                        };
                        this.show(meeting.title.into(), of, right, window, cx);
                    }
                    Err(Failure::Refused(ErrorCode::Forbidden | ErrorCode::NotFound)) => {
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

    fn show(
        &mut self,
        title: SharedString,
        of: RecordingsOf,
        right: Right,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !right.is_given() {
            self.content = Content::Forbidden;
            return;
        }
        let shared = self.shared.clone();
        let files = cx.new(|cx| Files::new(of, right, Place::Page, shared, window, cx));
        let changes = cx.observe_in(&files, window, Self::follow_files);
        self.content = Content::Here {
            title,
            files,
            is_seen: true,
            _changes: changes,
        };
    }

    /// The host may take the right back while the page is open, and give it again.
    fn follow_files(&mut self, files: Entity<Files>, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Content::Here { is_seen, .. } = &mut self.content else {
            return;
        };
        let may_be_seen = files.read(cx).may_be_seen();
        if std::mem::replace(is_seen, may_be_seen) == may_be_seen {
            return;
        }
        match &self.from {
            // The page after the call says nothing of recordings then.
            RecordsFrom::Call(ending) if !may_be_seen => cx.emit(Go::Ended(ending.clone())),
            // What had the keyboard is gone.
            _ => self.page.focus.focus(window, cx),
        }
    }
}

impl Render for Records {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let (back, beside) = match &self.from {
            RecordsFrom::Meeting(_) => (
                self.page.leads(home_button(), Go::Home),
                self.page.account(space, cx),
            ),
            RecordsFrom::Call(ending) => (
                self.page.leads(back_to_end(), Go::Ended(ending.clone())),
                self.page.way_back(cx),
            ),
        };
        let mut full = None;
        let content: AnyElement = match &self.content {
            Content::Loading(_) => page_state::loading(window).into_any_element(),
            Content::Failed(failure) => {
                let this = cx.entity();
                let reload = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.load(window, cx));
                };
                page_state::failed(failure.to_string(), reload, window).into_any_element()
            }
            Content::Forbidden | Content::Here { is_seen: false, .. } => {
                page_state::forbidden(&self.page, window).into_any_element()
            }
            Content::Here { title, files, .. } => {
                full = files.update(cx, |files, cx| files.render_full(Vec::new(), window, cx));
                column(44., 620., window)
                    .gap(px(22.))
                    .child(top(title.clone(), back, space, window))
                    .child(files.clone())
                    .into_any_element()
            }
        };
        self.page
            .render("records-page", beside, content, window, cx)
            .track_focus(&self.page.focus)
            .children(full)
    }
}

/// The heading, and the way back beside it.
fn top(title: SharedString, back: Button, space: Space, window: &Window) -> impl IntoElement {
    let heading = Type::new(26., 700., 1.4);
    let words = div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .id("meeting-title")
                .role(Role::Label)
                .aria_label(title.clone())
                .test_support()
                .typed(theme::SMALL)
                .text_color(theme::QUIET)
                .truncate()
                .child(title),
        )
        .child(
            div()
                .id("title")
                .role(Role::Heading)
                .aria_label(RECORDINGS)
                .test_support()
                .typed(heading)
                .child(spaced(
                    RECORDINGS,
                    px(heading.size * theme::HEADING_SPACING),
                )),
        );
    let back = match space.is_small() {
        true => back.px(px(10.)).text_size(px(12.)),
        false => back,
    };
    div()
        .flex()
        .justify_between()
        .gap(px(8.))
        .map(|top| match theme::is_narrow(window) {
            true => top.items_center(),
            false => top.items_end(),
        })
        .child(words)
        .child(back)
}

fn back_to_end() -> Button {
    Button::new("back-to-end", BACK_TO_END, Skin::NORMAL)
        .min_h(px(38.))
        .px(px(15.))
        .icon(Icon::Left, icon::SMALL)
        .child(BACK_TO_END)
}
