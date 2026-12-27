//! The own camera. Its session runs only while somebody wants its pictures, so its light tells the truth.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use dispatch2::DispatchQueue;
use livekit::webrtc::video_frame::native::NativeBuffer;
use livekit::webrtc::video_frame::{VideoFrame, VideoRotation};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_av_foundation::{
    AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput, AVCaptureOutput, AVCaptureSession,
    AVCaptureSessionPreset1280x720, AVCaptureVideoDataOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate, AVError, AVFoundationErrorDomain, AVMediaType,
};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::kCVPixelBufferPixelFormatTypeKey;
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSObject, NSObjectProtocol, NSString};

use super::capture::{Capture, CaptureEnd};
use super::pixels::CameraBuffer;
use super::synthetic::{SyntheticCamera, device_number};
use super::{AskForDevice, DeviceId, DeviceKind, Equipment, MediaFailure};
use crate::permission::{self, Permission};

/// The size of the pictures that we ask for. A camera that cannot do it gives what it has.
pub const SIZE: (u32, u32) = (1280, 720);
pub const PICTURES_A_SECOND: u32 = 30;

/// How often to look whether the camera is still there.
const CHECK_EVERY: Duration = Duration::from_millis(500);
/// A camera normally gives its first picture within a second or two.
const GIVE_UP_OPENING_AFTER: Duration = Duration::from_secs(10);

/// Gets every picture, on a thread that must not wait.
pub type Take = Box<dyn FnMut(CameraBuffer) + Send>;

/// Opens it on a thread of its own. Only for whoever is `allowed` to.
pub fn open(equipment: Equipment, id: &DeviceId, take: Take) -> Capture {
    let id = id.clone();
    Capture::start("camera", move |end| match equipment {
        Equipment::Real => film(&id, take, end),
        Equipment::Synthetic(colour) => {
            let camera = device_number(DeviceKind::Camera, &id)
                .and_then(|number| SyntheticCamera::new(colour, number).ok());
            match camera {
                Some(camera) => pretend(camera, take, end),
                None => end.fail(MediaFailure::NotFound),
            }
        }
    })
}

/// Resolves once somebody has answered macOS.
pub async fn allowed(equipment: Equipment, ask: &AskForDevice) -> Result<(), MediaFailure> {
    if equipment == Equipment::Real && !permission::can_ask_for_camera() {
        tracing::error!("this program has no text with which macOS could ask for the camera");
        return Err(MediaFailure::Other);
    }
    let mut answer = ask();
    let answered = |permission: &Permission| *permission != Permission::Undecided;
    match answer.wait_for(answered).await.as_deref() {
        Ok(Permission::Granted) => Ok(()),
        _ => Err(MediaFailure::Denied),
    }
}

/// As WebRTC takes a picture. It is not copied.
pub fn for_the_others(picture: &CameraBuffer) -> VideoFrame<NativeBuffer> {
    // SAFETY: takes over the reference that `into_raw` gives us.
    let buffer = unsafe { NativeBuffer::from_cv_pixel_buffer(picture.clone().into_raw()) };
    VideoFrame::new(VideoRotation::VideoRotation0, buffer)
}

fn pretend(mut camera: SyntheticCamera, mut take: Take, end: &CaptureEnd) {
    let on_picture = end.on_picture();
    let mut next = Instant::now();
    while end.is_wanted_after(next.saturating_duration_since(Instant::now())) {
        next += Duration::from_secs(1) / PICTURES_A_SECOND;
        match camera.picture() {
            Ok(picture) => {
                take(picture);
                on_picture();
            }
            Err(error) => tracing::warn!(%error, "skipped a picture of the camera"),
        }
    }
}

fn film(id: &DeviceId, take: Take, end: &CaptureEnd) {
    let open = match autoreleasepool(|_| OpenCamera::new(id, take, end)) {
        Ok(open) => open,
        Err(failure) => return end.fail(failure),
    };
    let start = Instant::now();
    while end.is_wanted_after(CHECK_EVERY) {
        if !end.is_running() && start.elapsed() > GIVE_UP_OPENING_AFTER {
            tracing::warn!("the camera is open and gives no pictures");
            return end.fail(MediaFailure::Other);
        }
        if let Some(failure) = autoreleasepool(|_| open.trouble()) {
            return end.fail(failure);
        }
    }
}

