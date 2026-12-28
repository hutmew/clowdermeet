//! Asks before somebody is taken out of the call.

use clowdermeet_protocol::{ErrorCode, GuestEntry, ParticipantId, RemovalRequest, Role};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Task, Window, div, px};

use super::{Over, RoomView};
use crate::api::Failure;
use crate::call::Member;
use crate::ui::button::{Button, Skin};
use crate::ui::choice::Tick;
use crate::ui::dialog::{LEAVE, Opened, Question, asks, paragraph};
use crate::ui::icon::{self, Icon};
use crate::ui::theme::{self, Typed as _};
use crate::ui::words::room::removal as words;

pub(super) struct Removal {
    person: ParticipantId,
    name: String,
    /// They also come off the list of invited people.
    is_invited: bool,
    /// Ticked, because without it they are back a moment later.
    asks_from_now_on: bool,
    /// On its way.
    removing: Option<Task<()>>,
    failed: Option<Failure>,
    opened: Opened,
}

const REMOVE: &str = "退出させる";

impl RoomView {
    /// The room for it in a line of the list. Whoever cannot take out anybody has a list without it.
    pub(super) fn render_remove(
        &self,
        member: &Member,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let role = self.role();
        if !role.can_remove(Role::Guest) {
            return None;
        }
        // So that the microphones stand below each other.
        if member.is_self || !role.can_remove(member.role) {
            return Some(div().flex_none().w(px(30.)).into_any_element());
        }
        let member = member.clone();
        let name = words::remove(&member.name);
        let id = gpui_kit::SharedString::from(format!("remove-{}", member.id));
        Some(
            Button::new(id, name, Skin::QUIET)
                .tip()
                .size(px(36.))
                .mr(px(-6.))
                .icon(Icon::Close, icon::NORMAL)
                .on_click(cx.listener(move |this, _, window, cx| {
                    let panel = this.focus.panel.clone();
                    let removal = |opened: Opened| Removal {
                        person: member.id.clone(),
                        name: member.name.clone(),
                        is_invited: matches!(member.role, Role::Invited | Role::CoHost),
                        asks_from_now_on: true,
                        removing: None,
                        failed: None,
                        // The line with the button may be gone by then.
                        opened: opened.back_to(&panel),
                    };
                    this.open(|opened| Over::Removal(removal(opened)), window, cx);
                }))
                .into_any_element(),
        )
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = self.state.guest_entry == GuestEntry::Open;
        let Some(Over::Removal(removal)) = &mut self.over else {
            return;
        };
        if removal.removing.is_some() {
            return;
        }
        let asks = is_open && removal.asks_from_now_on;
        let request = RemovalRequest {
            participant_id: removal.person.clone(),
            guest_entry: asks.then_some(GuestEntry::Ask),
        };
        let name = removal.name.clone();
        let answer = self
            .shared
            .backend
            .remove(self.access.room.clone(), request);
        removal.failed = None;
        removal.removing = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(_) => {
                    this.close_dialog(window, cx);
                    this.say(
                        match asks {
                            true => words::done_and_asking(&name),
                            false => words::done(&name),
                        },
                        cx,
                    );
                }
                // They have gone by themselves.
                Err(Failure::Refused(ErrorCode::NotFound)) => this.close_dialog(window, cx),
                Err(failure) => {
                    this.shared
                        .login
                        .update(cx, |login, cx| login.heard(&failure, cx));
                    if let Some(Over::Removal(removal)) = &mut this.over {
                        removal.removing = None;
                        removal.failed = Some(failure);
                    }
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
}

impl Removal {
    /// The question makes no sense any more once they are gone or have a role that we cannot take out.
    pub(super) fn makes_sense(&self, own: Role, members: &[Member]) -> bool {
        self.removing.is_some()
            || members
                .iter()
                .any(|member| member.id == self.person && own.can_remove(member.role))
    }

    pub(super) fn close(self, window: &mut Window, cx: &mut Context<RoomView>) {
        self.opened.close(window, cx);
    }

    pub(super) fn render(
        &self,
        entry: GuestEntry,
        window: &mut Window,
        cx: &mut Context<RoomView>,
    ) -> AnyElement {
        let room = cx.entity();
        let ticking = room.clone();
        let tick = (entry == GuestEntry::Open).then(|| {
            div()
                .child(Tick::new(
                    "remove-ask",
                    words::ASK_FROM_NOW_ON,
                    self.asks_from_now_on,
                    move |on, _, cx| {
                        ticking.update(cx, |room, cx| {
                            if let Some(Over::Removal(removal)) = &mut room.over {
                                removal.asks_from_now_on = on;
                                cx.notify();
                            }
                        });
                    },
                ))
                .child(
                    paragraph("remove-ask-hint", words::ASK_FROM_NOW_ON_HINT)
                        .typed(theme::HELPER)
                        .text_color(theme::QUIET),
                )
        });
        let content = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(asks(words::effect(entry)))
            .children(tick)
            .when(self.is_invited, |content| {
                content.child(paragraph("remove-invited", words::ALSO_OFF_THE_LIST))
            });
        let question = Question {
            id: "remove-question",
            title: words::question(&self.name).into(),
            confirm: (REMOVE, "remove-confirm"),
            cancel: (LEAVE, "remove-cancel"),
            busy: self.removing.is_some(),
            problem: self
                .failed
                .as_ref()
                .map(|failure| failure.to_string().into()),
            password: None,
            opened: &self.opened,
        };
        let removing = move |window: &mut Window, cx: &mut gpui_kit::App| {
            room.update(cx, |room, cx| room.remove(window, cx));
        };
        question
            .render(content, removing, RoomView::closing(cx), window, cx)
            .into_any_element()
    }
}
