//! Paste a link, see what it leads to, enter a name, join.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{ErrorCode, InviteInfo, InviteToken};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, Pixels, Role, ScrollHandle, Subscription, Task,
    TestSupportExt as _, Window, div, px,
};

use super::assistant::{Assistant, joining_card};
use super::backdrop::{Place, backdrop, frosted};
use super::button::{Button, Skin};
use super::field::field;
use super::icon::{self, Icon};
use super::parts::{Tone, brand, eyebrow, notice, tag};
use super::text::spaced;
use super::theme::{self, Type, Typed as _};
use super::toast::Toast;
use super::{role_name, room};
use crate::api::Failure;
use crate::backend::{Backend, Joined, LostCall};
use crate::call::EndReason;

/// Waits until typing pauses before asking the server about a link.
const TYPING_PAUSE: Duration = Duration::from_millis(300);
/// A recording may start while somebody is still typing their name.
const ASK_AGAIN: Duration = Duration::from_secs(5);

const TITLE: &str = "ミーティングに参加";
const RECORDING_WARNING: &str = "録画中です。参加すると、あなたの音声も記録されます。";
const UNKNOWN_LINK: &str = "招待リンクが無効です。送信者に確認してください。";

pub struct Lobby {
    backend: Rc<dyn Backend>,
    link: Entity<InputState>,
    name: Entity<InputState>,
    invite: Invite,
    asking: Task<()>,
    joining: Joining,
    join_when_ready: bool,
    lost: Option<LostCall>,
    ended: Option<EndReason>,
    /// Somebody wanted to join without having filled it in.
    missing: Option<Missing>,
    assistant: Option<Assistant>,
    toast: Entity<Toast>,
    place: Place,
    scroll: ScrollHandle,
    _input_events: [Subscription; 2],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Missing {
    Link,
    Name,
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
    pub ended: Option<EndReason>,
    /// There is none in the product yet.
    pub assistant: Option<Assistant>,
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
                .placeholder("https://meet.example/join/…")
                .default_value(prefill.link.unwrap_or_default())
        });
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("表示名を入力")
                .default_value(prefill.name.unwrap_or_default())
        });
        let focused = if first_input_is_done { &name } else { &link };
        focused.update(cx, |input, cx| input.focus(window, cx));
        let input_events = [
            cx.subscribe_in(&link, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.lost = None;
                    this.missing = None;
                    this.ask_about_link(cx);
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.lost = None;
                    this.missing = None;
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
            ended: prefill.ended,
            missing: None,
            assistant: prefill.assistant,
            toast: cx.new(|_| Toast::new()),
            place: Place::default(),
            scroll: ScrollHandle::new(),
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

    pub fn assistant(&self) -> Option<&Assistant> {
        self.assistant.as_ref()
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
        let empty = |input: &Entity<InputState>, cx: &App| input.read(cx).value().trim().is_empty();
        let missing = if empty(&self.link, cx) {
            Some((Missing::Link, &self.link))
        } else if empty(&self.name, cx) {
            Some((Missing::Name, &self.name))
        } else {
            None
        };
        if let Some((missing, input)) = missing {
            self.missing = Some(missing);
            input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return;
        }
        if let Invite::Missing | Invite::Unusable(_) = self.invite {
            self.toast.update(cx, |toast, cx| {
                toast.say("招待リンクを確認してください", cx);
            });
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
        self.ended = None;
        cx.notify();
    }

    fn is_joining(&self) -> bool {
        matches!(self.joining, Joining::Yes(_))
    }

    fn display_name(&self, cx: &Context<Self>) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn render_invite(&self) -> Div {
        // One line of the page, though the words in it are smaller.
        let quiet = |text: &'static str| {
            div()
                .typed(Type {
                    line: 14. * 1.6 / 12.,
                    ..theme::SMALL
                })
                .text_color(theme::QUIET)
                .child(text)
        };
        match &self.invite {
            Invite::Missing => quiet("招待リンクを貼り付けてください。"),
            Invite::Asking => quiet("招待を確認しています…"),
            Invite::Unusable(failure) => div().child(problem(
                "invite-problem",
                match failure {
                    Failure::Refused(ErrorCode::NotFound) => UNKNOWN_LINK.into(),
                    failure => failure.to_string(),
                },
            )),
            Invite::Known { info, .. } => div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(Icon::Done.view(icon::NORMAL, theme::GOOD))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .typed(theme::BODY_STRONG)
                                .child(info.room_title.clone()),
                        )
                        .child(tag(role_name(info.role))),
                )
                .children(self.assistant.as_ref().map(joining_card))
                .when(info.recording_active, |this| {
                    this.child(problem("recording-warning", RECORDING_WARNING.into()))
                }),
        }
    }

    fn render_form(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let width = window.viewport_size().width;
        let (padding_y, padding_x) = match width {
            width if width <= px(655.) => (20., 20.),
            width if width <= px(940.) => (24., 24.),
            _ => (30., 34.),
        };
        let radius = theme::radius(window);
        let recording = matches!(
            &self.invite,
            Invite::Known { info, .. } if info.recording_active
        );
        let joining = self.is_joining();
        let join = match recording {
            _ if joining => "接続しています…",
            true => "録画中の会議に参加",
            false => "参加する",
        };
        let missing = |input| self.missing == Some(input);
        div()
            .relative()
            .rounded(radius)
            .shadow(theme::shadow())
            .child(frosted(&self.place, radius).absolute().inset_0())
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(if width <= px(1100.) { 18. } else { 22. }))
                    .px(px(padding_x))
                    .py(px(padding_y))
                    .rounded(radius)
                    .border_1()
                    .border_color(theme::LINE)
                    .bg(theme::FORM)
                    .children(self.ended.map(ending))
                    .child(field(
                        "link",
                        "招待リンク",
                        &self.link,
                        missing(Missing::Link),
                        window,
                        cx,
                    ))
                    .child(self.render_invite())
                    .child(field(
                        "name",
                        "表示名",
                        &self.name,
                        missing(Missing::Name),
                        window,
                        cx,
                    ))
                    .children(match &self.joining {
                        Joining::Failed(failure) => {
                            Some(problem("join-problem", failure.to_string()))
                        }
                        _ => None,
                    })
                    .child(
                        Button::new("join", join, Skin::PRIMARY)
                            .w_full()
                            .h(px(46.))
                            .enabled(matches!(self.invite, Invite::Known { .. }))
                            .busy(joining)
                            .child(join)
                            .when(!joining, |button| button.icon(Icon::Right, icon::SMALL))
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}

