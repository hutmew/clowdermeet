//! Another participant made of test signals, to try the desktop client or the web client without
//! a second person. Sends a tone, a camera and a screen with a clock in each, and reports which tone it hears.
//!
//!     cargo run -p clowdermeet-desktop --example synthetic_peer -- INVITE_LINK \
//!         [--server URL] [--codec h264|vp8] [--colour red|blue|green|yellow] [--screen on|off] \
//!         [--hertz 1000] [--seconds 30]

use std::time::Duration;

use anyhow::{Context as _, bail};
use clowdermeet_desktop::api::Api;
use clowdermeet_desktop::call::synthetic::{
    SAMPLE_RATE, STEP, SyntheticScreen, Tone, strongest_tone,
};
use clowdermeet_desktop::call::{Colour, DeviceId, Equipment, camera, screen};
use clowdermeet_protocol::InviteToken;
use futures_util::StreamExt as _;
use livekit::options::{TrackPublishOptions, VideoCodec, VideoEncoding};
use livekit::prelude::*;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use livekit::webrtc::rtp_parameters::DegradationPreference;
use livekit::webrtc::stats::RtcStats;
use livekit::webrtc::video_frame::{VideoFrame, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_source::{RtcVideoSource, VideoResolution};

struct Options {
    invite: InviteToken,
    server: String,
    codec: VideoCodec,
    colour: Colour,
    screen: bool,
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
            colour: Colour::Blue,
            screen: true,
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
                ("--colour", "red") => options.colour = Colour::Red,
                ("--colour", "blue") => options.colour = Colour::Blue,
                ("--colour", "green") => options.colour = Colour::Green,
                ("--colour", "yellow") => options.colour = Colour::Yellow,
                ("--screen", "on") => options.screen = true,
                ("--screen", "off") => options.screen = false,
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

    let equipment = Equipment::Synthetic(options.colour);
    let mut shown = Vec::new();
    let (track, pictures) = show(&room, &options, TrackSource::Camera, camera::SIZE).await?;
    shown.push(("camera", track));
    let take = Box::new(move |picture| {
        pictures.capture_frame(&camera::for_the_others(&picture));
    });
    // Both draw their pictures until they are dropped.
    let _camera = camera::open(equipment, &DeviceId::OfTheSystem, take);
    let mut _screen = None;
    if options.screen {
        let (width, height) = SyntheticScreen::SIZE;
        let size = (width as u32, height as u32);
        let (track, pictures) = show(&room, &options, TrackSource::Screenshare, size).await?;
        shown.push(("screen", track));
        let take = Box::new(move |picture| {
            pictures.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, picture));
        });
        _screen = Some(screen::open(equipment, take));
    }

    let mut report = tokio::time::interval(Duration::from_secs(5));
    let end = tokio::time::sleep(Duration::from_secs(options.seconds));
    tokio::pin!(end);
    loop {
        tokio::select! {
            () = &mut end => break,
            _ = report.tick() => print_sent(&shown).await,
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

/// Sends pictures in one size, so that the other side always gets the full one.
async fn show(
    room: &Room,
    options: &Options,
    source: TrackSource,
    (width, height): (u32, u32),
) -> anyhow::Result<(LocalVideoTrack, NativeVideoSource)> {
    let is_screen = source == TrackSource::Screenshare;
    let pictures = NativeVideoSource::new(VideoResolution { width, height }, is_screen);
    let native = RtcVideoSource::Native(pictures.clone());
    let track = LocalVideoTrack::create_video_track("clock", native);
    let a_second = match is_screen {
        true => screen::PICTURES_A_SECOND,
        false => camera::PICTURES_A_SECOND,
    };
    let settings = TrackPublishOptions {
        source,
        video_codec: options.codec,
        simulcast: false,
        // On a slow way there are fewer pictures instead of smaller ones.
        degradation_preference: Some(DegradationPreference::MaintainResolution),
        video_encoding: Some(VideoEncoding {
            max_bitrate: 4_000_000,
            max_framerate: a_second.into(),
        }),
        ..Default::default()
    };
    room.local_participant()
        .publish_track(LocalTrack::Video(track.clone()), settings)
        .await?;
    Ok((track, pictures))
}

async fn print_sent(shown: &[(&str, LocalVideoTrack)]) {
    for (what, track) in shown {
        for stat in track.get_stats().await.unwrap_or_default() {
            if let RtcStats::OutboundRtp(stat) = stat {
                println!(
                    "sent {} pictures of the {what} with {}x{} in total, encoder {}",
                    stat.outbound.frames_sent,
                    stat.outbound.frame_width,
                    stat.outbound.frame_height,
                    stat.outbound.encoder_implementation,
                );
            }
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
