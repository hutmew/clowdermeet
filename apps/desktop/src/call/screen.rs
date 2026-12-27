//! What we share of our screen. macOS itself asks what that is to be, and shows in the menu bar that it goes on.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use livekit::webrtc::desktop_capturer::{
    CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions, DesktopFrame,
};
use livekit::webrtc::native::yuv_helper::argb_to_i420;
use livekit::webrtc::video_frame::I420Buffer;
use objc2_foundation::{NSOperatingSystemVersion, NSProcessInfo};

use super::capture::{Capture, CaptureEnd};
use super::synthetic::SyntheticScreen;
use super::{Equipment, MediaFailure};

pub const PICTURES_A_SECOND: u32 = 15;
/// Larger screens are sent smaller than they are.
const LARGEST: (u32, u32) = (1920, 1080);

/// Gets every picture, on a thread that may wait for a moment.
pub type Take = Box<dyn FnMut(I420Buffer) + Send>;

/// Whether 画面を共有 makes sense here. The chooser of macOS exists from version 14 on, and without it the main screen
/// would be shared without anybody having chosen it.
pub fn can_share() -> bool {
    NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(NSOperatingSystemVersion {
        majorVersion: 14,
        minorVersion: 0,
        patchVersion: 0,
    })
}

/// Opens the chooser of macOS. `Denied` before the first picture means that the person has closed it without choosing.
pub fn open(equipment: Equipment, take: Take) -> Capture {
    Capture::start("shared screen", move |end| match equipment {
        Equipment::Real if can_share() => film(take, end),
        Equipment::Real => end.fail(MediaFailure::Other),
        Equipment::Synthetic(colour) => pretend(SyntheticScreen::new(colour), take, end),
    })
}

/// WebRTC's own capturer only gives a picture when it is asked for one.
fn film(mut take: Take, end: &CaptureEnd) {
    let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Generic);
    options.set_sck_system_picker(true);
    options.set_include_cursor(true);
    let Some(mut capturer) = DesktopCapturer::new(options) else {
        return end.fail(MediaFailure::Other);
    };
    let on_picture = end.on_picture();
    let is_over = Arc::new(AtomicBool::new(false));
    let ended = is_over.clone();
    capturer.start_capture(None, move |result| match result {
        Ok(picture) => {
            if let Some(picture) = in_the_size_to_send(Shot::from(&picture)) {
                take(picture);
                on_picture();
            }
        }
        // Nobody has chosen anything yet. Afterwards a screen that stands still gives the same picture again.
        Err(CaptureError::Temporary) => {}
        Err(CaptureError::Permanent) => ended.store(true, Ordering::Relaxed),
    });
    in_time(end, || {
        capturer.capture_frame();
        let is_over = is_over.load(Ordering::Relaxed);
        if is_over {
            // WebRTC does not tell a chooser that was closed from anything else that goes wrong before the first
            // picture. Afterwards somebody has stopped it in the menu bar, or has closed the window.
            end.fail(MediaFailure::Denied);
        }
        !is_over
    });
}

fn pretend(mut screen: SyntheticScreen, mut take: Take, end: &CaptureEnd) {
    let on_picture = end.on_picture();
    in_time(end, || {
        let (width, height) = SyntheticScreen::SIZE;
        let shot = Shot {
            width: width as u32,
            height: height as u32,
            stride: width as u32 * 4,
            bytes: screen.picture(),
        };
        if let Some(picture) = in_the_size_to_send(shot) {
            take(picture);
            on_picture();
        }
        true
    });
}

/// Calls `capture` until it says no or nobody wants the screen any more.
fn in_time(end: &CaptureEnd, mut capture: impl FnMut() -> bool) {
    let mut next = Instant::now();
    while end.is_wanted_after(next.saturating_duration_since(Instant::now())) && capture() {
        // A busy Mac leaves pictures out instead of making them up later.
        next = (next + Duration::from_secs(1) / PICTURES_A_SECOND).max(Instant::now());
    }
}

