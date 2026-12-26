//! What everybody in the call should know now, between the top bar and the pictures.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Role, SharedString, TestSupportExt as _, div, px};

use super::{Request, RoomView};
use crate::call::Microphone;
use crate::ui::button::{Button, Skin};
use crate::ui::icon::{self, Icon};
use crate::ui::parts::Tone;
use crate::ui::recording;
use crate::ui::space::Space;
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::requests;

const RECONNECTING: &str = "接続が不安定です。再接続しています。";

/// What stands between the others and our voice, if the person can do something about it or it may
/// end soon.
fn microphone_problem(microphone: Microphone) -> Option<&'static str> {
    match microphone {
        Microphone::Refused => Some("マイクが使えません。設定でマイクを許可してください。"),
        Microphone::Undecided => Some(
            "マイクの使用がまだ許可されていません。macOS の確認画面で許可するまで、あなたの声は届きません。",
        ),
        Microphone::Unsent { .. } => Some(
            "マイクの音声を送信できていないため、あなたの声は誰にも届いていません。自動でもう一度試します。",
        ),
        Microphone::Unavailable => {
            Some("マイクとスピーカーを使えません。声を届けることも、聞くこともできません。")
        }
        Microphone::On | Microphone::Muted => None,
    }
}

/// Which notices somebody has closed. Each comes back when it has something new to say.
#[derive(Default)]
pub(super) struct Closed {
    pub(super) reconnecting: bool,
    pub(super) microphone: Option<Microphone>,
}

impl RoomView {
    pub(super) fn render_notices(&self, space: Space, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let button = |id, name: &'static str, ink| {
            let skin = Skin {
                ink,
                ink_hover: ink,
                words: Type::new(if space.is_small() { 11. } else { 13. }, 550., 1.4),
                ..Skin::NORMAL
            };
            Button::new(id, name, skin)
                .min_h(px(28.))
                .px(px(if space.is_small() { 7. } else { 16. }))
                .child(name)
        };
        let close = |id, ink, close: fn(&mut Self)| {
            button(id, "閉じる", ink)
                .ml_auto()
                .on_click(cx.listener(move |this, _, _, cx| {
                    close(this);
                    cx.notify();
                }))
        };
        let mut bars = Vec::new();
        if self.is_reconnecting() && !self.closed.reconnecting {
            let close = close("close-connection", theme::ACCENT, |room| {
                room.closed.reconnecting = true
            });
            bars.push(bar(
                "connection-notice",
                RECONNECTING,
                Tone::Calm,
                Some(close),
                space,
            ));
        }
        let microphone = self.state.microphone;
        let problem =
            microphone_problem(microphone).filter(|_| self.closed.microphone != Some(microphone));
        if let Some(text) = problem {
            // Whoever believes to be heard and is not must not lose sight of it.
            let (tone, close) = match microphone {
                Microphone::Unsent { .. } => (Tone::Problem, None),
                _ => {
                    let close = close("close-microphone", theme::ACCENT, |room| {
                        room.closed.microphone = Some(room.state.microphone);
                    });
                    (Tone::Calm, Some(close))
                }
            };
            bars.push(bar("microphone-notice", text, tone, close, space));
        }
        if let Some(text) = recording::problem(self.state.recording.as_ref()) {
            // While the recording goes on, the mark in the top bar has the other name.
            let id = match self.recording().is_active() {
                true => "video-lost",
                false => "recording-notice",
            };
            bars.push(bar(id, text, Tone::Problem, None, space));
        }
        if let Some(count) = self.announced() {
            let show = button("show-requests", "確認する", theme::ACCENT)
                .ml_auto()
                .on_click(cx.listener(|this, _, window, cx| this.open_requests(window, cx)));
            let close = close("close-requests", theme::ACCENT, Self::close_announcement)
                // Beside the other one, which stands at the end already.
                .ml_0();
            let line = bar_with(
                "requests-notice",
                requests::line(count),
                Tone::Calm,
                Role::Status,
                vec![show, close],
                space,
            );
            bars.push(line);
        }
        if let Request::Failed(failure) = &self.request {
            let close = close("close-request", theme::RED, |room| {
                room.request = Request::None
            });
            let text = failure.to_string();
            bars.push(bar(
                "request-notice",
                text,
                Tone::Problem,
                Some(close),
                space,
            ));
        }
        bars
    }
}

fn bar(
    id: &'static str,
    text: impl Into<SharedString>,
    tone: Tone,
    close: Option<Button>,
    space: Space,
) -> AnyElement {
    let buttons = close.into_iter().collect();
    bar_with(id, text, tone, Role::Alert, buttons, space)
}

fn bar_with(
    id: &'static str,
    text: impl Into<SharedString>,
    tone: Tone,
    role: Role,
    buttons: Vec<Button>,
    space: Space,
) -> AnyElement {
    let text = text.into();
    let (face, ink) = match tone {
        Tone::Calm => (theme::SOFT, theme::ACCENT),
        Tone::Problem => (theme::RED_BG, theme::RED),
    };
    let ([beside, above, gap, below], size, icon) = match space.is_small() {
        true => ([8., 5., 6., 6.], 11., px(15.)),
        false => ([14., 6., 9., 10.], 13., icon::NORMAL),
    };
    div()
        .id(id)
        .role(role)
        .aria_label(text.clone())
        .test_support()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(gap))
        .mx(space.margin())
        .mb(px(below))
        .px(px(beside))
        .py(px(above))
        .rounded(theme::SMALL_RADIUS)
        .bg(face)
        .typed(Type::new(size, 400., 1.7))
        .text_color(ink)
        .child(Icon::Info.view(icon, ink).mt(px(1.)))
        .child(div().min_w_0().child(text))
        .children(buttons)
        .into_any_element()
}
