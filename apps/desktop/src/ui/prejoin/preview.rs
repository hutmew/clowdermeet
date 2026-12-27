//! The own microphone and camera before a call: whether they are on, what the camera shows, and why they do not work.

use std::future::Future;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, Pixels, Role, Subscription, Task, TestSupportExt as _,
    div, px,
};

use crate::call::{
    Choices, DeviceId, DeviceKind, Devices, MediaFailure, Preview, PreviewState, VideoFeed,
};
use crate::permission::Permission;
use crate::ui::button::{Button, Skin};
use crate::ui::devices::{Chosen, DeviceFields};
use crate::ui::icon::{self, Icon};
use crate::ui::parts::initial;
use crate::ui::shared::Calls;
use crate::ui::space::Space;
use crate::ui::theme::{self, Typed as _};
use crate::ui::video::VideoTile;
use crate::ui::words::DEVICES;
use crate::ui::words::entry::{devices, preview as words};

/// What somebody has on and has chosen before they join, and what is open of it.
pub struct OwnDevices {
    devices: Rc<dyn Devices>,
    calls: Entity<Calls>,
    choices: Choices,
    fields: Entity<DeviceFields>,
    /// Somebody gets ready here. Otherwise nothing is open: a call has the devices, or nobody can join.
    in_use: bool,
    /// Undecided as long as nobody has asked macOS.
    permission: Permission,
    asking: Option<Task<()>>,
    camera: Option<OwnCamera>,
    camera_failure: Option<MediaFailure>,
    microphones: Vec<DeviceId>,
    /// The microphone of the meter, and which there were when it was opened. Another one may stand in for it by now.
    measured: Option<(DeviceId, Vec<DeviceId>)>,
    /// None until somebody opens or closes the fields.
    shows_fields: Option<bool>,
    has_room: bool,
    _subscriptions: [Subscription; 2],
}

struct OwnCamera {
    preview: Preview,
    /// Once it shows something.
    tile: Option<Entity<VideoTile>>,
    _state: Task<()>,
}

/// Somebody has tried to switch something on that macOS does not let us use.
pub struct Refused;

impl EventEmitter<Refused> for OwnDevices {}

impl OwnDevices {
    pub fn new(
        choices: Choices,
        devices: Rc<dyn Devices>,
        calls: Entity<Calls>,
        cx: &mut Context<Self>,
    ) -> Self {
        let fields = cx.new(|cx| DeviceFields::new(choices.devices.clone(), devices.clone(), cx));
        let subscriptions = [
            cx.subscribe(&fields, |this, _, Chosen(kind, id), cx| {
                this.choose(*kind, id.clone(), cx);
            }),
            cx.observe(&fields, |this, _, cx| this.look_at_list(cx)),
        ];
        let mut own = Self {
            devices,
            calls,
            choices,
            fields,
            in_use: false,
            permission: Permission::Undecided,
            asking: None,
            camera: None,
            camera_failure: None,
            microphones: Vec::new(),
            measured: None,
            shows_fields: None,
            has_room: false,
            _subscriptions: subscriptions,
        };
        own.look_at_list(cx);
        own
    }

    /// What goes along into the call.
    pub fn choices(&self) -> &Choices {
        &self.choices
    }

    /// With room the fields are open by themselves, as long as nobody opens or closes them.
    pub fn set_room(&mut self, has_room: bool, cx: &mut Context<Self>) {
        if self.has_room != has_room {
            self.has_room = has_room;
            self.follow(cx);
            cx.notify();
        }
    }

    /// Whether somebody gets ready here now. The first time macOS asks for the microphone, as a browser does.
    pub fn set_in_use(&mut self, in_use: bool, cx: &mut Context<Self>) {
        if self.in_use == in_use {
            return;
        }
        self.in_use = in_use;
        if in_use && self.asking.is_none() {
            self.ask(cx);
        }
        self.follow(cx);
        cx.notify();
    }

    /// For somebody who joins. Over when the camera is closed, so that the call can open it.
    pub fn close(&mut self, cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        let preview = self.camera.take().map(|camera| camera.preview);
        self.set_in_use(false, cx);
        async move {
            if let Some(preview) = preview {
                preview.close().await;
            }
        }
    }

    /// What does not work, of the microphone and of the camera.
    pub fn problems(&self) -> [Option<String>; 2] {
        let microphone = match self.permission {
            Permission::Refused => Some(MediaFailure::Denied),
            _ if self.microphones.is_empty() => Some(MediaFailure::NotFound),
            _ => None,
        };
        devices::before_joining(microphone, self.camera_failure)
    }

    fn is_microphone_on(&self) -> bool {
        self.choices.microphone && self.permission != Permission::Refused
    }

    fn shows_fields(&self) -> bool {
        self.shows_fields
            .unwrap_or(self.has_room && self.permission != Permission::Refused)
    }

