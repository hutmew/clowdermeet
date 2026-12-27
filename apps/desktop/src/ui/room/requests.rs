//! People who ask to come in, for the host and the co-hosts.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use clowdermeet_protocol::{EntryDecision, EntryRequest, EntryRequestId, GuestEntry};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, FocusHandle, Role, SharedString, Task, TestSupportExt as _, Window,
    div, px,
};

use super::RoomView;
use super::panel::Panel;
use crate::ui::button::{Button, Skin};
use crate::ui::page::problem;
use crate::ui::parts::avatar;
use crate::ui::space::Space;
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::room::requests as words;

/// How often it asks who is there.
const ASK_AGAIN: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct Requests {
    /// The first one first.
    list: Vec<EntryRequest>,
    /// The two buttons of each: the one that lets them in, and the one that refuses.
    buttons: HashMap<EntryRequestId, [FocusHandle; 2]>,
    /// Those that were there when somebody closed the line about them.
    closed: HashSet<EntryRequestId>,
    /// Those whose answer is on its way.
    answering: HashSet<EntryRequestId>,
    /// The last answer did not get to the server.
    failed: bool,
    /// Only while somebody can ask and we can answer.
    asking: Option<Task<()>>,
}

impl RoomView {
    /// Begins or ends with asking, whenever our role or guest entry may have changed.
    pub(super) fn follow_requests(&mut self, cx: &mut Context<Self>) {
        // With the others nobody waits: they come in at once, or not at all.
        let can_be_there =
            self.role().can_manage_entry() && self.state.guest_entry == GuestEntry::Ask;
        match (can_be_there, self.requests.asking.is_some()) {
            (true, false) => self.ask_for_requests(Duration::ZERO, cx),
            (false, true) => self.forget_requests(),
            _ => {}
        }
    }

    pub(super) fn forget_requests(&mut self) {
        let had_some = !self.requests.list.is_empty();
        self.requests = Requests::default();
        if had_some {
            (self.shared.outside.show_requests)(0);
        }
    }

    fn ask_for_requests(&mut self, pause: Duration, cx: &mut Context<Self>) {
        self.requests.asking = Some(cx.spawn(async move |this, cx| {
            let mut pause = pause;
            loop {
                cx.background_executor().timer(pause).await;
                pause = ASK_AGAIN;
                let Ok(answer) = this.update(cx, |this, _| {
                    this.shared.backend.requests(this.access.room.clone())
                }) else {
                    return;
                };
                let answer = answer.await;
                let Ok(()) = this.update(cx, |this, cx| match answer {
                    Ok(list) => this.show_requests(list, cx),
                    // The next round may work. The list stays as it is.
                    Err(failure) => {
                        this.shared
                            .login
                            .update(cx, |login, cx| login.heard(&failure, cx));
                    }
                }) else {
                    return;
                };
            }
        }));
    }

    fn show_requests(&mut self, list: Vec<EntryRequest>, cx: &mut Context<Self>) {
        let requests = &mut self.requests;
        if requests.list == list {
            return;
        }
        if requests.list.len() != list.len() {
            (self.shared.outside.show_requests)(list.len());
        }
        let is_here = |id: &EntryRequestId| list.iter().any(|request| request.id == *id);
        requests.closed.retain(is_here);
        requests.answering.retain(is_here);
        requests.buttons.retain(|id, _| is_here(id));
        for request in &list {
            let buttons = requests.buttons.entry(request.id.clone());
            buttons.or_insert_with(|| [cx.focus_handle(), cx.focus_handle()]);
        }
        requests.list = list;
        cx.notify();
    }

    pub(super) fn has_requests(&self) -> bool {
        !self.requests.list.is_empty()
    }

    /// How many the line above the pictures tells about. None after it was closed, until somebody new asks.
    pub(super) fn announced(&self) -> Option<usize> {
        let Requests { list, closed, .. } = &self.requests;
        let has_new = list.iter().any(|request| !closed.contains(&request.id));
        has_new.then_some(list.len())
    }

    pub(super) fn close_announcement(&mut self) {
        let Requests { list, closed, .. } = &mut self.requests;
        closed.extend(list.iter().map(|request| request.id.clone()));
    }

