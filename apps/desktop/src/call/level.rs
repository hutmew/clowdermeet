//! How loud the microphone is. Before a call it is opened only for that. During one the call itself knows.

use std::time::Duration;

use dispatch2::DispatchQueue;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, define_class, msg_send};
use objc2_av_foundation::{
    AVCaptureAudioDataOutput, AVCaptureAudioDataOutputSampleBufferDelegate, AVCaptureDeviceInput,
    AVCaptureSession,
};
use objc2_foundation::{NSObject, NSObjectProtocol};
use tokio::sync::watch;

use super::{DeviceId, MediaFailure, camera};
use crate::permission;

/// As often as the meter of the web client moves.
pub const MEASURE_EVERY: Duration = Duration::from_millis(100);

/// WebRTC tells the loudest sample, and the meter shows the mean power. In speech they are about this far apart, as
/// measured over tenths of a second in two sentences that macOS spoke into a file.
const LOUDEST_ABOVE_MEAN: f64 = 10.;

/// From -60 dB, a quiet room, to 0 dB.
pub fn on_the_meter(mean_decibels: f64) -> f32 {
    (1. + mean_decibels / 60.).clamp(0., 1.) as f32
}

/// `loudest` is from 0 to 1.
pub fn of_loudest_sample(loudest: f64) -> f32 {
    on_the_meter(20. * loudest.log10() - LOUDEST_ABOVE_MEAN)
}

/// Opens the microphone on a thread of its own for as long as somebody holds the receiver. Only for whoever may use it.
pub fn of_microphone(id: &DeviceId) -> watch::Receiver<f32> {
    let (level, shown) = watch::channel(0.);
    let id = id.clone();
    let thread = std::thread::Builder::new().name("microphone level".into());
    let started = thread.spawn(move || {
        let microphone = match autoreleasepool(|_| OpenMicrophone::new(&id)) {
            Ok(microphone) => microphone,
            Err(failure) => return tracing::warn!(?failure, "nothing for the meter"),
        };
        while !level.is_closed() {
            std::thread::sleep(MEASURE_EVERY);
            let decibels = autoreleasepool(|_| microphone.mean_decibels());
            level.send_replace(decibels.map_or(0., on_the_meter));
        }
    });
    if let Err(error) = started {
        tracing::error!(%error, "no thread for the meter");
    }
    shown
}

/// Dropping it closes the microphone.
struct OpenMicrophone {
    session: Retained<AVCaptureSession>,
    output: Retained<AVCaptureAudioDataOutput>,
    /// The output does not hold it.
    _nobody: Retained<Nobody>,
}

impl OpenMicrophone {
    fn new(id: &DeviceId) -> Result<Self, MediaFailure> {
        let device = camera::device(permission::audio(), id).ok_or(MediaFailure::NotFound)?;
        let nobody = Nobody::new();
        let queue = DispatchQueue::new("microphone level", None);
        // SAFETY: the methods are called in the order in which AVFoundation describes them, with objects of the
        // right kinds. The delegate lives as long as the session, and its queue is a serial one.
        unsafe {
            let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device)
                .map_err(|error| camera::failure(&error))?;
            let output = AVCaptureAudioDataOutput::new();
            let delegate = ProtocolObject::from_ref(&*nobody);
            output.setSampleBufferDelegate_queue(Some(delegate), Some(&queue));
            let session = AVCaptureSession::new();
            if !session.canAddInput(&input) || !session.canAddOutput(&output) {
                return Err(MediaFailure::Other);
            }
            session.addInput(&input);
            session.addOutput(&output);
            session.startRunning();
            Ok(Self {
                session,
                output,
                _nobody: nobody,
            })
        }
    }

    /// Of the loudest channel. None if the microphone gives nothing.
    fn mean_decibels(&self) -> Option<f64> {
        // SAFETY: all of them only read.
        unsafe {
            let connections = self.output.connections().to_vec().into_iter();
            let channels = connections.flat_map(|connection| connection.audioChannels().to_vec());
            let levels = channels.map(|channel| f64::from(channel.averagePowerLevel()));
            levels.reduce(f64::max)
        }
    }
}

impl Drop for OpenMicrophone {
    fn drop(&mut self) {
        // SAFETY: may be called at any time.
        unsafe { self.session.stopRunning() };
    }
}

define_class!(
    // SAFETY: NSObject has no rules for its subclasses, and this one does not implement Drop.
    /// Gets the samples and does nothing with them. An output without anybody behind it may not run at all.
    #[unsafe(super(NSObject))]
    #[name = "ClowdermeetNobodyListens"]
    struct Nobody;

    unsafe impl NSObjectProtocol for Nobody {}

    unsafe impl AVCaptureAudioDataOutputSampleBufferDelegate for Nobody {}
);

impl Nobody {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's init has this signature.
        unsafe { msg_send![super(this), init] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meter_goes_from_a_quiet_room_to_the_loudest_sound() {
        assert_eq!(
            [-200., -60., -30., 0., 3.].map(on_the_meter),
            [0., 0., 0.5, 1., 1.]
        );
        assert_eq!(of_loudest_sample(0.), 0.);
        assert_eq!(of_loudest_sample(1.), on_the_meter(-10.));
        // The tone of a synthetic microphone.
        let tone = of_loudest_sample(8000. / 32768.);
        assert!((0.6..0.65).contains(&tone), "{tone}");
    }
}