    /// macOS only asks people once. After that it gives the same answer again.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let mut answer = self.devices.microphone();
        self.permission = *answer.borrow_and_update();
        self.look_at_permission();
        self.asking = Some(cx.spawn(async move |this, cx| {
            while answer.changed().await.is_ok() {
                let permission = *answer.borrow_and_update();
                let Ok(()) = this.update(cx, |this, cx| {
                    this.permission = permission;
                    this.look_at_permission();
                    this.follow(cx);
                    cx.notify();
                }) else {
                    return;
                };
            }
        }));
    }

    /// Whoever has refused both reads one sentence about it, before they try the camera.
    fn look_at_permission(&mut self) {
        if self.permission == Permission::Refused && self.devices.camera_is_refused() {
            self.camera_failure = Some(MediaFailure::Denied);
        }
    }

    fn look_at_list(&mut self, cx: &mut Context<Self>) {
        let microphones = self.fields.read(cx).list(DeviceKind::Microphone);
        if !microphones
            .iter()
            .map(|device| &device.id)
            .eq(&self.microphones)
        {
            self.microphones = microphones.iter().map(|device| device.id.clone()).collect();
            self.follow(cx);
            cx.notify();
        }
    }

    fn press_microphone(&mut self, cx: &mut Context<Self>) {
        if self.permission == Permission::Refused {
            self.ask(cx);
            match self.permission {
                Permission::Refused => cx.emit(Refused),
                _ => self.choices.microphone = true,
            }
        } else {
            self.choices.microphone = !self.choices.microphone;
        }
        self.follow(cx);
        cx.notify();
    }

    fn press_camera(&mut self, cx: &mut Context<Self>) {
        self.choices.camera = !self.choices.camera;
        self.follow(cx);
        cx.notify();
    }

    fn press_settings(&mut self, cx: &mut Context<Self>) {
        self.shows_fields = Some(!self.shows_fields());
        self.follow(cx);
        cx.notify();
    }

    fn choose(&mut self, kind: DeviceKind, id: DeviceId, cx: &mut Context<Self>) {
        self.choices.devices.set(kind, id.clone());
        // For the next meeting too.
        self.calls
            .update(cx, |calls, _| calls.devices.set(kind, id));
        let choice = self.choices.devices.clone();
        self.fields
            .update(cx, |fields, cx| fields.set_choice(choice, cx));
        if kind == DeviceKind::Camera {
            self.camera = None;
        }
        self.follow(cx);
        cx.notify();
    }

    /// Opens and closes what has to be open now.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let shows_camera = self.in_use && self.choices.camera;
        match (shows_camera, &self.camera) {
            (true, None) => self.open_camera(cx),
            (false, Some(_)) => self.camera = None,
            _ => {}
        }
        // Only while somebody looks at the meter.
        let is_measured = self.in_use
            && self.shows_fields()
            && self.choices.microphone
            && self.permission == Permission::Granted
            && !self.microphones.is_empty();
        let measured = is_measured.then(|| {
            let microphone = self.choices.devices.microphone.clone();
            (microphone, self.microphones.clone())
        });
        if measured != self.measured {
            self.measured = measured;
            let microphone = self.measured.as_ref().map(|(microphone, _)| microphone);
            let devices = &self.devices;
            self.fields.update(cx, |fields, cx| {
                // The old one is closed before another one opens.
                fields.set_level(None, cx);
                fields.set_level(microphone.map(|microphone| devices.level(microphone)), cx);
            });
        }
    }

    fn open_camera(&mut self, cx: &mut Context<Self>) {
        let preview = self.devices.camera(&self.choices.devices.camera);
        let mut state = preview.state.clone();
        let watching = cx.spawn(async move |this, cx| {
            loop {
                let now = state.borrow_and_update().clone();
                let Ok(()) = this.update(cx, |this, cx| match now {
                    PreviewState::Opening => {}
                    PreviewState::Showing(feed) => this.show_camera(feed, cx),
                    PreviewState::Failed(failure) => this.lose_camera(failure, cx),
                }) else {
                    return;
                };
                if state.changed().await.is_err() {
                    return;
                }
            }
        });
        self.camera = Some(OwnCamera {
            preview,
            tile: None,
            _state: watching,
        });
    }

    fn show_camera(&mut self, feed: VideoFeed, cx: &mut Context<Self>) {
        if let Some(camera) = &mut self.camera {
            camera.tile = Some(cx.new(|cx| VideoTile::new(feed, cx)));
            self.camera_failure = None;
            cx.notify();
        }
    }

    fn lose_camera(&mut self, failure: MediaFailure, cx: &mut Context<Self>) {
        self.camera = None;
        self.choices.camera = false;
        self.camera_failure = Some(failure);
        if failure == MediaFailure::Denied {
            cx.emit(Refused);
        }
        cx.notify();
    }
}

