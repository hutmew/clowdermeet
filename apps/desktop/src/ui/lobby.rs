//! Paste a link, see what it leads to, enter a name, join.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{ErrorCode, InviteInfo, InviteToken};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Entity, EventEmitter, FontWeight, Role, SharedString, Subscription, Task,
    TestSupportExt as _, Window, div, px,
};

use super::clause::clause_line;
use super::role_name;
use crate::api::Failure;
use crate::backend::{Backend, Joined, LostCall};

/// Waits until typing pauses before asking the server about a link.
const TYPING_PAUSE: Duration = Duration::from_millis(300);
/// A recording may start while somebody is still typing their name.
const ASK_AGAIN: Duration = Duration::from_secs(5);

const RECORDING_WARNING: &str =
    "このミーティングは現在録画（録音）中です。参加すると、あなたの音声も記録されます。";
const UNKNOWN_LINK: &str =
    "この招待リンクは使えません。リンクが正しいか、送ってくれた人に確認してください。";

pub struct Lobby {
    backend: Rc<dyn Backend>,
    link: Entity<InputState>,
    name: Entity<InputState>,
    invite: Invite,
    asking: Task<()>,
    joining: Joining,
    join_when_ready: bool,
    lost: Option<LostCall>,
    notice: Option<SharedString>,
    _input_events: [Subscription; 2],
}

/// What the lobby starts with.
#[derive(Default)]
pub struct Prefill {
    pub link: Option<String>,
    pub name: Option<String>,
    pub join_when_ready: bool,
    /// Joining goes on with this call, unless the person changes the link or the name first.
    pub lost: Option<LostCall>,
    /// Why the last call ended.
    pub notice: Option<SharedString>,
}

enum Invite {
    Missing,
    Asking,
    Known {
        token: InviteToken,
        info: InviteInfo,
    },
    Unusable(Failure),
}