fn problem(id: &'static str, text: String) -> impl IntoElement {
    notice(text.clone(), Tone::Problem)
        .id(id)
        .role(Role::Alert)
        .aria_label(text)
        .test_support()
}

fn ending(reason: EndReason) -> impl IntoElement {
    let tone = match reason {
        EndReason::WeLeft | EndReason::RoomClosed => Tone::Calm,
        EndReason::JoinedElsewhere | EndReason::Removed | EndReason::ConnectionLost => {
            Tone::Problem
        }
    };
    let text = room::explain(reason);
    notice(text, tone)
        .id("ending")
        .role(Role::Status)
        .aria_label(text)
        .test_support()
}

/// What the page is and what to do on it.
fn intro(narrow: bool) -> Div {
    let (title, words) = match narrow {
        true => (Type::new(24., 700., 1.4), Type::new(13., 400., 1.7)),
        false => (Type::new(30., 700., 1.4), Type::new(14., 400., 1.9)),
    };
    let (above_title, below_title) = if narrow { (10., 8.) } else { (14., 9.) };
    let text = div()
        .max_w(px(words.size * 32.))
        .flex()
        .flex_col()
        .items_center()
        .child(eyebrow(Icon::Link, "デスクトップ版"))
        .child(
            div()
                // The letters are drawn one by one, which says nothing to a screen reader.
                .id("title")
                .role(Role::Heading)
                .aria_label(TITLE)
                .mt(px(above_title))
                .mb(px(below_title))
                .typed(title)
                .child(spaced(TITLE, px(title.size * theme::HEADING_SPACING))),
        )
        .child(
            div()
                // A line less than the page is wide would leave two letters alone on the next one.
                .max_w(px(words.size * 31.5))
                .typed(words)
                .text_center()
                .text_color(theme::LEAD_TEXT)
                .child("招待リンクを貼り付けて、参加する会議と自分の役割を確認してください。"),
        );
    div()
        .flex()
        .flex_col()
        .items_center()
        .map(|intro| match narrow {
            true => intro.px(px(4.)).pt(px(4.)).pb(px(22.)),
            false => intro.pt(px(8.)).pb(px(26.)),
        })
        .child(text)
}

impl Render for Lobby {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = theme::page_size(window, cx);
        let narrow = theme::is_narrow(window);
        let share = |of: Pixels, share: f32| of * share;
        let small_brand = page.width <= px(655.);
        let (mark, words) = if small_brand { (27., 21.) } else { (32., 24.) };
        let mast = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(if narrow { 68. } else { 86. }))
            .when(narrow, |mast| mast.mb(px(12.)))
            .px(theme::fluid(22., share(page.width, 0.04), 76.))
            .child(brand(px(mark), words))
            .child(
                div()
                    .typed(theme::SMALL)
                    .text_color(theme::QUIET)
                    .child("デスクトップ版"),
            );
        let (margins, widest) = if narrow { (36., 530.) } else { (44., 540.) };
        let landing = div()
            .flex()
            .flex_col()
            .flex_none()
            .w((page.width - px(margins)).min(px(widest)))
            .m_auto()
            .child(intro(narrow))
            .child(self.render_form(window, cx));
        theme::page()
            .relative()
            .child(
                div()
                    .id("lobby")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .relative()
                            .min_h_full()
                            .flex()
                            .flex_col()
                            .child(backdrop(&self.place).absolute().inset_0())
                            .child(mast)
                            .child(landing)
                            .child(div().flex_none().h(theme::fluid(
                                24.,
                                share(page.height, 0.07),
                                85.,
                            ))),
                    ),
            )
            // Also moves what Tab leads to into view.
            .vertical_scrollbar(&self.scroll)
            .child(self.toast.clone())
    }
}