/// How the others would see somebody of this name, and the buttons for microphone and camera. As wide as `width`.
pub fn preview(own: &Entity<OwnDevices>, name: &str, width: f32, space: Space, cx: &App) -> Div {
    let narrow = space.is_narrow();
    let own_devices = own.read(cx);
    let tile = own_devices.camera.as_ref();
    let tile = tile.and_then(|camera| camera.tile.clone());
    let radius = px(if narrow { 14. } else { 22. });
    let picture = match tile {
        Some(tile) => div()
            .id("preview")
            .role(Role::Image)
            .aria_label(words::PREVIEW)
            .test_support()
            .absolute()
            .inset_0()
            .child(tile)
            .child(corners(radius))
            .into_any_element(),
        None => {
            let name = match name.trim() {
                "" => words::YOU,
                name => name,
            };
            let letter = space.across(20., 2., 38.);
            match narrow {
                // The buttons lie below it.
                true => initial(name, px(70.), letter).mb(px(22.)),
                false => initial(name, px(100.), letter),
            }
            .into_any_element()
        }
    };
    let button = |id: &'static str, name: &'static str, icon: Icon, is_on: bool| {
        Button::new(id, name, if is_on { ON } else { OFF })
            .tip()
            .size(px(if narrow { 40. } else { 46. }))
            .icon(icon, icon::NORMAL)
    };
    let press = |act: fn(&mut OwnDevices, &mut Context<OwnDevices>)| {
        let own = own.clone();
        move |_: &_, _: &mut _, cx: &mut App| own.update(cx, act)
    };
    let (microphone, camera) = (own_devices.is_microphone_on(), own_devices.choices.camera);
    let buttons = div()
        .absolute()
        .bottom(px(if narrow { 11. } else { 20. }))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .gap(px(10.))
        .child({
            let icon = if microphone { Icon::Mic } else { Icon::Muted };
            button(
                "microphone",
                words::microphone(microphone),
                icon,
                microphone,
            )
            .on_click(press(OwnDevices::press_microphone))
        })
        .child({
            let icon = if camera { Icon::Camera } else { Icon::NoCamera };
            button("camera", words::camera(camera), icon, camera)
                .on_click(press(OwnDevices::press_camera))
        });
    let frame = div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius)
        .bg(theme::hex(0x252934ff))
        .map(|frame| match narrow {
            true => frame.flex_none().h(px(width / 1.78)),
            false => frame.flex_1().min_h(px(320.)),
        })
        .child(picture)
        .child(buttons);
    let note = div()
        .flex()
        .items_center()
        .gap(px(7.))
        .map(|note| match narrow {
            true => note.mt(px(8.)),
            false => note.mt(px(10.)).mx(px(10.)),
        })
        .typed(theme::SMALL)
        .text_color(theme::QUIET)
        .child(Icon::Info.view(icon::SMALL, theme::QUIET))
        .child(div().min_w_0().child(words::ONLY_FOR_YOU));
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .child(frame)
        .child(note)
}

/// The fields for the devices, which open below their heading.
pub fn settings(own: &Entity<OwnDevices>, cx: &App) -> Div {
    let own_devices = own.read(cx);
    let is_open = own_devices.shows_fields();
    let arrow = if is_open { Icon::Up } else { Icon::Down };
    let press = own.clone();
    let heading = Button::new("device-settings", DEVICES, HEADING)
        .expanded(is_open)
        .w_full()
        .min_h(theme::PART.line_height())
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(Icon::Settings.view(icon::SMALL, theme::TEXT))
                .child(DEVICES),
        )
        .icon(arrow, icon::SMALL)
        .on_click(move |_, _, cx| press.update(cx, |own, cx| own.press_settings(cx)));
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .px(px(16.))
        .py(px(13.))
        .rounded(theme::SMALL_RADIUS)
        .border_1()
        .border_color(theme::LINE)
        .bg(theme::TINT)
        .child(heading)
        .when(is_open, |settings| {
            settings.child(own_devices.fields.clone())
        })
}

/// gpui cannot cut a video at its corners. So the card is painted over them: a frame around the picture, with round
/// corners on its inner side.
fn corners(radius: Pixels) -> Div {
    let width = (radius * 0.42).ceil();
    div()
        .absolute()
        .inset(-width)
        .rounded(radius + width)
        .border(width)
        .border_color(theme::PAPER)
}

const ON: Skin = Skin {
    face: theme::hex(0x11131acf),
    face_hover: theme::hex(0x11131acf),
    line: theme::hex(0xffffff33),
    ink: theme::WHITE,
    ink_hover: theme::WHITE,
    radius: px(28.),
    ..Skin::BARE
};
/// Switched off, so that nobody misses it.
const OFF: Skin = Skin {
    face: theme::hex(0xf9f9f9ff),
    face_hover: theme::hex(0xf9f9f9ff),
    ink: theme::hex(0x252635ff),
    ink_hover: theme::hex(0x252635ff),
    ..ON
};
const HEADING: Skin = Skin {
    face_hover: theme::CLEAR,
    words: theme::PART,
    ..Skin::BARE
};
