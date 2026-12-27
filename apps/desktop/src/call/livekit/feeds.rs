//! The pictures of the others.

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt as _;
use livekit::prelude::*;
use livekit::track::TrackDimension;
use livekit::webrtc::stats::RtcStats;
use livekit::webrtc::video_frame::{BoxVideoFrame, I420Buffer, VideoBuffer as _};
use livekit::webrtc::video_stream::native::NativeVideoStream;
use tokio::sync::watch;

use crate::call::pixels::{Copier, PixelBuffer, Plane, Planes};
use crate::call::{Picture, PictureMeter, VideoFeed};

/// How often to check that what is decoded also arrives, and how large the pictures have to be.
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// Without a pause the media server would not notice that a subscription has ended.
const UNSUBSCRIBED_FOR: Duration = Duration::from_millis(500);

pub(super) fn open(track: &RemoteVideoTrack, publication: RemoteTrackPublication) -> VideoFeed {
    let (sender, pictures) = watch::channel(None);
    let feed = VideoFeed {
        track: track.sid().to_string(),
        is_screen: publication.source() == TrackSource::Screenshare,
        pictures,
        meter: Default::default(),
    };
    let meter = feed.meter.clone();
    tokio::spawn(prepare_pictures(track.clone(), publication, sender, meter));
    feed
}

/// How many pictures the decoder has made and how many of them we got.
#[derive(Clone, Copy, Default)]
struct Flow {
    decoded: u32,
    arrived: u64,
}

impl Flow {
    fn is_blocked_since(self, before: Flow) -> bool {
        self.arrived == before.arrived && self.decoded >= before.decoded + 10
    }
}

async fn frames_decoded(track: &RemoteVideoTrack) -> u32 {
    let stats = track.get_stats().await.unwrap_or_default();
    let decoded = stats.iter().find_map(|stat| match stat {
        RtcStats::InboundRtp(stat) => Some(stat.inbound.frames_decoded),
        _ => None,
    });
    decoded.unwrap_or(0)
}

/// Turns decoded frames into drawable pictures until nobody looks at them any more.
async fn prepare_pictures(
    track: RemoteVideoTrack,
    publication: RemoteTrackPublication,
    pictures: watch::Sender<Option<Picture>>,
    meter: Arc<PictureMeter>,
) {
    let mut frames = NativeVideoStream::new(track.rtc_track());
    let mut copier = Copier::default();
    let mut check = tokio::time::interval(CHECK_EVERY);
    let mut before = Flow::default();
    let is_screen = publication.source() == TrackSource::Screenshare;
    let mut size = None;
    let mut asked = None;
    let mut number = 0;
    loop {
        let frame = tokio::select! {
            frame = frames.next() => frame,
            _ = pictures.closed() => None,
            _ = check.tick() => {
                let now = Flow { decoded: frames_decoded(&track).await, arrived: number };
                if now.is_blocked_since(before) {
                    // The media server (1.14.1) sometimes begins with two pictures of the same time, one after the
                    // other. WebRTC concludes that the clock of the camera hardly moves, and keeps back all later
                    // pictures because they seem to be far too early. A new subscription learns the clock anew.
                    tracing::warn!(track = %track.sid(), "pictures are decoded but do not arrive");
                    publication.set_subscribed(false);
                    tokio::time::sleep(UNSUBSCRIBED_FOR).await;
                    publication.set_subscribed(true);
                    return;
                }
                before = now;
                let shown = meter.take_seen().zip(size);
                let wanted = shown.map(|(place, size)| size_for(place, size, is_screen));
                // Until the window has shown a picture they all come in full.
                if let Some((width, height)) = wanted
                    && wanted != asked
                    && publication.simulcasted()
                {
                    asked = wanted;
                    tracing::debug!(track = %track.sid(), width, height, "asked for pictures");
                    publication.update_video_dimensions(TrackDimension(width, height));
                }
                continue;
            }
        };
        let Some(frame) = frame else { return };
        number += 1;
        size = Some((frame.buffer.width(), frame.buffer.height()));
        let direct = drawable(&frame);
        meter.decoded(direct.is_none());
        let pixels = match direct {
            Some(pixels) => pixels,
            None => match copy(&frame, &mut copier) {
                Ok(pixels) => pixels,
                Err(error) => {
                    tracing::warn!(%error, "skipped a picture");
                    continue;
                }
            },
        };
        pictures.send_replace(Some(Picture { pixels, number }));
    }
}

/// How large a picture is where the window shows it. A camera fills its place, and a screen fits into it.
fn size_for(place: (u32, u32), picture: (u32, u32), is_screen: bool) -> (u32, u32) {
    let fits = |place: u32, side: u32| f64::from(place) / f64::from(side.max(1));
    let (across, down) = (fits(place.0, picture.0), fits(place.1, picture.1));
    let scale = match is_screen {
        true => across.min(down),
        false => across.max(down),
    };
    let scaled = |side: u32| (f64::from(side) * scale).round() as u32;
    (scaled(picture.0), scaled(picture.1))
}

/// The hardware decoder already writes into GPU memory, so its buffer can be drawn as it is.
fn drawable(frame: &BoxVideoFrame) -> Option<PixelBuffer> {
    let native = frame.buffer.as_native()?;
    // SAFETY: the pointer is valid while `frame` lives, and the decoder is done with the buffer.
    unsafe { PixelBuffer::from_decoder(native.get_cv_pixel_buffer()) }
}

fn copy(frame: &BoxVideoFrame, copier: &mut Copier) -> anyhow::Result<PixelBuffer> {
    copier.copy(&planes(&frame.buffer.to_i420()))
}

pub(super) fn planes(picture: &I420Buffer) -> Planes<'_> {
    let (y, u, v) = picture.data();
    let (y_stride, u_stride, v_stride) = picture.strides();
    let plane = |bytes, stride: u32| Plane {
        bytes,
        stride: stride as usize,
    };
    Planes {
        width: picture.width() as usize,
        height: picture.height() as usize,
        y: plane(y, y_stride),
        u: plane(u, u_stride),
        v: plane(v, v_stride),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_that_are_decoded_and_do_not_arrive_are_blocked() {
        let flow = |decoded, arrived| Flow { decoded, arrived };
        assert!(flow(30, 2).is_blocked_since(flow(3, 2)));
        // A slow start, a camera that is off, and a normal second.
        assert!(!flow(9, 0).is_blocked_since(flow(0, 0)));
        assert!(!flow(30, 28).is_blocked_since(flow(30, 28)));
        assert!(!flow(60, 58).is_blocked_since(flow(30, 28)));
    }

    #[test]
    fn a_small_place_wants_a_small_picture_and_a_cut_one_is_larger_than_its_place() {
        let hd = (1280, 720);
        assert_eq!(size_for((320, 180), hd, false), (320, 180));
        // A camera is cut at the sides, and still needs its whole height.
        assert_eq!(size_for((200, 180), hd, false), (320, 180));
        assert_eq!(size_for((320, 90), hd, false), (320, 180));
        // A screen has bars instead.
        assert_eq!(size_for((320, 90), hd, true), (160, 90));
        // It does not matter which size arrives at the moment.
        assert_eq!(size_for((200, 180), (320, 180), false), (320, 180));
    }
}
