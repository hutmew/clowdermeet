//! The microphones, cameras and speakers that somebody can choose, and what they give before a call.

use std::ffi::c_void;
use std::ptr::{NonNull, null};
use std::rc::Rc;
use std::sync::Mutex;

use objc2_av_foundation::AVCaptureDevice;
use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID,
    AudioObjectPropertyAddress, AudioObjectPropertyScope, AudioObjectPropertySelector,
    kAudioDevicePropertyDeviceUID, kAudioDevicePropertyIsHidden, kAudioDevicePropertyStreams,
    kAudioHardwarePropertyDevices, kAudioObjectPropertyElementMain, kAudioObjectPropertyName,
    kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeInput,
    kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject,
};
use objc2_core_foundation::{CFRetained, CFString};
use tokio::sync::watch;

use super::capture::{Capture, OwnPictures};
use super::{
    AskForDevice, Colour, Device, DeviceId, DeviceKind, Devices, Equipment, Permissions, Preview,
    PreviewEnd, PreviewState, camera, level, synthetic,
};
use crate::permission::{self, Permission};

const OF_THE_SYSTEM: &str = "システムの既定";

/// Those that this Mac has.
pub fn of_this_mac() -> Rc<dyn Devices> {
    Rc::new(BeforeACall::with(Equipment::Real))
}

/// Two of each kind that are only made up. Nothing is opened, and macOS asks nothing.
pub fn synthetic(colour: Colour) -> Rc<dyn Devices> {
    Rc::new(BeforeACall::with(Equipment::Synthetic(colour)))
}

struct BeforeACall {
    equipment: Equipment,
    permissions: Permissions,
}

impl BeforeACall {
    fn with(equipment: Equipment) -> Self {
        Self {
            equipment,
            permissions: Permissions::of(equipment),
        }
    }
}

impl Devices for BeforeACall {
    fn list(&self, kind: DeviceKind) -> Vec<Device> {
        list(self.equipment, kind)
    }

    fn microphone(&self) -> watch::Receiver<Permission> {
        (self.permissions.microphone)()
    }

    fn camera_is_refused(&self) -> bool {
        match self.equipment {
            Equipment::Real => permission::camera() == Permission::Refused,
            Equipment::Synthetic(_) => false,
        }
    }

    fn level(&self, microphone: &DeviceId) -> watch::Receiver<f32> {
        match self.equipment {
            Equipment::Real if permission::microphone() == Permission::Granted => {
                level::of_microphone(microphone)
            }
            // Opening it would make macOS ask, and that is not what this is for.
            Equipment::Real => watch::Sender::new(0.).subscribe(),
            Equipment::Synthetic(_) => watch::Sender::new(0.5).subscribe(),
        }
    }

    fn camera(&self, camera: &DeviceId) -> Preview {
        let (preview, end) = Preview::new();
        let (equipment, camera) = (self.equipment, camera.clone());
        let ask = self.permissions.camera.clone();
        let thread = std::thread::Builder::new().name("own camera".into());
        let started = thread.spawn(move || {
            // There is no runtime where the screens live, and this waits most of the time.
            match tokio::runtime::Builder::new_current_thread().build() {
                Ok(runtime) => runtime.block_on(show(equipment, camera, ask, end)),
                Err(error) => tracing::error!(%error, "no runtime for the camera"),
            }
        });
        if let Err(error) = started {
            tracing::error!(%error, "no thread for the camera");
        }
        preview
    }
}

/// Shows the camera until nobody wants it any more.
async fn show(equipment: Equipment, id: DeviceId, ask: AskForDevice, end: PreviewEnd) {
    let PreviewEnd {
        state,
        mut close,
        closed: _dropped_when_closed,
    } = end;
    let allowed = tokio::select! {
        // Also when whoever wanted it is gone.
        _ = &mut close => return,
        allowed = camera::allowed(equipment, &ask) => allowed,
    };
    if let Err(failure) = allowed {
        state.send_replace(PreviewState::Failed(failure));
        return;
    }
    let (own, feed) = OwnPictures::new(false);
    let own = Mutex::new(own);
    let take = Box::new(move |picture| {
        let mut own = own.lock().expect("only this uses it");
        own.show(|copier| copier.mirror(&picture));
    });
    let mut opened = camera::open(equipment, &id, take);
    let show = async |camera: &mut Capture| {
        if let Err(failure) = camera.opened().await {
            return failure;
        }
        state.send_replace(PreviewState::Showing(feed));
        camera.failed().await
    };
    let failure = tokio::select! {
        _ = &mut close => None,
        failure = show(&mut opened) => Some(failure),
    };
    opened.close().await;
    if let Some(failure) = failure {
        state.send_replace(PreviewState::Failed(failure));
    }
}

