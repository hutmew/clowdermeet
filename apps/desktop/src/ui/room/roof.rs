//! The bar over the pictures: which meeting this is, whether it is recorded, and how it is shown.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{Context, Div, Role, TestSupportExt as _, div, px};

use super::chip::chip;
use super::{Go, Layout, RoomView};
use crate::ui::button::{Button, Skin};
use crate::ui::icon::{self, Icon};
use crate::ui::parts::{brand, home, rule, running_time};
use crate::ui::popup::{Choice, menu_below};
use crate::ui::recording::clock;
use crate::ui::space::Space;
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::DEVICES;

const FULL_SCREEN: &str = "全画面を切り替える";
const LAYOUT: &str = "レイアウト";

impl Layout {
    const ALL: [Self; 2] = [Self::Grid, Self::Stage];

    fn name(self) -> &'static str {
        match self {
            Self::Grid => "グリッド",
            Self::Stage => "ステージ",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Grid => Icon::Grid,
            Self::Stage => Icon::Stage,
        }
    }
}

impl RoomView {
    pub(super) fn render_roof(&self, space: Space, cx: &mut Context<Self>) -> Div {
        let gap = match space {
            _ if space.is_small() => 7.,
            _ if space.is_up_to(1060.) => 9.,
            _ if space.is_up_to(1100.) => 11.,
            _ => 16.,
        };
        let line = || {
            let beside = if space.is_narrow() { 0. } else { 2. };
            (!space.is_small()).then(|| rule(px(23.)).mx(px(beside)))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(gap))
            .min_h(space.roof())
            .when(space.is_low(), |roof| roof.mb(px(5.)))
            .px(space.margin())
            .child(
                home(match space {
                    _ if space.is_small() => div()
                        .flex_none()
                        .child(Icon::Brand.view(px(22.), theme::ACCENT)),
                    _ if space.is_narrow() => brand(px(26.), 18.).gap(px(6.)),
                    _ => brand(px(32.), 22.),
                })
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Go::Home))),
            )
            .children(line())
            .child(self.render_title(space))
            .children(self.render_recording(space, cx))
            .children(line())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(if space.is_narrow() { 2. } else { 5. }))
                    .child(self.render_layouts(space, cx))
                    // Where there is no room for one of them, it is still in the menu of the other bar.
                    .when(!space.is_small(), |tools| {
                        tools.child(tool("open-devices", DEVICES, Icon::Settings).on_click(
                            cx.listener(|this, _, window, cx| this.open_devices(window, cx)),
                        ))
                    })
                    .when(!space.is_up_to(940.), |tools| {
                        tools.child(tool("full-screen", FULL_SCREEN, Icon::FullScreen).on_click(
                            cx.listener(|this, _, window, _| this.toggle_full_screen(window)),
                        ))
                    }),
            )
    }

    fn render_title(&self, space: Space) -> Div {
        let size = match space {
            _ if space.is_small() => 13.,
            _ if space.is_narrow() => 14.,
            _ => 15.,
        };
        let spacing = size * theme::HEADING_SPACING * self.title.chars().count() as f32;
        let running = clock(self.running());
        div()
            .flex()
            .flex_1()
            .items_center()
            .min_w_0()
            .gap(px(if space.is_up_to(940.) { 6. } else { 14. }))
            .child(
                div()
                    .id("title")
                    .role(Role::Heading)
                    .aria_label(self.title.clone())
                    .min_w_0()
                    .truncate()
                    // Text that can be cut off has no space between its letters, so it stands at the end.
                    .pr(px(spacing))
                    .typed(Type::new(size, 600., 1.4))
                    .child(self.title.clone()),
            )
            .when(!space.is_up_to(1060.), |info| {
                info.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(7.))
                        .text_color(theme::QUIET)
                        .child(self.render_signal())
                        .child(
                            running_time(running.clone(), Type::new(13., 400., 1.6))
                                .id("call-time")
                                .role(Role::Timer)
                                .aria_label(["通話時間", &running].join(" "))
                                .test_support(),
                        ),
                )
            })
    }

    fn render_signal(&self) -> impl IntoElement + use<> {
        let bars = match self.is_reconnecting() {
            true => 0,
            false => self.state.signal,
        };
        div()
            .id("signal")
            .role(Role::Image)
            .aria_label(match bars {
                0 => "接続が切れています",
                1 | 2 => "接続が不安定です",
                _ => "接続良好",
            })
            .test_support()
            .flex()
            .flex_none()
            .items_end()
            .gap(px(2.))
            .h(px(13.))
            .children([(1, 4.), (2, 7.), (3, 10.), (4, 13.)].map(|(bar, height)| {
                div()
                    .w(px(3.))
                    .h(px(height))
                    .rounded(px(1.5))
                    .bg(theme::GOOD)
                    // One that is missing is faint.
                    .when(bar > bars, |bar| bar.opacity(0.3))
            }))
    }

    fn render_recording(
        &self,
        space: Space,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let room = cx.entity();
        let chip = chip(
            self.role(),
            self.state.recording.as_ref(),
            self.asked(),
            self.server_clock.now(),
            space,
            &self.focus.recording,
            Rc::new(move |request, _, cx| room.update(cx, |room, cx| room.ask(request, cx))),
        )?;
        let phase = self.recording();
        // A screen reader says it as soon as it changes.
        Some(match phase.is_active() {
            true => div()
                .flex_none()
                .id("recording-notice")
                .role(Role::Status)
                .aria_label(phase.name())
                .test_support()
                .child(chip)
                .into_any_element(),
            false => chip,
        })
    }

    fn render_layouts(&self, space: Space, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let [margin, padding, gap] = match space {
            _ if space.is_small() => [0., 2., 0.],
            _ if space.is_up_to(930.) => [4., 3., 2.],
            _ => [8., 3., 2.],
        };
        let button = |at: usize, layout: Layout| {
            let chosen = layout == self.layout;
            let id = match layout {
                Layout::Grid => "grid",
                Layout::Stage => "stage",
            };
            let button = Button::new(id, layout.name(), if chosen { CHOSEN } else { OTHER })
                .on(chosen)
                .tip_of(format!("{} ({})", layout.name(), at + 1))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_layout(layout, window, cx);
                }));
            match space {
                _ if space.is_small() => button.w(px(35.)).h(px(30.)).icon(layout.icon(), px(16.)),
                _ if space.is_up_to(930.) => {
                    button.w(px(40.)).h(px(31.)).icon(layout.icon(), px(18.))
                }
                _ => button
                    .h(px(32.))
                    .px(px(if space.is_up_to(1060.) { 10. } else { 14. }))
                    .icon(layout.icon(), px(16.))
                    .child(layout.name()),
            }
        };
        let room = cx.entity();
        let choose = |layout: Layout| {
            let id = match layout {
                Layout::Grid => "choose-grid",
                Layout::Stage => "choose-stage",
            };
            let room = room.clone();
            Choice {
                chosen: Some(layout == self.layout),
                ..Choice::new(id, layout.icon(), layout.name(), move |window, cx| {
                    room.update(cx, |room, cx| room.set_layout(layout, window, cx));
                })
            }
        };
        div()
            .id("layouts")
            .role(Role::Group)
            .aria_label("会議の表示")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(gap))
            .p(px(padding))
            .mr(px(margin))
            .rounded(px(24.))
            .border_1()
            .border_color(theme::LINE)
            .bg(theme::SWITCH)
            .children(
                Layout::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(at, layout)| button(at, layout)),
            )
            .child(
                menu_below(
                    "layout-menu",
                    LAYOUT.into(),
                    Layout::ALL.map(choose).into(),
                    space,
                )
                // Below the line around the buttons, and not below what it encloses.
                .bottom(px(-1.))
                .open(self.choosing_layout)
                .on_open_change({
                    let room = room.clone();
                    move |open, _, cx| {
                        room.update(cx, |room, cx| {
                            room.choosing_layout = *open;
                            cx.notify();
                        });
                    }
                }),
            )
    }

    /// How long we have been in this call.
    fn running(&self) -> Duration {
        let now = (self.shared.outside.now)();
        now.duration_since(self.stay.since).unwrap_or_default()
    }
}

fn tool(id: &'static str, name: &'static str, icon: Icon) -> Button {
    Button::new(id, name, Skin::BARE)
        .tip()
        .size(px(36.))
        .icon(icon, icon::NORMAL)
}

const OTHER: Skin = Skin {
    ink: theme::QUIET,
    ink_hover: theme::QUIET,
    radius: px(18.),
    words: Type::new(12., 550., 1.4),
    ..Skin::BARE
};
const CHOSEN: Skin = Skin {
    face: theme::ACTION,
    face_hover: theme::ACTION,
    ink: theme::INK,
    ink_hover: theme::INK,
    words: Type::new(12., 650., 1.4),
    ..OTHER
};
