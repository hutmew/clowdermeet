//! After the call: why it is over, and what can be done now. Whoever may see the recordings finds them below.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Div, Entity, EventEmitter, Role, SharedString, Subscription, TestSupportExt as _,
    Window, div, px,
};

use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::files::{Files, Opens, Place, Right};
use super::icon::{self, Icon};
use super::page::{Page, column, sentences};
use super::shared::Shared;
use super::space::Space;
use super::theme::{self, Type, Typed as _};
use super::words::GO_HOME;
use super::words::entry::{JOIN_AGAIN, ended as words};
use super::{Ending, Go};
use crate::backend::RecordingsOf;
use crate::call::EndReason;

pub struct Ended {
    ending: Rc<Ending>,
    shared: Shared,
    files: Option<(Entity<Files>, [Subscription; 2])>,
    page: Page,
    _focus_lost: Subscription,
}

impl EventEmitter<Go> for Ended {}

impl Ended {
    pub fn new(
        ending: Rc<Ending>,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let page = Page::new(Behind::Glow, &shared, cx);
        page.focus.focus(window, cx);
        let files = ending.can_see_recordings().then(|| {
            let of = RecordingsOf {
                room: ending.access.room.clone(),
                session: Some(ending.access.session.clone()),
            };
            let right = Right {
                role: ending.role,
                access: ending.recording_access,
            };
            let (scroll, shared) = (page.scroll().clone(), shared.clone());
            let files =
                cx.new(|cx| Files::new(of, right, Place::Titled, scroll, shared, window, cx));
            let subscriptions = [
                // The server may say no after all.
                cx.observe(&files, |_, _, cx| cx.notify()),
                // The way back from there leads to the page 録画一覧.
                cx.subscribe(&files, |this, _, Opens(recording), cx| {
                    cx.emit(Go::Transcript {
                        ending: this.ending.clone(),
                        recording: recording.clone(),
                    });
                }),
            ];
            (files, subscriptions)
        });
        // Then the list goes, and with it whatever in it had the keyboard.
        let lost = cx.on_focus_lost(window, |this, window, cx| this.page.focus.focus(window, cx));
        Self {
            ending,
            shared,
            files,
            page,
            _focus_lost: lost,
        }
    }

    /// What happened, and the ways on.
    fn render_outro(&self, has_files: bool, window: &Window, cx: &Context<Self>) -> Div {
        let space = Space::of(window, cx);
        let above = px(if space.is_narrow() { 4. } else { 10. });
        let reason = self.ending.reason;
        let icon = match reason {
            EndReason::WeLeft => Icon::Done,
            _ => Icon::Info,
        };
        let title = SharedString::from(heading(reason));
        let more = match reason {
            EndReason::Removed => Some(words::REMOVED_HINT),
            EndReason::ConnectionLost => Some(words::LOST_HINT),
            _ => None,
        };
        let more = more.map(|more| said("page-text", more, Role::Status));
        // That the connection could not be made again belongs to the name of the meeting, and is no advice of its own.
        let gap = if reason == EndReason::ConnectionLost {
            0.
        } else {
            12.
        };
        let skin = Skin {
            words: Type::new(13., 650., 1.4),
            ..Skin::PRIMARY
        };
        let again = Button::new("join-again", JOIN_AGAIN, skin)
            .min_h(px(44.))
            .px(px(20.))
            .icon(Icon::Camera, icon::NORMAL)
            .child(JOIN_AGAIN);
        let again = self
            .page
            .leads(again, Go::prejoin(self.ending.again.clone()));
        let home = self.shared.login.read(cx).is_logged_in().then(|| {
            let home = Button::new("home", GO_HOME, Skin::NORMAL)
                .min_h(px(44.))
                .px(px(20.))
                .icon(Icon::Left, icon::NORMAL)
                .child(GO_HOME);
            self.page.leads(home, Go::Home)
        });
        let records = has_files.then(|| {
            let records = Button::new("open-records", words::OPEN_RECORDINGS, Skin::NORMAL)
                .min_h(px(44.))
                .px(px(20.))
                .mt(above)
                .icon(Icon::Folder, icon::SMALL)
                .child(words::OPEN_RECORDINGS);
            self.page
                .leads(records, Go::RecordsAfterCall(self.ending.clone()))
        });
        let size = match space.is_up_to(475.) {
            true => 20.,
            false => space.across(22., 2., 31.).as_f32(),
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(58.))
                    .rounded_full()
                    .bg(theme::SOFT)
                    .child(icon.view(px(29.), theme::ACCENT)),
            )
            .child(
                div()
                    .id("title")
                    .role(Role::Heading)
                    .aria_label(title.clone())
                    .test_support()
                    .mt(px(10.))
                    .typed(Type::new(size, 700., 1.4))
                    .text_center()
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(gap))
                    .child(said("ended-title", self.ending.title.clone(), Role::Label))
                    .children(more),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(10.))
                    .mt(above)
                    .child(again)
                    .children(home),
            )
            .children(records)
    }
}

/// Below the heading its lines stand closer together than on a page that only says something.
fn said(id: &'static str, text: impl Into<SharedString>, role: Role) -> impl IntoElement {
    let text = text.into();
    div()
        .id(id)
        .role(role)
        .aria_label(text.clone())
        .test_support()
        .typed(theme::BODY)
        .text_center()
        .text_color(theme::QUIET)
        .child(sentences(&text))
}

fn heading(reason: EndReason) -> &'static str {
    match reason {
        EndReason::WeLeft => words::LEFT,
        EndReason::JoinedElsewhere => words::JOINED_ELSEWHERE,
        EndReason::Removed => words::REMOVED,
        EndReason::RoomClosed => words::ROOM_CLOSED,
        EndReason::ConnectionLost => words::CONNECTION_LOST,
    }
}

impl Render for Ended {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let files = self.files.as_ref().map(|(files, _)| files.clone());
        let files = files.filter(|files| files.read(cx).may_be_seen());
        let narrow = theme::is_narrow(window);
        let (margins, widest, gap) = match narrow {
            true => (36., 550., 22.),
            false => (64., 660., 24.),
        };
        let content = column(margins, widest, window)
            .gap(px(gap))
            .child(self.render_outro(files.is_some(), window, cx))
            .children(files.clone());
        // The page has the same button.
        let way_back = match self.shared.login.read(cx).is_logged_in() {
            true => div().into_any_element(),
            false => self.page.way_back(cx),
        };
        let over = files.map(|files| {
            files.update(cx, |files, cx| {
                [
                    files.render_full(Vec::new(), window, cx),
                    files.render_over(window, cx),
                ]
            })
        });
        self.page
            .render("ended-page", way_back, content, window, cx)
            .track_focus(&self.page.focus)
            .children(over.into_iter().flatten().flatten())
    }
}