/// Begins with the one of the system. Empty if there is no such device at all. Opens nothing.
pub fn list(equipment: Equipment, kind: DeviceKind) -> Vec<Device> {
    let found = match (equipment, kind) {
        (Equipment::Synthetic(_), kind) => synthetic::devices(kind).into(),
        (Equipment::Real, DeviceKind::Camera) => cameras(),
        (Equipment::Real, kind) => sound_devices(kind)
            .into_iter()
            .map(|device| device.shown)
            .collect(),
    };
    if found.is_empty() {
        return found;
    }
    let of_the_system = Device {
        id: DeviceId::OfTheSystem,
        name: OF_THE_SYSTEM.into(),
    };
    std::iter::once(of_the_system).chain(found).collect()
}

#[expect(
    deprecated,
    reason = "the new way wants to know every kind of camera by name, and leaves out all others"
)]
fn cameras() -> Vec<Device> {
    // SAFETY: only reads, and takes the media type of video.
    let found = unsafe { AVCaptureDevice::devicesWithMediaType(permission::video()) };
    let shown = found.iter().map(|camera| {
        // SAFETY: both only read.
        let (id, name) = unsafe { (camera.uniqueID(), camera.localizedName()) };
        Device {
            id: DeviceId::Lasting(id.to_string()),
            name: name.to_string(),
        }
    });
    shown.collect()
}

/// A microphone or a speaker.
struct SoundDevice {
    /// By which WebRTC knows it. It is another one after the device was away.
    number: AudioObjectID,
    shown: Device,
}

/// The number of a device as text, which is how WebRTC names it. None if it is not there.
pub(super) fn name_for_webrtc(kind: DeviceKind, id: &DeviceId) -> Option<String> {
    let found = sound_devices(kind);
    let device = found.iter().find(|device| device.shown.id == *id)?;
    Some(device.number.to_string())
}

fn sound_devices(kind: DeviceKind) -> Vec<SoundDevice> {
    let scope = match kind {
        DeviceKind::Microphone => kAudioObjectPropertyScopeInput,
        DeviceKind::Speaker => kAudioObjectPropertyScopeOutput,
        DeviceKind::Camera => return Vec::new(),
    };
    let system = kAudioObjectSystemObject as AudioObjectID;
    let everywhere = kAudioObjectPropertyScopeGlobal;
    let numbers = numbers(system, kAudioHardwarePropertyDevices, everywhere);
    let found = numbers.into_iter().filter_map(|number| {
        let has_streams = !numbers_are_empty(number, kAudioDevicePropertyStreams, scope);
        let hidden = self::numbers(number, kAudioDevicePropertyIsHidden, everywhere);
        // Those that other programs have made for themselves are hidden.
        if !has_streams || hidden.first().is_some_and(|hidden| *hidden != 0) {
            return None;
        }
        Some(SoundDevice {
            number,
            shown: Device {
                id: DeviceId::Lasting(text(number, kAudioDevicePropertyDeviceUID)?),
                name: text(number, kAudioObjectPropertyName)?,
            },
        })
    });
    found.collect()
}

fn numbers_are_empty(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> bool {
    numbers(object, selector, scope).is_empty()
}

fn address(
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    }
}

