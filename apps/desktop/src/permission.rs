//! Whether macOS lets us use the microphone. If not, it does not report an error: the microphone opens
//! and delivers silence.

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaType, AVMediaTypeAudio};
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Granted,
    /// By the person, or by whoever manages this Mac.
    Refused,
    /// Nobody has answered macOS yet.
    Undecided,
}

/// Opens no device and shows nothing to the person.
pub fn microphone() -> Permission {
    // SAFETY: the method only reads, and takes the media type of audio.
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio()) } {
        AVAuthorizationStatus::Authorized => Permission::Granted,
        AVAuthorizationStatus::NotDetermined => Permission::Undecided,
        _ => Permission::Refused,
    }
}

/// If it is undecided, macOS asks the person now, and the answer arrives in what this returns.
pub fn ask_for_microphone() -> watch::Receiver<Permission> {
    let (permission, answer) = watch::channel(microphone());
    if *answer.borrow() == Permission::Undecided {
        let on_answer = RcBlock::new(move |granted: Bool| {
            permission.send_replace(match granted.as_bool() {
                true => Permission::Granted,
                false => Permission::Refused,
            });
        });
        // SAFETY: takes the media type of audio. The block may be called on any thread, and all it
        // holds is a sender, which allows that.
        unsafe {
            AVCaptureDevice::requestAccessForMediaType_completionHandler(audio(), &on_answer);
        }
    }
    answer
}

fn audio() -> &'static AVMediaType {
    // SAFETY: a constant of the framework.
    unsafe { AVMediaTypeAudio }.expect("macOS knows audio")
}