    /// Shows them from the first one on, or from as far down as the newest one needs.
    pub(super) fn open_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_panel(Panel::People, window, cx);
        self.panel_scroll.scroll_to_item(END_OF_REQUESTS);
    }

    /// Whoever has answered one goes on with the same button of the next, or else of the one before.
    fn button_after(&self, answered: &[EntryRequestId], let_in: bool) -> Option<&FocusHandle> {
        let Requests {
            list,
            buttons,
            answering,
            ..
        } = &self.requests;
        let [id] = answered else {
            return None;
        };
        let at = list.iter().position(|request| request.id == *id)?;
        let (before, after) = list.split_at(at);
        let next = after.iter().chain(before.iter().rev());
        let mut open = next.filter(|request| !answering.contains(&request.id));
        let [accept, refuse] = buttons.get(&open.next()?.id)?;
        Some(if let_in { accept } else { refuse })
    }

    /// Only for those that somebody has seen, and not for one that arrives in this moment.
    fn answer(
        &mut self,
        ids: Vec<EntryRequestId>,
        let_in: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.requests.failed = false;
        self.requests.answering.extend(ids.iter().cloned());
        // The button goes away with the request.
        let next = self.button_after(&ids, let_in);
        next.unwrap_or(&self.focus.panel).focus(window, cx);
        let decision = EntryDecision {
            requests: ids.clone(),
            let_in,
        };
        let answer = self
            .shared
            .backend
            .answer(self.access.room.clone(), decision);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                for id in &ids {
                    this.requests.answering.remove(id);
                }
                // Meanwhile we may not be the host any more.
                if this.requests.asking.is_none() {
                    return;
                }
                let pause = match answer {
                    Ok(list) => {
                        this.show_requests(list, cx);
                        ASK_AGAIN
                    }
                    Err(failure) => {
                        this.requests.failed = true;
                        this.shared
                            .login
                            .update(cx, |login, cx| login.heard(&failure, cx));
                        Duration::ZERO
                    }
                };
                // A question from before this answer would bring back who has just been let in.
                this.ask_for_requests(pause, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The panel has something about them.
    pub(super) fn shows_requests(&self) -> bool {
        self.has_requests() || self.requests.failed
    }

    /// At the top of the list of people.
    pub(super) fn render_requests(
        &self,
        space: Space,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.shows_requests() {
            return None;
        }
        let Requests { list, failed, .. } = &self.requests;
        let all = (list.len() > 1).then(|| {
            let ids: Vec<_> = list.iter().map(|request| request.id.clone()).collect();
            let button = |id: &'static str, word: &'static str, let_in| {
                let ids = ids.clone();
                Button::new(id, word, Skin::NORMAL)
                    .min_h(px(38.))
                    .px(px(15.))
                    .child(word)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.answer(ids.clone(), let_in, window, cx);
                    }))
            };
            div()
                .flex()
                .gap(px(6.))
                .child(button("let-in-all", "すべて許可", true))
                .child(button("refuse-all", "すべて拒否", false))
        });
        let people: Vec<_> = list
            .iter()
            .map(|request| self.render_request(request, space, cx))
            .collect();
        let top = div()
            .flex()
            .gap(px(10.))
            .map(|top| match buttons_stand_beside(space) {
                true => top.items_center().justify_between(),
                false => top.flex_col(),
            })
            .child(div().typed(Type::new(14., 700., 1.4)).child(HEADING))
            .children(all);
        let part = div()
            .id("requests")
            .role(Role::Region)
            .aria_label(HEADING)
            .test_support()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(top)
            .when(*failed, |part| {
                part.child(problem("answer-problem", words::ANSWER_FAILED))
            })
            .child(div().children(people));
        Some(part.into_any_element())
    }

    fn render_request(
        &self,
        request: &EntryRequest,
        space: Space,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let EntryRequest {
            id,
            display_name: name,
            account_name,
            ..
        } = request;
        // The name is whatever a stranger has typed, so it never stands alone.
        let who = match account_name {
            None => words::TYPED.to_owned(),
            Some(account) => format!("{}{account}", words::LOGGED_IN),
        };
        let is_answered = self.requests.answering.contains(id);
        let button = |what: &str, word: &'static str, name, skin, let_in| {
            let request = id.clone();
            let focus = self.requests.buttons.get(id);
            let focus = focus.map(|[accept, refuse]| if let_in { accept } else { refuse });
            Button::new(SharedString::from(format!("{what}-{id}")), name, skin)
                .when_some(focus, |button, focus| button.track_focus(focus))
                .min_h(px(38.))
                .px(px(15.))
                .busy(is_answered)
                .child(word)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.answer(vec![request.clone()], let_in, window, cx);
                }))
        };
        let beside = buttons_stand_beside(space);
        let buttons = div()
            .flex()
            .flex_none()
            .gap(px(6.))
            .child(button("let-in", "許可", words::let_in(name), PRIMARY, true))
            .child(button(
                "refuse",
                "拒否",
                words::refuse(name),
                Skin::NORMAL,
                false,
            ));
        let (below, at_the_end) = match beside {
            true => (None, Some(buttons)),
            false => (Some(buttons.mt(px(8.))), None),
        };
        div()
            .id(SharedString::from(format!("request-{id}")))
            .role(Role::ListItem)
            .aria_label(format!("{name}　{who}"))
            .test_support()
            .flex()
            .map(|line| match beside {
                true => line.items_center(),
                false => line.items_start(),
            })
            .gap(px(12.))
            .py(px(12.))
            .border_b_1()
            .border_color(theme::LINE)
            .child(avatar(name, px(38.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .typed(Type::new(13., 600., 1.6))
                            .line_clamp(2)
                            .child(apart(name)),
                    )
                    .child(
                        div()
                            .typed(theme::SMALL)
                            .text_color(theme::QUIET)
                            .child(who.clone()),
                    )
                    .children(below),
            )
            .children(at_the_end)
    }

    /// Tells that somebody waits, on the button that leads to them.
    pub(super) fn dot() -> Div {
        div()
            .absolute()
            .top(px(7.))
            .right(px(7.))
            .size(px(7.))
            .rounded_full()
            .bg(theme::ACCENT)
    }
}

/// Over the pictures the panel is wide and may be low.
fn buttons_stand_beside(space: Space) -> bool {
    space.is_narrow()
}

/// Letters that are written from right to left cannot turn around what stands beside the name.
fn apart(name: &str) -> SharedString {
    const BEGIN: char = '\u{2068}';
    const END: char = '\u{2069}';
    format!("{BEGIN}{name}{END}").into()
}

/// The place of a part without height in what the panel scrolls, right behind the newest request.
const END_OF_REQUESTS: usize = 1;

const HEADING: &str = "参加のリクエスト";

const PRIMARY: Skin = Skin {
    words: Type::new(13., 650., 1.4),
    ..Skin::PRIMARY
};
