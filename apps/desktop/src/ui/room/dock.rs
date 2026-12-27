//! The bar with the controls under the pictures.

use gpui_kit::prelude::*;
use gpui_kit::{Context, Div, Role, SharedString, TestSupportExt as _, Window, div, px};

use super::RoomView;
use super::devices::ARROW_ICON;
use super::panel::Panel;
use crate::call::{Camera, Command, DeviceKind, Microphone, screen};
use crate::ui::assistant::Voice;
use crate::ui::button::{Button, Skin};
use crate::ui::icon::Icon;
use crate::ui::parts::rule;
use crate::ui::popup::{Choice, menu};
use crate::ui::space::Space;
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::{
    DEVICES, RECORDINGS, SETTINGS, SOURCE, account::LOG_IN, role_name, room as words,
};

/// The measures of the bar in a window of this size.
#[derive(Clone, Copy)]
struct Controls {
    height: f32,
    least: f32,
    padding: f32,
    icon: f32,
    /// Only squares with icons.
    square: Option<f32>,
}

impl Controls {
    fn of(space: Space) -> Self {
        let square = space
            .is_small()
            .then(|| space.across(37., 10.5, 46.).as_f32());
        Self {
            height: match space {
                _ if space.is_low() => 38.,
                _ => square.unwrap_or(44.),
            },
            least: if space.is_up_to(940.) { 40. } else { 44. },
            padding: if space.is_up_to(940.) { 10. } else { 13. },
            icon: if square.is_some() { 20. } else { 21. },
            square,
        }
    }

    fn dress(self, button: Button, icon: Icon) -> Button {
        let button = button.h(px(self.height)).icon(icon, px(self.icon));
        match self.square {
            Some(width) => button.w(px(width)),
            None => button.min_w(px(self.least)).px(px(self.padding)),
        }
    }

    /// For the two at the ends, which are the ones that lose their round ends in a small window.
    fn end(self, skin: Skin) -> Skin {
        match self.square {
            Some(_) => Skin {
                radius: theme::SMALL_RADIUS,
                ..skin
            },
            None => skin,
        }
    }
}

impl RoomView {
    pub(super) fn render_dock(&self, space: Space, cx: &mut Context<Self>) -> Div {
        let sizes = Controls::of(space);
        let controls = self.render_controls(sizes, space, cx);
        let leave = {
            let skin = sizes.end(LEAVE);
            let height = match space {
                _ if space.is_low() || space.is_narrow() => sizes.height,
                _ => 48.,
            };
            let leave = Button::new("leave", "退出", skin)
                .h(px(height))
                .icon(Icon::Leave, px(22.))
                .on_click(cx.listener(|this, _, _, _| this.control.send(Command::Leave)));
            match space {
                _ if space.is_small() => leave.tip().w(space.across(50., 13.3, 72.)),
                _ => leave
                    .gap(px(9.))
                    .px(px(if space.is_narrow() { 18. } else { 22. }))
                    .child("退出"),
            }
        };
        let dock = div()
            .flex()
            .flex_none()
            .items_center()
            .h(space.dock())
            .px(space.margin());
        match space.is_narrow() {
            true => dock
                .justify_center()
                .gap(px(8.))
                .child(controls)
                .child(leave),
            false => dock
                .gap(px(12.))
                .child(self.render_ourselves(space))
                .child(controls)
                .child(div().flex().flex_1().min_w_0().justify_end().child(leave)),
        }
    }

