//! A few words that go away by themselves.

use gpui_kit::base::TOP_PRIORITY;
use gpui_kit::prelude::*;
use gpui_kit::{Context, Role, SharedString, Task, TestSupportExt as _, Window, deferred, div, px};

use super::theme::{self, Typed as _};

/// Every screen has one, and it is drawn over everything else there, an open dialog too.
pub struct Toast {
    text: Option<SharedString>,
    going: Task<()>,
}

impl Toast {
    pub fn new() -> Self {
        Self {
            text: None,
            going: Task::ready(()),
        }
    }

    pub fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.text = Some(text.into());
        self.going = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(theme::TOAST_TIME).await;
            let _ = this.update(cx, |this, cx| {
                this.text = None;
                cx.notify();
            });
        });
        cx.notify();
    }
}

impl Default for Toast {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for Toast {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let toast = div()
            .absolute()
            .top(px(68.))
            .left(px(18.))
            .right(px(18.))
            .flex()
            .justify_center()
            .children(self.text.clone().map(|text| {
                div()
                    .id("toast")
                    .role(Role::Status)
                    .aria_label(text.clone())
                    .test_support()
                    .px(px(17.))
                    .py(px(10.))
                    .rounded(theme::SMALL_RADIUS)
                    .bg(theme::TEXT)
                    .text_color(theme::BG)
                    .typed(theme::TOAST)
                    .shadow(theme::shadow())
                    .child(text)
            }));
        deferred(toast).with_priority(TOP_PRIORITY)
    }
}
