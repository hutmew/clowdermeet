//! Choosing the microphone, the camera and the speaker, and how loud the microphone is.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::Popover;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, EventEmitter, Pixels, Role, SharedString, Task,
    TestSupportExt as _, Window, canvas, div, px,
};
use tokio::sync::watch;

use super::button::Button;
use super::icon::{self, Icon};
use super::people_picker::SELECT;
use super::popup::{Choice, list, menu};
use super::space::Space;
use super::theme::{self, Typed as _};
use super::words::DEVICES;
use super::words::entry::devices as words;
use crate::call::{Device, DeviceChoice, DeviceId, DeviceKind, Devices};

/// Something may be plugged in while somebody looks at the lists.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
const BARS: usize = 32;

/// The three fields, on the page before joining and in the dialog during a call. They only say what somebody wants:
/// whoever shows them does it, and tells them with `set_choice`. The lists stay up to date for as long as this lives.
pub struct DeviceFields {
    choice: DeviceChoice,
    lists: Lists,
    /// How many bars of the meter are lit.
    lit: usize,
    measuring: Option<Task<()>>,
    /// Of the fields. The list below one is as wide.
    width: Pixels,
    _looking: Task<()>,
}

/// Somebody has chosen this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen(pub DeviceKind, pub DeviceId);

impl EventEmitter<Chosen> for DeviceFields {}

#[derive(PartialEq, Eq)]
struct Lists {
    microphones: Vec<Device>,
    cameras: Vec<Device>,
    speakers: Vec<Device>,
}

impl Lists {
    fn of(devices: &dyn Devices) -> Self {
        Self {
            microphones: devices.list(DeviceKind::Microphone),
            cameras: devices.list(DeviceKind::Camera),
            speakers: devices.list(DeviceKind::Speaker),
        }
    }

    fn get(&self, kind: DeviceKind) -> &[Device] {
        match kind {
            DeviceKind::Microphone => &self.microphones,
            DeviceKind::Camera => &self.cameras,
            DeviceKind::Speaker => &self.speakers,
        }
    }
}

impl DeviceFields {
    pub fn new(choice: DeviceChoice, devices: Rc<dyn Devices>, cx: &mut Context<Self>) -> Self {
        let lists = Lists::of(&*devices);
        let looking = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_AGAIN).await;
                let lists = Lists::of(&*devices);
                let Ok(()) = this.update(cx, |this, cx| {
                    if this.lists != lists {
                        this.lists = lists;
                        cx.notify();
                    }
                }) else {
                    return;
                };
            }
        });
        Self {
            choice,
            lists,
            lit: 0,
            measuring: None,
            width: px(208.),
            _looking: looking,
        }
    }

    /// Those that there are now, the one of the system first.
    pub fn list(&self, kind: DeviceKind) -> &[Device] {
        self.lists.get(kind)
    }

    pub fn set_choice(&mut self, choice: DeviceChoice, cx: &mut Context<Self>) {
        if self.choice != choice {
            self.choice = choice;
            cx.notify();
        }
    }

    /// Of the microphone: `Devices::level` before a call, and `CallControl::level` during one. The meter is empty
    /// without it. Take it away when the fields are not shown, because the microphone is open for as long as this is.
    pub fn set_level(&mut self, level: Option<watch::Receiver<f32>>, cx: &mut Context<Self>) {
        self.lit = 0;
        self.measuring = level.map(|mut level| {
            cx.spawn(async move |this, cx| {
                loop {
                    let now = *level.borrow_and_update();
                    let Ok(()) = this.update(cx, |this, cx| this.light(now, cx)) else {
                        return;
                    };
                    if level.changed().await.is_err() {
                        break;
                    }
                }
                // The microphone has gone away.
                let _ = this.update(cx, |this, cx| this.light(0., cx));
            })
        });
        cx.notify();
    }

    fn light(&mut self, level: f32, cx: &mut Context<Self>) {
        let lit = (level.clamp(0., 1.) * BARS as f32).round() as usize;
        if self.lit != lit {
            self.lit = lit;
            cx.notify();
        }
    }

    fn render_field(&self, kind: DeviceKind, space: Space, cx: &mut Context<Self>) -> Div {
        let id = match kind {
            DeviceKind::Microphone => "device-microphone",
            DeviceKind::Camera => "device-camera",
            DeviceKind::Speaker => "device-speaker",
        };
        let label = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .typed(theme::LABEL)
            .child(icon_of(kind).view(icon::SMALL, theme::TEXT))
            .child(words::name(kind));
        let picker = self.render_picker(id, kind, space, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(label)
            .child(picker)
            .when(kind == DeviceKind::Microphone, |field| {
                field.child(meter(self.lit))
            })
    }

    fn render_picker(
        &self,
        id: &'static str,
        kind: DeviceKind,
        space: Space,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let devices = self.lists.get(kind);
        // One that has been taken away is still wanted, and until it is back the one of the system stands in for it.
        let wanted = self.choice.get(kind);
        let present = devices.iter().find(|device| device.id == *wanted);
        let present = present.or(devices.first());
        let shown: SharedString = match present {
            Some(device) => device.name.clone().into(),
            None => words::NONE.into(),
        };
        let name = format!("{}：{shown}", words::name(kind));
        // As high as an input: in a small window its letters are larger.
        let (size, height) = if space.is_small() {
            (16., 48.)
        } else {
            (14., 45.)
        };
        let button = Button::new(id, name, SELECT)
            .w_full()
            .min_h(px(height))
            .px(px(12.))
            .justify_between()
            .child(div().min_w_0().truncate().text_size(px(size)).child(shown))
            .icon(Icon::Down, icon::SMALL);
        let Some(present) = present else {
            return button.enabled(false).into_any_element();
        };
        let choices = devices.iter().enumerate().map(|(at, device)| {
            let (fields, id) = (cx.entity(), device.id.clone());
            let choose = move |_: &mut Window, cx: &mut App| {
                let chosen = Chosen(kind, id.clone());
                fields.update(cx, |_, cx| cx.emit(chosen));
            };
            line(at, device, &present.id, choose)
        });
        let choices = choices.collect();
        // The list is as wide as its button, which has been drawn before it opens.
        let fields = cx.entity();
        let measure = canvas(
            move |bounds, _, cx| fields.update(cx, |fields, _| fields.width = bounds.size.width),
            |_, _, _, _| {},
        );
        div()
            .relative()
            .child(measure.absolute().size_full())
            .child(list((id, 0usize), button, choices, self.width, space).w_full())
            .into_any_element()
    }
}

