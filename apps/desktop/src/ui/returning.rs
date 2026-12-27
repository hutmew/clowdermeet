//! Somebody whose connection was lost is on the way back into the call.

use std::time::Duration;

use clowdermeet_protocol::ErrorCode;
use gpui_kit::prelude::*;
use gpui_kit::{Context, EventEmitter, Role, SharedString, Task, Window};

use super::backdrop::Behind;
use super::icon::Icon;
use super::page::Page;
use super::shared::Shared;
use super::words::entry::{AWAY_TOO_LONG, returning as words};
use super::{Entered, Go, Prefill, page_state};
use crate::api::Failure;
use crate::backend::{LostCall, NotJoined};
use crate::call::{CallError, Connection, EndReason};

/// Between two tries.
const PAUSE: Duration = Duration::from_secs(3);

/// Tries until it works, or until there is no point.
pub struct Returning {
    /// Its `lost` is what they come back to.
    prefill: Prefill,
    problem: Option<Failure>,
    page: Page,
    _trying: Task<()>,
}

impl EventEmitter<Go> for Returning {}

impl Returning {
    /// `prefill` needs a `lost` with a `stay`.
    pub fn new(
        mut prefill: Prefill,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let page = Page::new(Behind::Glow, &shared, cx);
        page.focus.focus(window, cx);
        let lost = prefill.lost.take();
        let trying = cx.spawn(async move |this, cx| {
            let Some(mut lost) = lost else {
                return;
            };
            // No timer goes on while the Mac sleeps, and no question to the server does.
            let is_over = |lost: &LostCall| {
                let now = (shared.outside.now)();
                lost.stay.is_none_or(|stay| stay.is_over(now))
            };
            let gives_up = loop {
                if is_over(&lost) {
                    break Some(AWAY_TOO_LONG.into());
                }
                // They have been in the call, so they know whether it is recorded.
                match shared.backend.rejoin(lost.clone(), true).await {
                    // Letting go of the call leaves it.
                    Ok(_) if is_over(&lost) => break Some(AWAY_TOO_LONG.into()),
                    // It broke off again at once, which would show the room for the blink of an eye.
                    Ok(joined)
                        if joined.call.state.borrow().connection
                            == Connection::Ended(EndReason::ConnectionLost) =>
                    {
                        let shown = this.update(cx, |this, cx| {
                            this.problem = Some(CallError::Unreachable.into());
                            cx.notify();
                        });
                        if shown.is_err() {
                            return;
                        }
                    }
                    Ok(joined) => {
                        let _ = this.update(cx, |this, cx| {
                            let again = this.prefill.clone();
                            cx.emit(Go::joined(Entered { joined, again }));
                        });
                        return;
                    }
                    Err(NotJoined {
                        failure,
                        lost: left,
                    }) => {
                        let Some(left) = left.filter(|_| !is_final(&failure)) else {
                            break explain(&failure);
                        };
                        lost = LostCall {
                            stay: lost.stay,
                            ..left
                        };
                        let shown = this.update(cx, |this, cx| {
                            this.problem = Some(failure);
                            cx.notify();
                        });
                        if shown.is_err() {
                            return;
                        }
                    }
                }
                cx.background_executor().timer(PAUSE).await;
            };
            let _ = this.update(cx, |this, cx| this.give_up(gives_up, cx));
        });
        Self {
            prefill,
            problem: None,
            page,
            _trying: trying,
        }
    }

    fn give_up(&mut self, problem: Option<SharedString>, cx: &mut Context<Self>) {
        cx.emit(Go::prejoin(Prefill {
            problem,
            ..self.prefill.clone()
        }));
    }
}

/// Asking again would bring the same answer.
fn is_final(failure: &Failure) -> bool {
    matches!(
        failure,
        Failure::Refused(
            ErrorCode::Unauthorized
                | ErrorCode::Forbidden
                | ErrorCode::NotFound
                | ErrorCode::MustAsk
                | ErrorCode::EntryClosed
        )
    )
}

/// Away for so long that guest entry decides again: the page before joining says by itself how that stands.
fn explain(failure: &Failure) -> Option<SharedString> {
    let is_told = matches!(
        failure,
        Failure::Refused(ErrorCode::MustAsk | ErrorCode::EntryClosed)
    );
    (!is_told).then(|| failure.to_string().into())
}

impl Render for Returning {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = match &self.problem {
            None => words::CONNECTING.into(),
            Some(failure) => words::trying_again(&failure.to_string()),
        };
        let give_up = page_state::act("give-up", words::GIVE_UP)
            .on_click(cx.listener(|this, _, _, cx| this.give_up(None, cx)));
        let content = page_state::message("returning", Icon::Clock, words::TITLE, window)
            .child(page_state::text("page-text", text, Role::Status))
            .child(give_up);
        let way_back = self.page.way_back(cx);
        self.page
            .render("returning-page", way_back, content, window, cx)
            .track_focus(&self.page.focus)
    }
}
