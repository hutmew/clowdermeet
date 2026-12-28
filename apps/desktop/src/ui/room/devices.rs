//! Choosing another microphone, camera or speaker during a call: the small menus beside the controls, and the dialog
//! with all of it.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, SharedString, Subscription, Task, Window, div, px};

use super::{Over, RoomView};
use crate::call::{Device, DeviceId, DeviceKind, Microphone};
use crate::ui::button::{Button, Skin};
use crate::ui::devices::{Chosen, DeviceFields, device_menu};
use crate::ui::dialog::{Opened, Sheet, problem_in, wide};
use crate::ui::icon::Icon;
use crate::ui::space::Space;
use crate::ui::theme;
use crate::ui::words::DEVICES;
use crate::ui::words::entry::devices::name;
use crate::ui::words::room::choose;

const CHANGED: &str = "機器を変更しました";

/// Something may be plugged in while the menu is open.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// The menu beside the microphone or the camera, while it is open.
pub(super) struct DeviceMenu {
    kind: DeviceKind,
    devices: Vec<Device>,
    _looking: Task<()>,
}

/// A device that the call does not use yet.
pub(super) struct Switching {
    kind: DeviceKind,
    to: DeviceId,
    /// The dialog shows by itself that it worked.
    from_menu: bool,
}

pub(super) struct DevicesDialog {
    opened: Opened,
    fields: Entity<DeviceFields>,
    /// The meter shows the microphone.
    measures: bool,
    _chosen: Subscription,
}

impl RoomView {
    pub(super) fn open_devices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Something else is tried now, and the dialog tells what comes of that.
        self.problem = None;
        let devices = self.shared.outside.devices.clone();
        let choice = self.state.devices.clone();
        let fields = cx.new(|cx| DeviceFields::new(choice, devices, cx));
        let chosen = cx.subscribe(&fields, |this, _, Chosen(kind, id), cx| {
            this.choose_device(*kind, id.clone(), false, cx);
        });
        let dialog = |opened| {
            Over::Devices(DevicesDialog {
                opened,
                fields,
                measures: false,
                _chosen: chosen,
            })
        };
        self.open(dialog, window, cx);
        self.follow_devices(cx);
    }

    fn choose_device(
        &mut self,
        kind: DeviceKind,
        to: DeviceId,
        from_menu: bool,
        cx: &mut Context<Self>,
    ) {
        self.problem = None;
        cx.notify();
        if *self.state.devices.get(kind) == to {
            // Whoever chooses it here wants to hear that it is so.
            if from_menu {
                self.say(CHANGED, cx);
            }
            return;
        }
        self.control
            .send(crate::call::Command::Choose(kind, to.clone()));
        self.switching = Some(Switching {
            kind,
            to,
            from_menu,
        });
    }

    /// The call has said what it uses now.
    pub(super) fn follow_devices(&mut self, cx: &mut Context<Self>) {
        let has_switched = |new: &mut Switching| *self.state.devices.get(new.kind) == new.to;
        if let Some(done) = self.switching.take_if(has_switched) {
            // From now on it counts for the next call too.
            self.shared
                .calls
                .update(cx, |calls, _| calls.devices.set(done.kind, done.to));
            if done.from_menu {
                self.say(CHANGED, cx);
            }
        }
        let is_heard =
            self.state.microphone == Microphone::On && self.state.microphone_failure.is_none();
        if let Some(Over::Devices(dialog)) = &mut self.over {
            let choice = self.state.devices.clone();
            let level =
                (is_heard != dialog.measures).then(|| is_heard.then(|| self.control.level()));
            dialog.measures = is_heard;
            dialog.fields.update(cx, |fields, cx| {
                fields.set_choice(choice, cx);
                if let Some(level) = level {
                    fields.set_level(level, cx);
                }
            });
        }
    }

    /// The small button beside the microphone or the camera.
    pub(super) fn render_device_menu(
        &self,
        kind: DeviceKind,
        arrow: impl FnOnce(Button) -> Button,
        space: Space,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = match kind {
            DeviceKind::Microphone => "choose-microphone",
            DeviceKind::Camera => "choose-camera",
            DeviceKind::Speaker => "choose-speaker",
        };
        let open = self.device_menu.as_ref().filter(|menu| menu.kind == kind);
        let devices = open.map(|menu| menu.devices.clone()).unwrap_or_default();
        // One that has been taken away is still wanted, and until it is back the one of the system stands in for it.
        let wanted = self.state.devices.get(kind);
        let present = devices.iter().find(|device| device.id == *wanted);
        let present = present.or(devices.first());
        let present = present.map_or(DeviceId::OfTheSystem, |device| device.id.clone());
        let arrow =
            arrow(Button::new(id, choose(name(kind)), ARROW).tip()).expanded(open.is_some());
        let (choosing, setting, opening) = (cx.entity(), cx.entity(), cx.entity());
        device_menu(
            kind,
            arrow,
            &present,
            devices,
            move |to, _, cx| {
                choosing.update(cx, |room, cx| room.choose_device(kind, to, true, cx));
            },
            move |window, cx| setting.update(cx, |room, cx| room.open_devices(window, cx)),
            space,
        )
        .open(open.is_some())
        .on_open_change(move |open, _, cx| {
            opening.update(cx, |room, cx| room.show_device_menu(kind, *open, cx));
        })
        .into_any_element()
    }

    fn show_device_menu(&mut self, kind: DeviceKind, open: bool, cx: &mut Context<Self>) {
        let is_shown = self.device_menu.as_ref().map(|menu| menu.kind);
        if !open {
            // The other one may have opened in the same moment.
            self.device_menu.take_if(|menu| menu.kind == kind);
        } else if is_shown != Some(kind) {
            let looking = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(LOOK_AGAIN).await;
                    let Ok(()) = this.update(cx, |this, cx| {
                        let devices = this.shared.outside.devices.list(kind);
                        if let Some(menu) = &mut this.device_menu
                            && menu.devices != devices
                        {
                            menu.devices = devices;
                            cx.notify();
                        }
                    }) else {
                        return;
                    };
                }
            });
            self.device_menu = Some(DeviceMenu {
                kind,
                devices: self.shared.outside.devices.list(kind),
                _looking: looking,
            });
        }
        cx.notify();
    }
}

impl DevicesDialog {
    pub(super) fn close(self, window: &mut Window, cx: &mut Context<RoomView>) {
        self.opened.close(window, cx);
    }

    /// The dialog lies over the notices, so it tells itself what did not work.
    pub(super) fn render(
        &self,
        problem: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<RoomView>,
    ) -> AnyElement {
        let content = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .children(problem.map(problem_in))
            .child(self.fields.clone());
        let close = RoomView::closing(cx);
        let done = close.clone();
        let foot = div().flex().child(
            wide(Button::new("devices-done", "完了", Skin::PRIMARY))
                .child("完了")
                .on_click(move |_, window, cx| done(window, cx)),
        );
        let sheet = Sheet {
            id: "devices-dialog",
            title: DEVICES.into(),
            content: content.into_any_element(),
            foot: Some(foot.into_any_element()),
            stays_open: false,
        };
        sheet
            .render(&self.opened, close, window, cx)
            .into_any_element()
    }
}

/// On the face of what it stands beside.
const ARROW: Skin = Skin {
    ink: theme::QUIET,
    ink_hover: theme::QUIET,
    radius: px(0.),
    ..Skin::BARE
};

pub(super) const ARROW_ICON: Icon = Icon::Up;
