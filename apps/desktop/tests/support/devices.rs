//! Devices that are not there. Nothing is opened, and macOS asks nothing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use clowdermeet_desktop::call::{
    Device, DeviceId, DeviceKind, Devices, Preview, PreviewEnd, PreviewState,
};
use clowdermeet_desktop::permission::Permission;
use tokio::sync::watch;

pub struct FakeDevices {
    pub microphones: RefCell<Vec<Device>>,
    pub cameras: RefCell<Vec<Device>>,
    pub speakers: RefCell<Vec<Device>>,
    pub permission: watch::Sender<Permission>,
    /// macOS has said no to the camera before.
    pub refuses_camera: Cell<bool>,
    /// From 0 to 1, whichever microphone it is.
    pub level: watch::Sender<f32>,
    /// What a camera shows from now on as soon as somebody opens it.
    pub camera: RefCell<PreviewState>,
    /// Which microphones and cameras were opened, in this order.
    pub measured: RefCell<Vec<DeviceId>>,
    pub previewed: RefCell<Vec<DeviceId>>,
    /// The cameras that somebody has opened. They count as closed once they are dropped here.
    pub previews: RefCell<Vec<PreviewEnd>>,
}

impl FakeDevices {
    /// Two of each kind, the one of the system first. A camera that is opened stays at `Opening`.
    pub fn new() -> Rc<Self> {
        let two = |what: &str| {
            RefCell::new(vec![
                Device {
                    id: DeviceId::OfTheSystem,
                    name: format!("既定の{what}"),
                },
                device(&format!("外付け{what}")),
            ])
        };
        Rc::new(Self {
            microphones: two("マイク"),
            cameras: two("カメラ"),
            speakers: two("スピーカー"),
            permission: watch::Sender::new(Permission::Granted),
            refuses_camera: Cell::new(false),
            level: watch::Sender::new(0.),
            camera: RefCell::new(PreviewState::Opening),
            measured: Default::default(),
            previewed: Default::default(),
            previews: Default::default(),
        })
    }

    /// Whether somebody has a microphone open.
    pub fn is_measuring(&self) -> bool {
        self.level.receiver_count() > 0
    }

    /// Whether somebody has a camera open, or it is still closing.
    pub fn is_previewing(&self) -> bool {
        !self.previews.borrow().is_empty()
    }

    /// Closes the cameras that nobody wants any more.
    pub fn close_cameras(&self) {
        let mut previews = self.previews.borrow_mut();
        previews.retain_mut(|preview| {
            matches!(
                preview.close.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            )
        });
    }
}

/// Its name is its id too.
pub fn device(name: &str) -> Device {
    Device {
        id: DeviceId::Lasting(name.into()),
        name: name.into(),
    }
}

impl Devices for FakeDevices {
    fn list(&self, kind: DeviceKind) -> Vec<Device> {
        let list = match kind {
            DeviceKind::Microphone => &self.microphones,
            DeviceKind::Camera => &self.cameras,
            DeviceKind::Speaker => &self.speakers,
        };
        list.borrow().clone()
    }

    fn microphone(&self) -> watch::Receiver<Permission> {
        self.permission.subscribe()
    }

    fn camera_is_refused(&self) -> bool {
        self.refuses_camera.get()
    }

    fn level(&self, microphone: &DeviceId) -> watch::Receiver<f32> {
        self.measured.borrow_mut().push(microphone.clone());
        self.level.subscribe()
    }

    fn camera(&self, camera: &DeviceId) -> Preview {
        self.previewed.borrow_mut().push(camera.clone());
        let (preview, end) = Preview::new();
        end.state.send_replace(self.camera.borrow().clone());
        self.previews.borrow_mut().push(end);
        preview
    }
}