/// Dropping it closes the camera, and waits until that is done.
struct OpenCamera {
    device: Retained<AVCaptureDevice>,
    session: Retained<AVCaptureSession>,
    /// The output does not hold it.
    _pictures: Retained<Pictures>,
}

impl OpenCamera {
    fn new(id: &DeviceId, take: Take, end: &CaptureEnd) -> Result<Self, MediaFailure> {
        let device = device(permission::video(), id).ok_or(MediaFailure::NotFound)?;
        let pictures = Pictures::new(take, Box::new(end.on_picture()));
        // One after the other, and not on the thread that waits here.
        let queue = DispatchQueue::new("camera", None);
        // SAFETY: the methods are called in the order in which AVFoundation describes them, with objects of the
        // right kinds. The delegate lives as long as the session, and its queue is a serial one.
        unsafe {
            let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device)
                .map_err(|error| failure(&error))?;
            let output = AVCaptureVideoDataOutput::new();
            output.setAlwaysDiscardsLateVideoFrames(true);
            output.setVideoSettings(Some(&settings()));
            let delegate = ProtocolObject::from_ref(&*pictures);
            output.setSampleBufferDelegate_queue(Some(delegate), Some(&queue));

            let session = AVCaptureSession::new();
            session.beginConfiguration();
            if session.canSetSessionPreset(AVCaptureSessionPreset1280x720) {
                session.setSessionPreset(AVCaptureSessionPreset1280x720);
            }
            if !session.canAddInput(&input) || !session.canAddOutput(&output) {
                tracing::warn!("the camera does not fit into a session");
                return Err(MediaFailure::Other);
            }
            session.addInput(&input);
            session.addOutput(&output);
            for connection in output.connections() {
                limit_pictures(&connection);
            }
            session.commitConfiguration();
            session.startRunning();
            Ok(Self {
                device,
                session,
                _pictures: pictures,
            })
        }
    }

    /// Why there will be no more pictures.
    fn trouble(&self) -> Option<MediaFailure> {
        // SAFETY: both only read.
        let (is_connected, is_running) =
            unsafe { (self.device.isConnected(), self.session.isRunning()) };
        match (is_connected, is_running) {
            (false, _) => Some(MediaFailure::NotFound),
            (true, false) => Some(MediaFailure::Other),
            (true, true) => None,
        }
    }
}

impl Drop for OpenCamera {
    fn drop(&mut self) {
        // SAFETY: may be called at any time, also when it does not run any more.
        unsafe { self.session.stopRunning() };
    }
}

/// Some cameras can do more, which nobody needs.
#[expect(
    deprecated,
    reason = "the new way sets the camera itself, and raises an exception if the camera cannot do it"
)]
unsafe fn limit_pictures(connection: &AVCaptureConnection) {
    // SAFETY: a number that every connection takes which says that it takes one.
    unsafe {
        if connection.isVideoMinFrameDurationSupported() {
            connection.setVideoMinFrameDuration(CMTime::new(1, PICTURES_A_SECOND as i32));
        }
    }
}

/// A microphone has the same lasting name here as in CoreAudio.
pub(super) fn device(media: &AVMediaType, id: &DeviceId) -> Option<Retained<AVCaptureDevice>> {
    // SAFETY: both only look for a device, and the first takes the media types of audio and video.
    unsafe {
        match id {
            DeviceId::OfTheSystem => AVCaptureDevice::defaultDeviceWithMediaType(media),
            DeviceId::Lasting(id) => AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id)),
        }
    }
}

fn settings() -> Retained<NSDictionary<NSString, AnyObject>> {
    // SAFETY: a constant of the framework.
    let format: &NSString = unsafe { kCVPixelBufferPixelFormatTypeKey }.as_ref();
    let value = NSNumber::new_u32(CameraBuffer::FORMAT);
    NSDictionary::from_slices(&[format], &[&value as &AnyObject])
}