impl Render for DeviceFields {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let kinds = [
            DeviceKind::Microphone,
            DeviceKind::Camera,
            DeviceKind::Speaker,
        ];
        div()
            .id("devices")
            .test_support()
            .flex()
            .flex_col()
            .gap(px(14.))
            .children(kinds.map(|kind| self.render_field(kind, space, cx)))
    }
}

/// How loud the microphone is, from left to right.
fn meter(lit: usize) -> impl IntoElement {
    div()
        .id("level")
        .role(Role::Meter)
        .aria_numeric_value(lit as f64 / BARS as f64)
        .aria_label(words::name(DeviceKind::Microphone))
        .test_support()
        .flex()
        .gap(px(2.))
        .h(px(6.))
        .mx(px(1.))
        .my(px(4.))
        .children((0..BARS).map(|at| {
            let color = if at < lit { theme::GOOD } else { theme::LINE };
            div().flex_1().rounded(px(2.)).bg(color)
        }))
}

/// One device of a list, with a tick at the present one.
fn line(
    at: usize,
    device: &Device,
    present: &DeviceId,
    choose: impl Fn(&mut Window, &mut App) + 'static,
) -> Choice {
    Choice {
        chosen: Some(device.id == *present),
        ..Choice::new(format!("device-{at}"), None, device.name.clone(), choose)
    }
}

/// The menu that opens above `arrow`, the small button beside the microphone or the camera of a call: a line for each
/// device, a tick at the present one, and the way to all settings below them.
pub fn device_menu(
    kind: DeviceKind,
    arrow: Button,
    present: &DeviceId,
    devices: Vec<Device>,
    choose: impl Fn(DeviceId, &mut Window, &mut App) + Clone + 'static,
    all_settings: impl Fn(&mut Window, &mut App) + 'static,
    space: Space,
) -> Popover {
    let id = match kind {
        DeviceKind::Microphone => "microphone-menu",
        DeviceKind::Camera => "camera-menu",
        DeviceKind::Speaker => "speaker-menu",
    };
    let lines = devices.iter().enumerate().map(|(at, device)| {
        let (id, choose) = (device.id.clone(), choose.clone());
        let choose = move |window: &mut Window, cx: &mut App| choose(id.clone(), window, cx);
        Choice {
            icon: Some(icon_of(kind)),
            ..line(at, device, present, choose)
        }
    });
    let settings = Choice::new("device-settings", Icon::Settings, DEVICES, all_settings);
    let choices = lines.chain([settings]).collect();
    menu(
        id,
        arrow,
        true,
        Some(words::name(kind).into()),
        choices,
        space,
    )
}

fn icon_of(kind: DeviceKind) -> Icon {
    match kind {
        DeviceKind::Microphone => Icon::Mic,
        DeviceKind::Camera => Icon::Camera,
        DeviceKind::Speaker => Icon::Volume,
    }
}
