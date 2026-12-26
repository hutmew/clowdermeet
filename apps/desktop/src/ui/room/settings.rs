//! The settings of the meeting, over the call.

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, Role, Subscription, Task, TestSupportExt as _, Window, div, px,
};

use super::{Over, RoomView};
use crate::api::Failure;
use crate::ui::button::{Button, Skin};
use crate::ui::dialog::{Opened, Sheet, wide};
use crate::ui::page::problem;
use crate::ui::settings::{MeetingSettings, SettingsEvent};
use crate::ui::theme::{self, Typed as _};
use crate::ui::words::{SETTINGS, meeting as words};

pub(super) struct SettingsDialog {
    opened: Opened,
    content: Content,
}

enum Content {
    Loading(#[expect(dead_code, reason = "dropping it cancels")] Task<()>),
    Failed(Failure),
    Here {
        settings: Entity<MeetingSettings>,
        _subscriptions: [Subscription; 2],
    },
}

impl RoomView {
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.role().can_manage_entry() {
            return;
        }
        let content = self.load_settings(window, cx);
        self.open(
            |opened| Over::Settings(SettingsDialog { opened, content }),
            window,
            cx,
        );
    }

    fn load_settings(&self, window: &mut Window, cx: &mut Context<Self>) -> Content {
        let answer = self.backend.meeting(self.access.room.clone());
        Content::Loading(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let content = match answer {
                    Ok(meeting) => {
                        let (backend, login) = (this.backend.clone(), this.login.clone());
                        let toast = this.toast.clone();
                        let settings = cx.new(|cx| {
                            MeetingSettings::new(meeting, backend, login, toast, window, cx)
                        });
                        let subscriptions = [
                            cx.subscribe_in(
                                &settings,
                                window,
                                |this, _, SettingsEvent::Gone, window, cx| {
                                    this.close_dialog(window, cx);
                                },
                            ),
                            cx.observe(&settings, |_, _, cx| cx.notify()),
                        ];
                        Content::Here {
                            settings,
                            _subscriptions: subscriptions,
                        }
                    }
                    Err(failure) => {
                        this.login.update(cx, |login, cx| login.heard(&failure, cx));
                        Content::Failed(failure)
                    }
                };
                if let Some(Over::Settings(dialog)) = &mut this.over {
                    dialog.content = content;
                    cx.notify();
                }
            });
        }))
    }

    /// Somebody else has changed them.
    pub(super) fn refresh_settings(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Over::Settings(SettingsDialog {
            content: Content::Here { settings, .. },
            ..
        })) = &self.over
        {
            settings.update(cx, |settings, cx| settings.look_again(window, cx));
        }
    }
}

impl SettingsDialog {
    pub(super) fn close(self, window: &mut Window, cx: &mut Context<RoomView>) {
        self.opened.close(window, cx);
    }

    pub(super) fn render(&self, window: &mut Window, cx: &mut Context<RoomView>) -> AnyElement {
        // One question at a time: it stands in the place of the settings.
        if let Content::Here { settings, .. } = &self.content
            && let Some(question) =
                settings.update(cx, |settings, cx| settings.render_question(window, cx))
        {
            return question;
        }
        let content = match &self.content {
            Content::Loading(_) => div()
                .id("settings-loading")
                .role(Role::Status)
                .aria_label(words::PEOPLE_LOADING)
                .test_support()
                .typed(theme::NOTICE)
                .text_color(theme::QUIET)
                .child(words::PEOPLE_LOADING)
                .into_any_element(),
            Content::Failed(failure) => div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(14.))
                .child(
                    div()
                        .w_full()
                        .child(problem("dialog-problem", failure.to_string())),
                )
                .child(
                    Button::new("reload", "再読み込み", Skin::NORMAL)
                        .min_h(px(38.))
                        .px(px(15.))
                        .child("再読み込み")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let content = this.load_settings(window, cx);
                            if let Some(Over::Settings(dialog)) = &mut this.over {
                                dialog.content = content;
                            }
                            cx.notify();
                        })),
                )
                .into_any_element(),
            Content::Here { settings, .. } => settings.clone().into_any_element(),
        };
        let close = RoomView::closing(cx);
        let done = close.clone();
        let foot = div().flex().child(
            wide(Button::new("settings-done", "完了", Skin::PRIMARY))
                .child("完了")
                .on_click(move |_, window, cx| done(window, cx)),
        );
        let sheet = Sheet {
            id: "settings-dialog",
            title: SETTINGS.into(),
            content,
            foot: Some(foot.into_any_element()),
        };
        sheet
            .render(&self.opened, close, window, cx)
            .into_any_element()
    }
}