/// What an error of AVFoundation means to somebody who wants to use a camera or a microphone.
pub(super) fn failure(error: &NSError) -> MediaFailure {
    tracing::warn!(%error, "a device does not open");
    // SAFETY: a constant of the framework.
    let is_ours = unsafe { AVFoundationErrorDomain }.is_some_and(|ours| *error.domain() == *ours);
    match AVError(error.code()) {
        _ if !is_ours => MediaFailure::Other,
        AVError::ApplicationIsNotAuthorizedToUseDevice => MediaFailure::Denied,
        AVError::DeviceWasDisconnected | AVError::DeviceNotConnected => MediaFailure::NotFound,
        AVError::DeviceAlreadyUsedByAnotherSession
        | AVError::DeviceInUseByAnotherApplication
        | AVError::DeviceLockedForConfigurationByAnotherProcess => MediaFailure::InUse,
        _ => MediaFailure::Other,
    }
}

struct Receiver {
    take: Mutex<Take>,
    on_picture: Box<dyn Fn() + Send>,
}

define_class!(
    // SAFETY: NSObject has no rules for its subclasses, and this one does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "ClowdermeetCameraPictures"]
    #[ivars = Receiver]
    struct Pictures;

    unsafe impl NSObjectProtocol for Pictures {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Pictures {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn arrived(&self, _: &AVCaptureOutput, sample: &CMSampleBuffer, _: &AVCaptureConnection) {
            self.take(sample);
        }
    }
);

impl Pictures {
    fn new(take: Take, on_picture: Box<dyn Fn() + Send>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Receiver {
            take: Mutex::new(take),
            on_picture,
        });
        // SAFETY: NSObject's init has this signature.
        unsafe { msg_send![super(this), init] }
    }

    fn take(&self, sample: &CMSampleBuffer) {
        // SAFETY: only reads, and gives us a reference of our own.
        let picture = unsafe { sample.image_buffer() }.and_then(CameraBuffer::new);
        let Some(picture) = picture else {
            return tracing::warn!("the camera gave something else than a picture");
        };
        let receiver = self.ivars();
        let mut take = receiver
            .take
            .lock()
            .expect("whoever takes them does not panic");
        take(picture);
        (receiver.on_picture)();
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::NonNull;
    use std::sync::mpsc;

    use objc2_core_foundation::CFRetained;
    use objc2_core_media::{
        CMSampleTimingInfo, CMVideoFormatDescriptionCreateForImageBuffer, kCMTimeInvalid,
    };
    use objc2_core_video::CVPixelBuffer;

    use super::*;
    use crate::call::Colour;
    use crate::call::pixels::Copier;
    use crate::call::synthetic::{devices, find_clock};

    /// What AVFoundation hands over for a picture.
    fn sample_with(picture: &CVPixelBuffer) -> CFRetained<CMSampleBuffer> {
        let mut format = std::ptr::null();
        let mut sample = std::ptr::null_mut();
        // SAFETY: all pointers are valid, and both calls give us a reference.
        unsafe {
            let made = CMVideoFormatDescriptionCreateForImageBuffer(
                None,
                picture,
                NonNull::from(&mut format),
            );
            assert_eq!(made, 0);
            let format = CFRetained::from_raw(NonNull::new(format.cast_mut()).unwrap());
            let mut timing = CMSampleTimingInfo {
                duration: kCMTimeInvalid,
                presentationTimeStamp: CMTime::new(1, 30),
                decodeTimeStamp: kCMTimeInvalid,
            };
            let made = CMSampleBuffer::create_ready_with_image_buffer(
                None,
                picture,
                &format,
                NonNull::from(&mut timing),
                NonNull::from(&mut sample),
            );
            assert_eq!(made, 0);
            CFRetained::from_raw(NonNull::new(sample).unwrap())
        }
    }

    fn raw(picture: CameraBuffer) -> CFRetained<CVPixelBuffer> {
        let raw = NonNull::new(picture.into_raw().cast()).unwrap();
        // SAFETY: `into_raw` gives us a reference.
        unsafe { CFRetained::from_raw(raw) }
    }

    #[test]
    fn what_macos_hands_over_becomes_a_picture_and_is_not_kept() {
        let (sender, taken) = mpsc::channel();
        let (first, is_running) = mpsc::channel();
        let pictures = Pictures::new(
            Box::new(move |picture| sender.send(picture).unwrap()),
            Box::new(move || first.send(()).unwrap()),
        );
        let mut camera = SyntheticCamera::new(Colour::Blue, 0).unwrap();
        let buffer = raw(camera.picture().unwrap());
        let before = buffer.retain_count();
        pictures.take(&sample_with(&buffer));
        is_running.try_recv().unwrap();
        let picture = taken.try_recv().unwrap();
        let mirrored = Copier::default().mirror(&picture).unwrap();
        assert_eq!(find_clock(&mirrored, true).unwrap().colour, Colour::Blue);
        // WebRTC gives the buffer back too, or the camera would have none left after a second.
        drop(for_the_others(&picture));
        drop(picture);
        assert_eq!(buffer.retain_count(), before);

        // Another format than the one we asked for.
        pictures.take(&sample_with(&mirrored.for_drawing()));
        assert!(taken.try_recv().is_err());
    }

    #[test]
    fn errors_of_macos_are_told_apart() {
        let error = |domain: &NSString, code: AVError| {
            // SAFETY: there is no user info of a wrong kind.
            let error = unsafe { NSError::errorWithDomain_code_userInfo(domain, code.0, None) };
            failure(&error)
        };
        // SAFETY: a constant of the framework.
        let ours = unsafe { AVFoundationErrorDomain }.unwrap();
        let refused = AVError::ApplicationIsNotAuthorizedToUseDevice;
        assert_eq!(error(ours, refused), MediaFailure::Denied);
        let used = AVError::DeviceInUseByAnotherApplication;
        assert_eq!(error(ours, used), MediaFailure::InUse);
        let unplugged = AVError::DeviceWasDisconnected;
        assert_eq!(error(ours, unplugged), MediaFailure::NotFound);
        assert_eq!(error(ours, AVError::Unknown), MediaFailure::Other);
        let elsewhere = NSString::from_str("elsewhere");
        assert_eq!(error(&elsewhere, refused), MediaFailure::Other);
    }

    #[tokio::test]
    async fn a_camera_that_is_not_there_is_not_found() {
        let equipment = Equipment::Synthetic(Colour::Red);
        let unplugged = DeviceId::Lasting("unplugged".into());
        let mut camera = open(equipment, &unplugged, Box::new(|_| {}));
        assert_eq!(camera.opened().await, Err(MediaFailure::NotFound));

        let (sender, taken) = mpsc::channel();
        let second = devices(DeviceKind::Camera)[1].id.clone();
        let take = Box::new(move |picture| drop(sender.send(picture)));
        let mut camera = open(equipment, &second, take);
        assert_eq!(camera.opened().await, Ok(()));
        camera.close().await;
        let first = taken.try_iter().next().unwrap();
        let mirrored = Copier::default().mirror(&first).unwrap();
        assert_eq!(mirrored.size(), (960, 540));
    }

    #[tokio::test]
    async fn the_camera_waits_for_the_answer_of_the_person() {
        let equipment = Equipment::Synthetic(Colour::Red);
        let macos = tokio::sync::watch::Sender::new(Permission::Undecided);
        let answer = macos.subscribe();
        let ask: AskForDevice = std::sync::Arc::new(move || answer.clone());
        let mut asking = Box::pin(allowed(equipment, &ask));
        let soon = Duration::from_millis(10);
        assert!(tokio::time::timeout(soon, &mut asking).await.is_err());
        macos.send_replace(Permission::Refused);
        assert_eq!(asking.await, Err(MediaFailure::Denied));
        macos.send_replace(Permission::Granted);
        assert_eq!(allowed(equipment, &ask).await, Ok(()));
        // A test has no text for the question, as a program that was not built with `build.rs`.
        assert_eq!(
            allowed(Equipment::Real, &ask).await,
            Err(MediaFailure::Other)
        );
    }
}
