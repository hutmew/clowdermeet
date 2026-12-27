//! Asking to come in: the request, waiting for the answer, and what the page says about it.

use std::rc::Rc;
use std::time::{Duration, SystemTime};

use clowdermeet_protocol::{EntryAnswer, ErrorCode, GuestEntry, RequestToken};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AsyncApp, Context, Div, Role as Aria, SharedString, Task, TestSupportExt as _,
    Window, px,
};

use super::{Joining, Prejoin};
use crate::api::Failure;
use crate::ui::Pace;
use crate::ui::button::{Button, Skin};
use crate::ui::icon::{self, Icon};
use crate::ui::page::{hint, problem};
use crate::ui::parts::{Tone, notice};
use crate::ui::theme::Type;
use crate::ui::words::entry as words;

/// What has become of asking to come in.
pub(super) enum Request {
    None,
    Sending(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    Waiting {
        token: RequestToken,
        late: bool,
        /// The server has not answered last time.
        offline: bool,
        _checking: Task<()>,
        _patience: Task<()>,
    },
    /// Not used yet, because of the recording or because the call could not be reached.
    LetIn {
        token: RequestToken,
        recording: bool,
    },
    Refused {
        may_ask_again: bool,
        _pause: Task<()>,
    },
    Ended,
    /// Too many others wait.
    Full,
}

impl Prejoin {
    pub(super) fn ask(&mut self, cx: &mut Context<Self>) {
        let Some(invite) = self.token.clone() else {
            return;
        };
        let answer = self.shared.backend.ask(invite, self.display_name(cx));
        self.request = Request::Sending(cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(request) => this.wait(request, cx),
                    Err(Failure::Refused(ErrorCode::WaitingFull)) => {
                        this.request = Request::Full;
                    }
                    Err(failure) => {
                        this.request = Request::None;
                        match failure {
                            // Nobody has to ask any more, or nobody can, or the link is another one.
                            Failure::Refused(
                                ErrorCode::Conflict | ErrorCode::EntryClosed | ErrorCode::NotFound,
                            ) => this.ask_about_link(cx),
                            failure => this.joining = Joining::Failed(failure),
                        }
                    }
                }
                cx.notify();
            });
        }));
        self.joining = Joining::No;
        self.came_with = None;
        cx.notify();
    }

    fn wait(&mut self, token: RequestToken, cx: &mut Context<Self>) {
        let Some(invite) = self.token.clone() else {
            return;
        };
        let Pace { check, late, .. } = self.pace;
        let (backend, request) = (self.shared.backend.clone(), token.clone());
        let checking = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(check).await;
                let answer = backend.check(invite.clone(), request.clone()).await;
                let is_over = this.update(cx, |this, cx| {
                    cx.notify();
                    this.is_over(answer, cx)
                });
                if !matches!(is_over, Ok(false)) {
                    return;
                }
            }
        });
        let now = self.shared.outside.now.clone();
        let patience = cx.spawn(async move |this, cx| {
            is_past(late, &now, cx).await;
            let _ = this.update(cx, |this, cx| {
                if let Request::Waiting { late, .. } = &mut this.request {
                    *late = true;
                    cx.notify();
                }
            });
        });
        self.request = Request::Waiting {
            token,
            late: false,
            offline: false,
            _checking: checking,
            _patience: patience,
        };
    }

    /// Goes on with the answer. False if there is none yet.
    fn is_over(&mut self, answer: Result<EntryAnswer, Failure>, cx: &mut Context<Self>) -> bool {
        let Request::Waiting { token, offline, .. } = &mut self.request else {
            return true;
        };
        match answer {
            Ok(EntryAnswer::Waiting) => {
                *offline = false;
                return false;
            }
            // Nobody knows whether the request is still there, so it goes on as if it were.
            Err(failure) if failure != Failure::Refused(ErrorCode::NotFound) => {
                *offline = true;
                return false;
            }
            Ok(EntryAnswer::LetIn { recording_active }) => {
                self.request = Request::LetIn {
                    token: token.clone(),
                    recording: recording_active,
                };
                if !recording_active || self.joins_by_itself {
                    self.join(cx);
                }
                return true;
            }
            Ok(EntryAnswer::Refused) => {
                let (pause, now) = (self.pace.ask_again, self.shared.outside.now.clone());
                let pause = cx.spawn(async move |this, cx| {
                    is_past(pause, &now, cx).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Request::Refused { may_ask_again, .. } = &mut this.request {
                            *may_ask_again = true;
                            cx.notify();
                        }
                    });
                });
                self.request = Request::Refused {
                    may_ask_again: false,
                    _pause: pause,
                };
            }
            Ok(EntryAnswer::Ended) => self.request = Request::Ended,
            // The question about the link has the rest.
            Ok(EntryAnswer::Closed) | Err(_) => self.request = Request::None,
        }
        self.ask_about_link(cx);
        true
    }

    /// Takes the request back, or does not come in after all.
    fn give_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.withdraw();
        self.release(cx);
        self.request = Request::None;
        self.lost = None;
        self.joining = Joining::No;
        // The button goes away. The keyboard does not go to the one above it, where Enter would ask again.
        self.page.focus.focus(window, cx);
        self.ask_about_link(cx);
    }

    pub(super) fn withdraw(&self) {
        if let Request::Waiting { token, .. } | Request::LetIn { token, .. } = &self.request
            && let Some(invite) = self.token.clone()
        {
            // It goes on without anybody waiting for it.
            drop(self.shared.backend.withdraw(invite, token.clone()));
        }
    }

    /// The host has said yes, and they are not in the call yet. That lasts for as long as they read about the
    /// recording, and if the call could not be reached.
    pub(super) fn is_let_in(&self) -> bool {
        let has_session = self.lost.is_some() && !self.was_inside;
        matches!(self.request, Request::LetIn { .. }) || (has_session && self.had_to_ask())
    }

    /// From asking until coming in. The host decides by the name, and the link is the one of the request.
    pub(super) fn is_waiting(&self) -> bool {
        matches!(
            self.request,
            Request::Sending(_) | Request::Waiting { .. } | Request::LetIn { .. }
        )
    }

    fn had_to_ask(&self) -> bool {
        self.info()
            .is_some_and(|info| info.entry == GuestEntry::Ask)
    }

    /// They have not asked yet, and joining would not work without it.
    pub(super) fn must_ask(&self) -> bool {
        self.had_to_ask()
            && self.lost.is_none()
            && matches!(self.request, Request::None | Request::Sending(_))
    }

    /// What has become of asking.
    pub(super) fn render_request(&self) -> Vec<AnyElement> {
        let (text, tone) = match self.request {
            _ if self.is_let_in() => (words::LET_IN, Tone::Calm),
            _ if self.lost.is_some() => return Vec::new(),
            Request::None | Request::Sending(_) | Request::LetIn { .. } => return Vec::new(),
            Request::Waiting { .. } => (words::WAITING, Tone::Calm),
            Request::Refused { .. } => (words::REFUSED, Tone::Problem),
            Request::Ended => (words::ENDED, Tone::Calm),
            Request::Full => (words::FULL, Tone::Problem),
        };
        let mut notices = vec![state(notice(text, tone), text).into_any_element()];
        if let Request::Waiting { late, offline, .. } = self.request {
            notices.extend(late.then(|| hint("entry-late", words::LATE).into_any_element()));
            notices.extend(
                offline.then(|| problem("entry-offline", words::OFFLINE).into_any_element()),
            );
        }
        notices
    }

    /// Joins, or asks for it.
    pub(super) fn render_main_button(&self, cx: &mut Context<Self>) -> Button {
        let joining = self.is_joining();
        let asks = self.had_to_ask() && self.lost.is_none();
        let join = match self.is_recorded() {
            _ if joining => words::CONNECTING,
            true => words::RECORDED_JOIN,
            false => words::JOIN,
        };
        let (id, word, busy) = match &self.request {
            Request::LetIn { .. } => ("join", join, joining),
            _ if !asks || joining => ("join", join, joining),
            Request::Sending(_) | Request::Waiting { .. } => ("ask", words::ASKED, true),
            Request::Refused { may_ask_again, .. } => match may_ask_again {
                true => ("ask", words::ASK_AGAIN, false),
                false => ("ask", words::ASK_LATER, true),
            },
            Request::None | Request::Ended | Request::Full => ("ask", words::ASK, false),
        };
        wide(id, word, Skin::PRIMARY)
            .track_focus(&self.main)
            .enabled(!self.is_elsewhere(cx))
            .busy(busy)
            .when(!busy, |button| button.icon(Icon::Right, icon::SMALL))
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
    }

    /// For whoever waits, or was let in and stays outside.
    pub(super) fn render_give_up(&self, cx: &mut Context<Self>) -> Option<Button> {
        let is_waiting = matches!(self.request, Request::Waiting { .. });
        let gives_up = !self.is_joining() && (is_waiting || self.is_let_in());
        gives_up.then(|| {
            wide("ask-cancel", words::STOP_ASKING, Skin::NORMAL)
                .on_click(cx.listener(|this, _, window, cx| this.give_up(window, cx)))
        })
    }
}

/// As wide as the form.
fn wide(id: &'static str, word: &'static str, skin: Skin) -> Button {
    let words = Type {
        size: 14.,
        ..skin.words
    };
    Button::new(id, word, Skin { words, ..skin })
        .w_full()
        .h(px(46.))
        .child(word)
}

/// The one line that says how asking to come in stands.
pub(super) fn state(line: Div, text: impl Into<SharedString>) -> impl IntoElement {
    line.id("entry-state")
        .role(Aria::Status)
        .aria_label(text)
        .test_support()
}

/// Over after this time on the clock of the wall. A timer alone would stand still while the Mac sleeps.
async fn is_past(time: Duration, now: &Rc<dyn Fn() -> SystemTime>, cx: &mut AsyncApp) {
    let moment = now() + time;
    while let Ok(left) = moment.duration_since(now())
        && !left.is_zero()
    {
        let step = left.min(Duration::from_secs(1));
        cx.background_executor().timer(step).await;
    }
}
