//! Another participant made of test signals, to try the desktop client or the web client without
//! a second person. Sends a tone and moving colour bars, and reports which tone it hears.
//!
//!     cargo run -p clowdermeet-desktop --example synthetic_peer -- INVITE_LINK \
//!         [--server URL] [--codec h264|vp8] [--hertz 1000] [--seconds 30]

use std::time::Duration;

use anyhow::{Context as _, bail};
use clowdermeet_desktop::api::Api;
use clowdermeet_desktop::call::synthetic::{SAMPLE_RATE, STEP, Tone, strongest_tone};
use clowdermeet_protocol::InviteToken;
use futures_util::StreamExt as _;
use livekit::options::{TrackPublishOptions, VideoCodec, VideoEncoding};
use livekit::prelude::*;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use livekit::webrtc::stats::RtcStats;
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_source::{RtcVideoSource, VideoResolution};

const WIDTH: usize = 1280;
const HEIGHT: usize = 720;
const FRAMES_PER_SECOND: u32 = 30;

struct Options {
    invite: InviteToken,
    server: String,
    codec: VideoCodec,
    hertz: u32,
    seconds: u64,
}

impl Options {
    fn parse() -> anyhow::Result<Self> {
        let mut arguments = std::env::args().skip(1);
        let link = arguments.next().context("needs an invite link")?;
        let mut options = Self {
            invite: InviteToken::from_link(&link).context("not an invite link")?,
            server: "http://127.0.0.1:8787".into(),
            codec: VideoCodec::H264,
            hertz: 1000,
            seconds: 30,
        };
        while let Some(name) = arguments.next() {
            let value = arguments
                .next()
                .with_context(|| format!("{name} needs a value"))?;
            match (name.as_str(), value.as_str()) {
                ("--server", _) => options.server = value,
                ("--codec", "h264") => options.codec = VideoCodec::H264,
                ("--codec", "vp8") => options.codec = VideoCodec::VP8,
                ("--hertz", _) => options.hertz = value.parse()?,
                ("--seconds", _) => options.seconds = value.parse()?,
                _ => bail!("unknown option {name} {value}"),
            }
        }
        Ok(options)
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let options = Options::parse()?;
    let (joined, _) = Api::new(options.server.parse()?)?
        .join(&options.invite, "参加者B".into(), None)
        .await?;
    let (room, mut events) = Room::connect(
        &joined.livekit_url,
        &joined.livekit_token.0,
        RoomOptions::default(),
    )
    .await?;
    println!("joined as {:?}", joined.role);

    let voice = NativeAudioSource::new(Default::default(), SAMPLE_RATE, 1, 100);
    let track = LocalAudioTrack::create_audio_track("tone", RtcAudioSource::Native(voice.clone()));
    let microphone = TrackPublishOptions {
        source: TrackSource::Microphone,
        ..Default::default()
    };
    room.local_participant()
        .publish_track(LocalTrack::Audio(track), microphone)
        .await?;
    tokio::spawn(speak(voice, options.hertz));

    let resolution = VideoResolution {
        width: WIDTH as u32,
        height: HEIGHT as u32,
    };
    let camera = NativeVideoSource::new(resolution, false);
    let video = LocalVideoTrack::create_video_track("bars", RtcVideoSource::Native(camera.clone()));
    let settings = TrackPublishOptions {
        source: TrackSource::Camera,
        video_codec: options.codec,
        // One layer, so that the other side always gets the full size.
        simulcast: false,
        video_encoding: Some(VideoEncoding {
            max_bitrate: 4_000_000,
            max_framerate: FRAMES_PER_SECOND.into(),
        }),
        ..Default::default()
    };
    room.local_participant()
        .publish_track(LocalTrack::Video(video.clone()), settings)
        .await?;
    tokio::spawn(film(camera));

    let mut report = tokio::time::interval(Duration::from_secs(5));
    let end = tokio::time::sleep(Duration::from_secs(options.seconds));
    tokio::pin!(end);
    loop {
        tokio::select! {
            () = &mut end => break,
            _ = report.tick() => print_sent(&video).await,
            event = events.recv() => match event {
                Some(RoomEvent::TrackSubscribed {
                    track: RemoteTrack::Audio(track),
                    participant,
                    ..
                }) => {
                    tokio::spawn(listen(participant.name(), track));
                }
                Some(RoomEvent::RoomMetadataChanged { metadata, .. }) => {
                    println!("recording state: {metadata}");
                }
                Some(RoomEvent::TrackMuted { participant, .. }) => {
                    println!("{} muted", participant.name());
                }
                Some(RoomEvent::TrackUnmuted { participant, .. }) => {
                    println!("{} unmuted", participant.name());
                }
                Some(RoomEvent::ParticipantConnected(participant)) => {
                    println!("{} came", participant.name());
                }
                Some(RoomEvent::ParticipantDisconnected(participant)) => {
                    println!("{} left", participant.name());
                }
                Some(RoomEvent::Disconnected { reason }) => bail!("disconnected: {reason:?}"),
                Some(_) => {}
                None => break,
            },
        }
    }
    room.close().await?;
    Ok(())
}

async fn print_sent(video: &LocalVideoTrack) {
    for stat in video.get_stats().await.unwrap_or_default() {
        if let RtcStats::OutboundRtp(stat) = stat {
            println!(
                "sent {} pictures of {}x{} in total, encoder {}",
                stat.outbound.frames_sent,
                stat.outbound.frame_width,
                stat.outbound.frame_height,
                stat.outbound.encoder_implementation,
            );
        }
    }
}

async fn speak(voice: NativeAudioSource, hertz: u32) {
    let mut tone = Tone::new(hertz);
    loop {
        let frame = AudioFrame {
            data: tone.next_step().to_vec().into(),
            sample_rate: SAMPLE_RATE,
            num_channels: 1,
            samples_per_channel: STEP as u32,
        };
        if voice.capture_frame(&frame).await.is_err() {
            return;
        }
    }
}

async fn listen(name: String, track: RemoteAudioTrack) {
    let mut frames = NativeAudioStream::new(track.rtc_track(), SAMPLE_RATE as i32, 1);
    let mut second = Vec::new();
    while let Some(frame) = frames.next().await {
        second.extend_from_slice(&frame.data);
        if second.len() >= SAMPLE_RATE as usize {
            let heard = strongest_tone(&second);
            println!(
                "heard {name}: {} Hz, amplitude {}",
                heard.hertz, heard.amplitude
            );
            second.clear();
        }
    }
}

/// Eight colour bars that stand still, so that colours can be checked, and below them a pattern
/// that moves in every picture, so that a repeated or missing picture can be seen.
async fn film(camera: NativeVideoSource) {
    let mut clock = tokio::time::interval(Duration::from_secs(1) / FRAMES_PER_SECOND);
    let mut number = 0;
    loop {
        clock.tick().await;
        let mut buffer = I420Buffer::new(WIDTH as u32, HEIGHT as u32);
        paint(&mut buffer, number);
        camera.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
        number += 1;
    }
}

/// White, yellow, cyan, green, magenta, red, blue and black in limited range BT.601.
const BARS: [(u8, u8, u8); 8] = [
    (235, 128, 128),
    (210, 16, 146),
    (170, 166, 16),
    (145, 54, 34),
    (106, 202, 222),
    (81, 90, 240),
    (41, 240, 110),
    (16, 128, 128),
];

fn paint(buffer: &mut I420Buffer, number: usize) {
    let (y_stride, u_stride, v_stride) = buffer.strides();
    let (y, u, v) = buffer.data_mut();
    let bar = |x: usize, width: usize| BARS[x * BARS.len() / width];
    for (row, line) in y.chunks_mut(y_stride as usize).enumerate() {
        for (x, luma) in line.iter_mut().take(WIDTH).enumerate() {
            *luma = match row < HEIGHT / 2 {
                true => bar(x, WIDTH).0,
                false => 16 + ((x + row + number * 8) % 220) as u8,
            };
        }
    }
    for (plane, stride, channel) in [(u, u_stride, 1), (v, v_stride, 2)] {
        for (row, line) in plane.chunks_mut(stride as usize).enumerate() {
            for (x, chroma) in line.iter_mut().take(WIDTH / 2).enumerate() {
                let (_, u, v) = bar(x, WIDTH / 2);
                *chroma = match row < HEIGHT / 4 {
                    true if channel == 1 => u,
                    true => v,
                    false => 128,
                };
            }
        }
    }
}
