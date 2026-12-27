//! Whether macOS lets us use the microphone and the camera. If not, it does not report an error: the microphone opens
//! and delivers silence.

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureDevice, AVMediaType, AVMediaTypeAudio, AVMediaTypeVideo,
};
use objc2_foundation::{NSBundle, ns_string};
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
    for_media(audio())
}

/// If it is undecided, macOS asks the person now, and the answer arrives in what this returns.
pub fn ask_for_microphone() -> watch::Receiver<Permission> {
    ask(audio())
}

/// Opens no device and shows nothing to the person.
pub fn camera() -> Permission {
    for_media(video())
}

/// The same as for the microphone. Nobody is asked, and nobody may use the camera, unless `can_ask_for_camera`.
pub fn ask_for_camera() -> watch::Receiver<Permission> {
    match can_ask_for_camera() {
        true => ask(video()),
        false => watch::Sender::new(Permission::Refused).subscribe(),
    }
}

/// macOS ends a program that asks for the camera without a text for the question. Ours is in `Info.plist`, which
/// `build.rs` puts into the program itself.
pub fn can_ask_for_camera() -> bool {
    let key = ns_string!("NSCameraUsageDescription");
    NSBundle::mainBundle()
        .objectForInfoDictionaryKey(key)
        .is_some()
}

fn for_media(media: &AVMediaType) -> Permission {
    // SAFETY: the method only reads, and takes the media types of audio and video.
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) } {
        AVAuthorizationStatus::Authorized => Permission::Granted,
        AVAuthorizationStatus::NotDetermined => Permission::Undecided,
        _ => Permission::Refused,
    }
}

fn ask(media: &AVMediaType) -> watch::Receiver<Permission> {
    let (permission, answer) = watch::channel(for_media(media));
    if *answer.borrow() == Permission::Undecided {
        let on_answer = RcBlock::new(move |granted: Bool| {
            permission.send_replace(match granted.as_bool() {
                true => Permission::Granted,
                false => Permission::Refused,
            });
        });
        // SAFETY: takes the media types of audio and video. The block may be called on any thread, and all it
        // holds is a sender, which allows that.
        unsafe {
            AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &on_answer);
        }
    }
    answer
}

pub(crate) fn audio() -> &'static AVMediaType {
    // SAFETY: a constant of the framework.
    unsafe { AVMediaTypeAudio }.expect("macOS knows audio")
}

pub(crate) fn video() -> &'static AVMediaType {
    // SAFETY: a constant of the framework.
    unsafe { AVMediaTypeVideo }.expect("macOS knows video")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test is a program without the text, and macOS would end it.
    #[test]
    fn a_program_without_a_text_for_the_question_does_not_ask_for_the_camera() {
        assert!(!can_ask_for_camera());
        assert_eq!(*ask_for_camera().borrow(), Permission::Refused);
    }
}