enum Joining {
    No,
    Yes(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    Failed(Failure),
}

pub enum LobbyEvent {
    /// Whoever handles it takes the call out.
    Joined(Cell<Option<Joined>>),
}

impl EventEmitter<LobbyEvent> for Lobby {}

impl Lobby {
    pub fn new(
        backend: Rc<dyn Backend>,
        prefill: Prefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let first_input_is_done = prefill.link.is_some();
        let link = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("http://…/join/…")
                .default_value(prefill.link.unwrap_or_default())
        });
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("例：山田 花子")
                .default_value(prefill.name.unwrap_or_default())
        });
        let focused = if first_input_is_done { &name } else { &link };
        focused.update(cx, |input, cx| input.focus(window, cx));
        let input_events = [
            cx.subscribe_in(&link, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.lost = None;
                    this.ask_about_link(cx);
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.lost = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
        ];
        let mut lobby = Self {
            backend,
            link,
            name,
            invite: Invite::Missing,
            asking: Task::ready(()),
            joining: Joining::No,
            join_when_ready: prefill.join_when_ready,
            lost: prefill.lost,
            notice: prefill.notice,
            _input_events: input_events,
        };
        lobby.ask_about_link(cx);
        lobby
    }

    pub fn link_input(&self) -> &Entity<InputState> {
        &self.link
    }

    pub fn name_input(&self) -> &Entity<InputState> {
        &self.name
    }

    fn ask_about_link(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(token) = InviteToken::from_link(&self.link.read(cx).value()) else {
            self.invite = Invite::Missing;
            self.asking = Task::ready(());
            return;
        };
        self.invite = Invite::Asking;
        let backend = self.backend.clone();
        // Replacing the task drops the question about the previous text.
        self.asking = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING_PAUSE).await;
            loop {
                let answer = backend.invite(token.clone()).await;
                let token = token.clone();
                let Ok(()) = this.update(cx, |this, cx| {
                    this.invite = match answer {
                        Ok(info) => Invite::Known { token, info },
                        Err(failure) => Invite::Unusable(failure),
                    };
                    if std::mem::take(&mut this.join_when_ready) {
                        this.join(cx);
                    }
                    cx.notify();
                }) else {
                    return;
                };
                cx.background_executor().timer(ASK_AGAIN).await;
            }
        });
    }

    /// Enter was pressed in one of the inputs, or the button.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // gpui offers Enter to the input method first, which normally keeps it. Some hand it back
        // with the text still unfinished, and that Enter must not send half a name.
        if self.link.read(cx).is_composing() || self.name.read(cx).is_composing() {
            return;
        }
        if self.display_name(cx).is_empty() {
            self.name.update(cx, |name, cx| name.focus(window, cx));
            return;
        }
        self.join(cx);
    }

    fn join(&mut self, cx: &mut Context<Self>) {
        let (Invite::Known { token, .. }, false) = (&self.invite, self.is_joining()) else {
            return;
        };
        let answer = match self.lost.clone() {
            Some(lost) => self.backend.rejoin(lost),
            None => self.backend.join(token.clone(), self.display_name(cx)),
        };
        self.joining = Joining::Yes(cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(joined) => cx.emit(LobbyEvent::Joined(Cell::new(Some(joined)))),
                    Err(failure) => {
                        if failure == Failure::Refused(ErrorCode::Unauthorized) {
                            // Away for too long. The message says to join again, which now works.
                            this.lost = None;
                        }
                        this.joining = Joining::Failed(failure);
                    }
                }
                cx.notify();
            });
        }));
        self.notice = None;
        cx.notify();
    }

    fn is_joining(&self) -> bool {
        matches!(self.joining, Joining::Yes(_))
    }

    fn display_name(&self, cx: &Context<Self>) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn render_invite(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let quiet = |text: &'static str| {
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(text)
                .into_any_element()
        };
        match &self.invite {
            Invite::Missing => quiet("招待リンクを貼り付けてください"),
            Invite::Asking => quiet("招待を確認しています…"),
            Invite::Unusable(failure) => div()
                .text_sm()
                .text_color(theme.danger)
                .child(match failure {
                    Failure::Refused(ErrorCode::NotFound) => UNKNOWN_LINK.into(),
                    failure => failure.to_string(),
                })
                .into_any_element(),
            Invite::Known { info, .. } => v_flex()
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(info.room_title.clone()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(format!("{}として参加します", role_name(info.role))),
                )
                .when(info.recording_active, |this| {
                    this.child(
                        div()
                            .id("recording-warning")
                            .role(Role::Alert)
                            .aria_label(RECORDING_WARNING)
                            .test_support()
                            .text_sm()
                            .text_color(theme.danger)
                            .child(RECORDING_WARNING),
                    )
                })
                .into_any_element(),
        }
    }
}

impl Render for Lobby {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let joining = self.is_joining();
        let can_join = matches!(self.invite, Invite::Known { .. })
            && !self.display_name(cx).is_empty()
            && !joining;
        let field = |label: &'static str, input: Input, state: &Entity<InputState>| {
            v_flex().gap_1().child(div().text_sm().child(label)).child(
                div()
                    .relative()
                    .overflow_hidden()
                    .child(input.aria_label(label))
                    .child(clause_line(state)),
            )
        };
        let problem = match &self.joining {
            Joining::Failed(failure) => Some(SharedString::from(failure.to_string())),
            _ => self.notice.clone(),
        };
        v_flex().size_full().items_center().justify_center().child(
            v_flex()
                .w(px(420.))
                .gap_5()
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("ミーティングに参加"),
                )
                .children(
                    problem.map(|text| div().text_sm().text_color(cx.theme().danger).child(text)),
                )
                .child(field(
                    "招待リンク",
                    Input::new(&self.link).id("link"),
                    &self.link,
                ))
                .child(self.render_invite(cx))
                .child(field(
                    "表示名",
                    Input::new(&self.name).id("name"),
                    &self.name,
                ))
                .child(
                    Button::new("join")
                        .primary()
                        .label(if joining {
                            "参加しています…"
                        } else {
                            "参加"
                        })
                        .loading(joining)
                        .disabled(!can_join)
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                ),
        )
    }
}