    fn render_ourselves(&self, space: Space) -> Div {
        let (size, share) = match space.is_up_to(1100.) {
            true => (px(32.), 11.),
            false => (px(36.), 15.),
        };
        let ourselves = div().flex().flex_1().items_center().gap(px(10.)).min_w_0();
        let Some(us) = self.state.members.iter().find(|member| member.is_self) else {
            return ourselves;
        };
        let face = self.render_face("own-camera", us, size, theme::BG);
        ourselves.child(face).child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .max_w(space.across(0., share, f32::MAX))
                        .truncate()
                        .typed(Type::new(13., 700., 1.5))
                        .child(us.name.clone()),
                )
                .child(
                    div()
                        .id("own-role")
                        .role(Role::Label)
                        .aria_label(role_name(self.role()))
                        .test_support()
                        .typed(Type::new(11., 400., 1.6))
                        .text_color(theme::QUIET)
                        .child(role_name(self.role())),
                ),
        )
    }

    fn render_controls(
        &self,
        sizes: Controls,
        space: Space,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let bare = space.is_narrow() || space.is_low();
        let panel = self.panel();
        let control = |id, icon, name: SharedString, on: bool| {
            let skin = if on { SELECTED } else { CONTROL };
            sizes.dress(Button::new(id, name, skin).tip(), icon)
        };
        let shares = self.state.sharing;
        let (id, name) = match shares {
            true => ("stop-sharing", "共有を停止"),
            false => ("share", "画面を共有"),
        };
        let share = control(id, Icon::Share, name.into(), shares)
            .track_focus(&self.focus.share)
            .on_click(cx.listener(move |this, _, _, cx| this.set_sharing(!shares, cx)));
        let share = screen::can_share().then_some(share);
        let count = self.state.members.len();
        let count = match &self.assistant {
            Some(_) if !self.is_alone() => format!("{count} + AI"),
            _ => count.to_string(),
        };
        let is_open = panel == Some(Panel::People);
        let people = control(
            "people",
            Icon::People,
            words::people_button(&count).into(),
            is_open,
        )
        .on(is_open)
        .tip_of("参加者")
        .track_focus(&self.focus.people)
        .when(!space.is_small(), |button| {
            let size = if space.is_narrow() { 11. } else { 12. };
            button.child(div().typed(Type::new(size, 550., 1.4)).child(count))
        })
        .when(self.has_requests(), |button| button.child(Self::dot()))
        .on_click(cx.listener(|this, _, window, cx| this.toggle_people(window, cx)));
        let written = self.assistant.as_ref().map(|assistant| {
            let is_open = matches!(panel, Some(Panel::Notes | Panel::Transcript));
            let wants_to_speak = panel.is_none() && matches!(assistant.voice, Voice::Hand { .. });
            control("notes", Icon::Note, "AI ノートと発言録".into(), is_open)
                .on(is_open)
                .track_focus(&self.focus.notes)
                .when(wants_to_speak, |button| button.child(Self::dot()))
                .on_click(cx.listener(|this, _, window, cx| this.toggle_notes(window, cx)))
        });
        let captions = self
            .assistant
            .as_ref()
            .filter(|_| !space.is_small())
            .map(|_| {
                let is_on = self.look().captions;
                control("captions", Icon::Captions, "字幕".into(), is_on)
                    .on(is_on)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_captions(cx)))
            });
        div()
            .id("controls")
            .role(Role::Group)
            .aria_label("通話の操作")
            .test_support()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(match space {
                _ if space.is_small() => 8.,
                _ if space.is_up_to(940.) => 7.,
                _ => 10.,
            }))
            .rounded(px(40.))
            .when(!bare, |bar| {
                bar.px(px(9.))
                    .py(px(7.))
                    .border_1()
                    .border_color(theme::LINE)
            })
            .when(!space.is_narrow(), |bar| bar.bg(theme::PAPER))
            .child(self.render_microphone(sizes, space, cx))
            .child(self.render_camera(sizes, space, cx))
            .when(!space.is_small(), |bar| bar.child(rule(px(20.)).mx(px(6.))))
            .children(share)
            .child(people)
            .children(written)
            .children(captions)
            .child(self.render_more(sizes, space, cx))
    }

    fn render_microphone(&self, sizes: Controls, space: Space, cx: &mut Context<Self>) -> Div {
        let microphone = self.state.microphone;
        let is_on = match microphone {
            Microphone::On | Microphone::Undecided | Microphone::Unsent { muted: false } => true,
            // Nobody can be muted who may not speak. The button tries again then.
            Microphone::Muted
            | Microphone::Unsent { muted: true }
            | Microphone::Refused
            | Microphone::Unavailable { .. } => false,
        };
        let (id, name, icon) = match is_on {
            true => ("mute", "ミュートする", Icon::Mic),
            false => ("unmute", "ミュートを解除", Icon::Muted),
        };
        // Somebody whom nobody hears must not look as if they were heard.
        let is_heard = microphone == Microphone::On && self.state.microphone_failure.is_none();
        let button = Button::new(id, name, sizes.end(half(!is_heard)))
            .tip()
            .track_focus(&self.focus.microphone)
            .on_click(cx.listener(move |this, _, _, cx| match microphone {
                Microphone::Unavailable { .. } => this.say("マイクとスピーカーを使えません", cx),
                Microphone::Refused => this.control.send(Command::TryMicrophone),
                _ => this.control.send(Command::SetMuted(is_on)),
            }));
        let button = sizes.dress(button, icon);
        self.render_split(button, DeviceKind::Microphone, is_heard, sizes, space, cx)
    }

    fn render_camera(&self, sizes: Controls, space: Space, cx: &mut Context<Self>) -> Div {
        let camera = self.state.camera;
        let (id, name, icon) = match camera.is_wanted() {
            true => ("camera-off", "カメラを切る", Icon::Camera),
            false => ("camera-on", "カメラを入れる", Icon::NoCamera),
        };
        // While it opens, somebody can change their mind, and must not look as if they were seen.
        let is_seen = camera == Camera::On;
        let button = Button::new(id, name, sizes.end(half(!is_seen)))
            .tip()
            .track_focus(&self.focus.camera)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_camera(!camera.is_wanted(), cx);
            }));
        let button = sizes.dress(button, icon);
        self.render_split(button, DeviceKind::Camera, is_seen, sizes, space, cx)
    }

    /// The button and the small one beside it, on one face.
    fn render_split(
        &self,
        button: Button,
        kind: DeviceKind,
        is_on: bool,
        sizes: Controls,
        space: Space,
        cx: &mut Context<Self>,
    ) -> Div {
        let (button, radius) = match sizes.square {
            Some(_) => (button, theme::SMALL_RADIUS),
            None => {
                let end = if space.is_up_to(940.) { 5. } else { 9. };
                (button.pl(px(14.)).pr(px(end)), CONTROL.radius)
            }
        };
        let arrow = |arrow: Button| {
            arrow
                .h(px(sizes.height))
                .pl(px(4.))
                .pr(px(9.))
                .icon(ARROW_ICON, px(14.))
        };
        let menu = sizes
            .square
            .is_none()
            .then(|| self.render_device_menu(kind, arrow, space, cx));
        div()
            .flex()
            .flex_none()
            .items_center()
            .rounded(radius)
            .map(|split| match is_on {
                true => split
                    .bg(theme::FLOAT)
                    .hover(|split| split.bg(theme::CONTROL_HOVER)),
                false => split.bg(theme::RED_BG),
            })
            .child(button)
            .children(menu)
    }

    fn render_more(
        &self,
        sizes: Controls,
        space: Space,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let room = cx.entity();
        type Act = fn(&mut RoomView, &mut Window, &mut Context<RoomView>);
        let choice = |id: &'static str, icon: Icon, name: &'static str, act: Act| {
            let room = room.clone();
            Choice::new(id, icon, name, move |window, cx| {
                room.update(cx, |room, cx| act(room, window, cx));
            })
        };
        let captions = self.assistant.as_ref().map(|_| {
            let name = match self.look().captions {
                true => "字幕をオフ",
                false => "字幕をオン",
            };
            choice("more-captions", Icon::Captions, name, |room, _, cx| {
                room.toggle_captions(cx);
            })
        });
        let records = self.right().is_given().then(|| {
            choice(
                "more-records",
                Icon::Folder,
                RECORDINGS,
                RoomView::open_records,
            )
        });
        let devices = choice(
            "more-devices",
            Icon::Settings,
            DEVICES,
            RoomView::open_devices,
        );
        let layout = choice(
            "more-layout",
            Icon::Grid,
            "レイアウト",
            |room, _, cx| {
                room.choosing_layout = true;
                cx.notify();
            },
        );
        let full_screen = choice(
            "more-full-screen",
            Icon::FullScreen,
            "全画面表示",
            |room, window, _| room.toggle_full_screen(window),
        );
        let role = self.role();
        let settings = role.can_manage_entry().then(|| {
            choice(
                "more-settings",
                Icon::People,
                SETTINGS,
                |room, window, cx| {
                    room.open_settings(window, cx);
                },
            )
        });
        // Without an encrypted way to the server there is nothing to press.
        let can_log_in = self.shared.login.read(cx).is_offered();
        let is_guest = role == clowdermeet_protocol::Role::Guest;
        let log_in = (is_guest && can_log_in).then(|| {
            choice("more-login", Icon::People, LOG_IN, |room, window, cx| {
                room.open_login(window, cx);
            })
        });
        let source = choice("more-source", Icon::Link, SOURCE, |room, _, cx| {
            room.shared.outside.show_source(cx);
        });
        let button = Button::new("more", "その他の操作", CONTROL).tip();
        menu(
            "more-menu",
            sizes.dress(button, Icon::More),
            true,
            None,
            records
                .into_iter()
                .chain([devices])
                .chain(captions)
                .chain([layout, full_screen])
                .chain(settings)
                .chain(log_in)
                .chain([source])
                .collect(),
            space,
        )
    }
}

const CONTROL: Skin = Skin {
    face: theme::FLOAT,
    face_hover: theme::CONTROL_HOVER,
    radius: px(40.),
    ..Skin::BARE
};
/// Lies on the face that it shares with the arrow beside it.
const fn half(looks_off: bool) -> Skin {
    let ink = if looks_off { theme::RED } else { theme::TEXT };
    Skin {
        ink,
        ink_hover: ink,
        radius: CONTROL.radius,
        ..Skin::BARE
    }
}
const SELECTED: Skin = Skin {
    face: theme::SOFT,
    face_hover: theme::SOFT,
    ink: theme::ACCENT,
    ink_hover: theme::ACCENT,
    ..CONTROL
};
const LEAVE: Skin = Skin {
    face: theme::LEAVE,
    face_hover: theme::LEAVE_HOVER,
    ink: theme::WHITE,
    ink_hover: theme::WHITE,
    words: Type::new(13., 600., 1.4),
    ..CONTROL
};