/// A property that consists of numbers. Empty if the object does not have it.
fn numbers(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Vec<u32> {
    let mut address = address(selector, scope);
    let mut size = 0;
    // SAFETY: the pointers are valid during the call, and these properties need no qualifier.
    let status = unsafe {
        let (address, size) = (NonNull::from(&mut address), NonNull::from(&mut size));
        AudioObjectGetPropertyDataSize(object, address, 0, null(), size)
    };
    if status != 0 || size == 0 {
        return Vec::new();
    }
    let mut numbers = vec![0; size as usize / size_of::<u32>()];
    let mut size = size_of_val(&numbers[..]) as u32;
    // SAFETY: as above, and there is room for as many bytes as `size` says.
    let status = unsafe {
        let place = NonNull::new_unchecked(numbers.as_mut_ptr().cast::<c_void>());
        let (address, size) = (NonNull::from(&mut address), NonNull::from(&mut size));
        AudioObjectGetPropertyData(object, address, 0, null(), size, place)
    };
    if status != 0 {
        return Vec::new();
    }
    // There may be fewer than a moment ago.
    numbers.truncate(size as usize / size_of::<u32>());
    numbers
}

fn text(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<String> {
    let mut address = address(selector, kAudioObjectPropertyScopeGlobal);
    let mut text: *const CFString = null();
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the pointers are valid during the call, and the properties that we ask for are strings.
    let status = unsafe {
        let place = NonNull::from(&mut text).cast::<c_void>();
        let (address, size) = (NonNull::from(&mut address), NonNull::from(&mut size));
        AudioObjectGetPropertyData(object, address, 0, null(), size, place)
    };
    let text = NonNull::new(text.cast_mut()).filter(|_| status == 0)?;
    // SAFETY: CoreAudio gives us a reference of our own.
    Some(unsafe { CFRetained::from_raw(text) }.to_string())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;
    use crate::call::MediaFailure;
    use crate::call::synthetic::find_clock;

    const KINDS: [DeviceKind; 3] = [
        DeviceKind::Microphone,
        DeviceKind::Camera,
        DeviceKind::Speaker,
    ];

    #[test]
    fn a_list_begins_with_the_device_of_the_system() {
        for kind in KINDS {
            let list = synthetic(Colour::Red).list(kind);
            assert_eq!(list.len(), 3);
            assert_eq!(list[0].id, DeviceId::OfTheSystem);
            assert_eq!(list[0].name, OF_THE_SYSTEM);
        }
    }

    /// Reading the lists opens nothing. What this Mac has is not told, because the names may have names of people.
    #[test]
    fn the_devices_of_this_mac_are_listed_with_lasting_names() {
        for kind in KINDS {
            let list = list(Equipment::Real, kind);
            let [first, others @ ..] = &list[..] else {
                continue;
            };
            assert!(first.id == DeviceId::OfTheSystem && !others.is_empty());
            for device in others {
                let DeviceId::Lasting(id) = &device.id else {
                    panic!("there is only one of the system");
                };
                assert!(!id.is_empty() && !device.name.is_empty());
                let again = others.iter().filter(|other| other.id == device.id).count();
                assert!(again == 1, "two devices have one lasting name");
                if kind != DeviceKind::Camera {
                    let number = name_for_webrtc(kind, &device.id).unwrap();
                    assert!(number.parse::<AudioObjectID>().is_ok());
                }
            }
        }
        let unplugged = DeviceId::Lasting("unplugged".into());
        assert!(name_for_webrtc(DeviceKind::Speaker, &unplugged).is_none());
    }

    async fn after(preview: &mut Preview, seen: impl FnMut(&PreviewState) -> bool) -> PreviewState {
        let state = timeout(Duration::from_secs(5), preview.state.wait_for(seen)).await;
        state.unwrap().unwrap().clone()
    }

    #[tokio::test]
    async fn the_preview_shows_the_own_camera_mirrored_until_it_is_closed() {
        let devices = synthetic(Colour::Yellow);
        let mut preview = devices.camera(&DeviceId::OfTheSystem);
        let opened = |state: &PreviewState| *state != PreviewState::Opening;
        let PreviewState::Showing(mut feed) = after(&mut preview, opened).await else {
            panic!("the camera did not open");
        };
        let picture = feed
            .pictures
            .wait_for(Option::is_some)
            .await
            .unwrap()
            .clone();
        let picture = picture.unwrap().pixels;
        assert_eq!(picture.size(), (1280, 720));
        let clock = find_clock(&picture, true).unwrap();
        assert!(clock.colour == Colour::Yellow && clock.time.is_some());
        preview.close().await;
        // Nothing runs any more, so nobody can send a picture.
        while feed.pictures.changed().await.is_ok() {}
    }

    #[tokio::test]
    async fn the_preview_says_why_there_is_no_camera() {
        let unplugged = DeviceId::Lasting("unplugged".into());
        let mut preview = synthetic(Colour::Red).camera(&unplugged);
        let opened = |state: &PreviewState| *state != PreviewState::Opening;
        let missing = PreviewState::Failed(MediaFailure::NotFound);
        assert_eq!(after(&mut preview, opened).await, missing);
        preview.close().await;

        let refused = BeforeACall {
            permissions: Permissions {
                camera: std::sync::Arc::new(|| watch::Sender::new(Permission::Refused).subscribe()),
                ..Permissions::granted()
            },
            ..BeforeACall::with(Equipment::Synthetic(Colour::Red))
        };
        let mut preview = refused.camera(&DeviceId::OfTheSystem);
        let denied = PreviewState::Failed(MediaFailure::Denied);
        assert_eq!(after(&mut preview, opened).await, denied);
        preview.close().await;
    }

    #[test]
    fn the_level_of_a_synthetic_microphone_is_at_half() {
        let level = synthetic(Colour::Red).level(&DeviceId::OfTheSystem);
        assert_eq!(*level.borrow(), 0.5);
    }
}