/// A picture as macOS gives it: blue, green, red and something else in turn.
struct Shot<'a> {
    width: u32,
    height: u32,
    stride: u32,
    bytes: &'a [u8],
}

impl<'a> From<&'a DesktopFrame> for Shot<'a> {
    fn from(picture: &'a DesktopFrame) -> Self {
        Self {
            width: picture.width().max(0) as u32,
            height: picture.height().max(0) as u32,
            stride: picture.stride(),
            bytes: picture.data(),
        }
    }
}

/// Never larger than it was. None for a window that has no size at the moment.
fn in_the_size_to_send(shot: Shot<'_>) -> Option<I420Buffer> {
    // A colour belongs to four pixels, so an odd line at the edge has none of its own.
    let (width, height) = (shot.width & !1, shot.height & !1);
    if width == 0 || height == 0 {
        return None;
    }
    let mut picture = I420Buffer::new(width, height);
    let (y_stride, u_stride, v_stride) = picture.strides();
    let (y, u, v) = picture.data_mut();
    argb_to_i420(
        shot.bytes,
        shot.stride,
        y,
        y_stride,
        u,
        u_stride,
        v,
        v_stride,
        width as i32,
        height as i32,
    );
    match size_to_send((width, height)) {
        size if size == (width, height) => Some(picture),
        (width, height) => Some(picture.scale(width as i32, height as i32)),
    }
}

fn size_to_send((width, height): (u32, u32)) -> (u32, u32) {
    let fits = |side: u32, largest: u32| f64::from(largest) / f64::from(side);
    let scale = fits(width, LARGEST.0).min(fits(height, LARGEST.1)).min(1.);
    let even = |side: u32| ((f64::from(side) * scale).round() as u32 & !1).max(2);
    (even(width), even(height))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::call::Colour;

    #[test]
    fn a_screen_is_sent_smaller_but_never_larger_and_keeps_its_shape() {
        assert_eq!(size_to_send((1920, 1080)), (1920, 1080));
        assert_eq!(size_to_send((800, 602)), (800, 602));
        assert_eq!(size_to_send((3840, 2160)), (1920, 1080));
        assert_eq!(size_to_send((3456, 2234)), (1670, 1080));
        assert_eq!(size_to_send((1080, 1920)), (608, 1080));
        // A narrow strip is still a picture.
        assert_eq!(size_to_send((20000, 2)), (1920, 2));
    }

    #[test]
    fn an_odd_edge_is_left_out_and_a_window_without_a_size_gives_nothing() {
        let red = [0x20, 0x20, 0xe0, 0xff];
        let shot = |width, height, bytes| Shot {
            width,
            height,
            stride: 20,
            bytes,
        };
        let bytes = red.repeat(5 * 3);
        let picture = in_the_size_to_send(shot(5, 3, &bytes)).unwrap();
        let (y, u, v) = picture.data();
        assert_eq!((y.len(), u.len()), (4 * 2, 2));
        // Red in limited range.
        assert!(
            y[0].abs_diff(94) < 3 && u[0] < 110 && v[0] > 195,
            "{y:?} {u:?} {v:?}"
        );
        assert!(in_the_size_to_send(shot(1, 3, &bytes)).is_none());
        assert!(in_the_size_to_send(shot(0, 0, &[])).is_none());
    }

    #[tokio::test]
    async fn a_synthetic_screen_comes_until_nobody_wants_it() {
        let (sender, taken) = mpsc::channel();
        let take = Box::new(move |picture: I420Buffer| {
            let (y, _, _) = picture.data();
            let _ = sender.send(y.len());
        });
        let mut screen = open(Equipment::Synthetic(Colour::Red), take);
        assert_eq!(screen.opened().await, Ok(()));
        screen.close().await;
        assert_eq!(taken.iter().next(), Some(1600 * 1000));
    }
}
