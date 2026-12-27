//! The only module that knows LiveKit. Feeds the audio of a room into a `Recording`.

use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};

use clowdermeet_protocol::{LivekitToken, ParticipantId, RecordingManifest};
use livekit::prelude::*;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_stream::native::{NativeAudioStream, NativeAudioStreamOptions};
use livekit::webrtc::stats::RtcStats;
use tokio::sync::{mpsc::UnboundedReceiver, oneshot};
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;
use tokio_stream::StreamMap;
use tracing::{info, warn};

use crate::RecorderError;
use crate::recording::Recording;
use crate::timeline::{BufferReading, Clock, Cursor, Latency, QUEUE_SLOTS, SAMPLE_RATE};

/// Slots are written this much later, when nothing can arrive for them any more. This and the queue
/// bound the memory for each track.
const COMMIT_DELAY_SLOTS: u64 = QUEUE_SLOTS + Latency::MAX_SLOTS;
const COMMIT_INTERVAL: Duration = Duration::from_millis(100);
const READING_INTERVAL: Duration = Duration::from_secs(1);
/// How long the start waits for audio that does not arrive, for example because somebody has just lost the
/// network. It is recorded as soon as it does.
const HEAR_LIMIT: Duration = Duration::from_secs(2);
const HEAR_INTERVAL: Duration = Duration::from_millis(20);
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(5);
/// What was said right before the end is still on its way.
const IN_FLIGHT: Duration = Duration::from_millis(300);
/// How long whoever stops a recording waits until the recorder has left the room. Normally it takes some milliseconds.
const LEAVE_LIMIT: Duration = Duration::from_secs(1);
/// The jitter buffer may just have grown, and that is noticed after some seconds only. If it has not, this
/// adds a little fading noise.
const DRAIN_MARGIN: Duration = Duration::from_millis(100);
/// About -40 dBFS. Leaving out 10 ms of this or using them twice is not noticed.
const QUIET: u16 = 328;

type Events = UnboundedReceiver<RoomEvent>;

pub async fn join(url: &str, token: &LivekitToken) -> Result<(Room, Events), RecorderError> {
    let mut options = RoomOptions::default();
    // Video would only cost bandwidth here. `Tracks::on_event` asks for the audio.
    options.auto_subscribe = false;
    Room::connect(url, &token.0, options)
        .await
        .map_err(|error| RecorderError::Join(error.to_string()))
}

/// Asks for the audio of everybody who is there and waits until it arrives, normally about 0.3 s.
pub async fn hear(room: &Room, events: &mut Events) -> Result<Tracks, RecorderError> {
    let mut tracks = Tracks::default();
    let begun = Instant::now();
    loop {
        while let Ok(event) = events.try_recv() {
            if let RoomEvent::Disconnected { reason } = event {
                return Err(RecorderError::Join(format!("the room closed: {reason:?}")));
            }
            tracks.on_event(event, room);
        }
        if tracks.hear_everybody(room).await {
            return Ok(tracks);
        }
        if begun.elapsed() >= HEAR_LIMIT {
            warn!("the recording begins although not everybody can be heard");
            return Ok(tracks);
        }
        tokio::time::sleep(HEAR_INTERVAL).await;
    }
}

/// For the end of a recording, when its files are finished. `closing` is what closes the room. The library waits there
/// for its own tasks without a limit. If that takes long it goes on by itself, and nobody waits for it.
pub async fn leave(closing: impl Future<Output = RoomResult<()>> + Send + 'static) {
    let leaving = async {
        if let Err(error) = closing.await {
            // Not an error of the recording.
            warn!("cannot leave the room properly: {error}");
        }
    };
    let leaving = tokio::spawn(leaving);
    if tokio::time::timeout(LEAVE_LIMIT, leaving).await.is_err() {
        warn!(
            "the recorder is still leaving the room, and the recording ends without waiting for that"
        );
    }
}

/// Records until `stop` is used or dropped, or until the room closes. `zero` is sample 0. Stays in the room.
pub async fn record(
    room: &Room,
    mut events: Events,
    mut tracks: Tracks,
    mut recording: Recording,
    zero: Instant,
    mut stop: oneshot::Receiver<()>,
) -> io::Result<RecordingManifest> {
    let mut frames = Vec::new();
    let mut commit = tokio::time::interval(COMMIT_INTERVAL);
    commit.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut take_readings = tokio::time::interval(READING_INTERVAL);
    take_readings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_checkpoint = Instant::now();
    let mut end = None;

    loop {
        // In this order, so that after a slow write the waiting audio is taken in before the next
        // commit closes its slots.
        tokio::select! {
            biased;
            _ = &mut stop, if end.is_none() => end = Some(Instant::now()),
            event = events.recv() => match event {
                None | Some(RoomEvent::Disconnected { .. }) => {
                    info!("the room closed");
                    break;
                }
                Some(event) => tracks.on_event(event, room),
            },
            _ = tracks.streams.next_many(&mut frames, usize::MAX), if !tracks.streams.is_empty() => {
                tracks.on_frames(&frames, zero.elapsed(), &mut recording)?;
                frames.clear();
            }
            Some(Ok((track, reading))) = tracks.readings.join_next(), if !tracks.readings.is_empty() => {
                tracks.on_reading(&track, reading);
            }
            _ = take_readings.tick() => tracks.take_readings(),
            _ = commit.tick() => {
                if end.is_some_and(|end| end.elapsed() >= IN_FLIGHT) {
                    break;
                }
                tracks.remove_ended();
                let now = tracks.clock.slot(zero.elapsed());
                recording.commit(now.saturating_sub(COMMIT_DELAY_SLOTS))?;
                if last_checkpoint.elapsed() >= CHECKPOINT_INTERVAL {
                    recording.checkpoint()?;
                    last_checkpoint = Instant::now();
                }
            }
        }
    }

    let end = end.unwrap_or_else(Instant::now);
    let begun = Instant::now();
    recording.commit(tracks.clock.slot(end.duration_since(zero)))?;
    let manifest = recording.checkpoint()?;
    let took_ms = begun.elapsed().as_millis() as u64;
    info!(took_ms, "the audio files are finished");
    Ok(manifest)
}

/// The audio tracks being received.
#[derive(Default)]
pub struct Tracks {
    clock: Clock,
    streams: StreamMap<TrackSid, NativeAudioStream>,
    places: HashMap<TrackSid, Place>,
    readings: JoinSet<(TrackSid, Option<BufferReading>)>,
}

struct Place {
    track: RemoteAudioTrack,
    id: ParticipantId,
    name: String,
    /// Set by the first frame: the index of the participant in the recording, and where the frames belong.
    recorded: Option<(usize, Cursor)>,
    latency: Latency,
    /// Set when the track has ended, but what was said last is still in the jitter buffer.
    until: Option<Instant>,
}

impl Tracks {
    fn on_event(&mut self, event: RoomEvent, room: &Room) {
        match event {
            RoomEvent::Connected {
                participants_with_tracks,
            } => {
                for (_, publications) in participants_with_tracks {
                    publications.iter().for_each(subscribe_to_audio);
                }
            }
            RoomEvent::TrackPublished { publication, .. } => subscribe_to_audio(&publication),
            RoomEvent::TrackSubscribed {
                track: RemoteTrack::Audio(track),
                participant,
                ..
            } => {
                let id = ParticipantId(participant.identity().to_string());
                info!(participant = %id, track = %track.sid(), "recording a track");
                let stream = NativeAudioStream::with_options(
                    track.rtc_track(),
                    SAMPLE_RATE as i32,
                    1,
                    NativeAudioStreamOptions {
                        queue_size_frames: Some(QUEUE_SLOTS as usize),
                    },
                );
                self.streams.insert(track.sid(), stream);
                let place = Place {
                    id,
                    name: participant.name(),
                    recorded: None,
                    latency: Latency::new(),
                    until: None,
                    track,
                };
                self.places.insert(place.track.sid(), place);
            }
            RoomEvent::TrackUnsubscribed { track, .. } => {
                info!(track = %track.sid(), "a track ended");
                if let Some(place) = self.places.get_mut(&track.sid()) {
                    place.until = Some(Instant::now() + place.latency.applied() + DRAIN_MARGIN);
                }
            }
            RoomEvent::TrackSubscriptionFailed {
                participant, error, ..
            } => warn!(participant = %participant.identity(), "cannot receive a track: {error}"),
            RoomEvent::Reconnecting => warn!("lost the connection to the room"),
            RoomEvent::Reconnected => {
                info!("back in the room");
                // LiveKit announces the tracks again while it is still reconnecting, and loses what
                // is asked for at that moment.
                for participant in room.remote_participants().values() {
                    participant
                        .track_publications()
                        .values()
                        .for_each(subscribe_to_audio);
                }
            }
            _ => {}
        }
    }

    /// Everybody who has a microphone or shares sound.
    pub fn people(&self) -> impl Iterator<Item = (ParticipantId, String)> {
        let places = self.places.values();
        places.map(|place| (place.id.clone(), place.name.clone()))
    }

    /// Whether audio arrives from everybody whose microphone is on.
    async fn hear_everybody(&self, room: &Room) -> bool {
        let people = room.remote_participants();
        for publication in people
            .values()
            .flat_map(|person| person.track_publications())
        {
            let (sid, publication) = publication;
            if publication.kind() != TrackKind::Audio {
                continue;
            }
            let Some(place) = self.places.get(&sid) else {
                return false;
            };
            // Nothing has to arrive from somebody who is muted.
            let arrives =
                async |track| matches!(read_buffer(track).await, Some(r) if r.samples > 0);
            if !publication.is_muted() && !arrives(&place.track).await {
                return false;
            }
        }
        true
    }

    /// The streams do not end by themselves.
    fn remove_ended(&mut self) {
        let ended = |place: &Place| place.until.is_some_and(|until| until <= Instant::now());
        for sid in self
            .places
            .extract_if(|_, place| ended(place))
            .map(|(sid, _)| sid)
        {
            self.streams.remove(&sid);
        }
    }

    /// `frames` are all that were waiting when they were read, at `at`.
    fn on_frames(
        &mut self,
        frames: &[(TrackSid, AudioFrame<'_>)],
        at: Duration,
        recording: &mut Recording,
    ) -> io::Result<()> {
        let clock = &mut self.clock;
        for (sid, frame) in frames {
            let Some(place) = self.places.get_mut(sid) else {
                continue;
            };
            let (participant, cursor) = match &mut place.recorded {
                Some(recorded) => recorded,
                None => {
                    let participant =
                        recording.participant(place.id.clone(), place.name.clone())?;
                    let waiting = frames.iter().filter(|(other, _)| other == sid).count();
                    let cursor = Cursor::new(clock, at, waiting);
                    place.recorded.insert((participant, cursor))
                }
            };
            let Some(heard) = cursor.place(clock, at) else {
                continue;
            };
            let samples = &frame.data;
            let quiet = samples.iter().all(|sample| sample.unsigned_abs() < QUIET);
            for slot in place.latency.compensate(heard, quiet) {
                recording.add(*participant, slot, samples);
            }
        }
        Ok(())
    }

    fn take_readings(&mut self) {
        for (sid, place) in &self.places {
            let (sid, track) = (sid.clone(), place.track.clone());
            self.readings
                .spawn(async move { (sid, read_buffer(&track).await) });
        }
    }

    fn on_reading(&mut self, track: &TrackSid, reading: Option<BufferReading>) {
        if let (Some(place), Some(reading)) = (self.places.get_mut(track), reading) {
            place.latency.read(reading);
        }
    }
}

fn subscribe_to_audio(publication: &RemoteTrackPublication) {
    if publication.kind() == TrackKind::Audio {
        publication.set_subscribed(true);
    }
}

async fn read_buffer(track: &RemoteAudioTrack) -> Option<BufferReading> {
    let stats = track.get_stats().await.ok()?;
    stats.into_iter().find_map(|stats| match stats {
        RtcStats::InboundRtp(stats) => Some(BufferReading {
            waited_seconds: stats.inbound.jitter_buffer_delay,
            samples: stats.inbound.jitter_buffer_emitted_count,
        }),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use clowdermeet_protocol::{RecordingId, RoomId};
    use livekit::SimulateScenario;
    use tokio::time::sleep;

    use super::*;
    use crate::support::{Flaws, Microphone, Stage, hears, read_wav, tone};

    #[tokio::test]
    async fn nobody_waits_for_a_room_that_does_not_close() {
        let (close, closed) = oneshot::channel();
        let (gone, is_gone) = oneshot::channel();
        let asked = Instant::now();
        leave(async move {
            closed.await.unwrap();
            gone.send(()).unwrap();
            Ok(())
        })
        .await;
        assert!((LEAVE_LIMIT..LEAVE_LIMIT * 3).contains(&asked.elapsed()));
        // It is not broken off either, or the recorder would stay in the room.
        close.send(()).unwrap();
        is_gone.await.unwrap();

        let asked = Instant::now();
        leave(async { Err(RoomError::AlreadyClosed) }).await;
        assert!(asked.elapsed() < LEAVE_LIMIT);
    }

    /// Here and not in tests/live.rs, because it breaks the recorder's own connection.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs scripts/with-stack.sh"]
    async fn the_recording_goes_on_after_the_recorder_reconnects() {
        let stage = Stage::new("recorder-reconnect");
        let host = stage.join("host").await;
        let microphone = Microphone::new(Instant::now(), Flaws::default(), tone(440.0));
        microphone.publish(&host, TrackSource::Microphone).await;

        let dir = tempfile::tempdir().unwrap();
        let (room, mut events) = join(&stage.url, &stage.recorder_token()).await.unwrap();
        let tracks = hear(&room, &mut events).await.unwrap();
        let (rec, meeting) = (RecordingId("rec".into()), RoomId(stage.room.clone()));
        let recording =
            Recording::create(dir.path().into(), rec, meeting, tracks.people()).unwrap();
        let (stop, stopped) = oneshot::channel();
        let break_connection = async {
            for scenario in [
                SimulateScenario::SignalReconnect,
                SimulateScenario::FullReconnect,
            ] {
                sleep(Duration::from_secs(4)).await;
                room.simulate_scenario(scenario).await.unwrap();
            }
            sleep(Duration::from_secs(4)).await;
            stop.send(()).unwrap();
        };
        let (manifest, ()) = tokio::join!(
            record(&room, events, tracks, recording, Instant::now(), stopped),
            break_connection
        );
        let manifest = manifest.unwrap();

        let [track] = &manifest.participants[..] else {
            panic!("{manifest:?}")
        };
        let samples = read_wav(&dir.path().join(&track.file));
        assert_eq!(samples.len() as u64, manifest.duration_samples);
        // The first scenario only touches signalling, so it must not even be heard.
        assert!(hears(&samples, 440.0, 1.0..7.9));
        assert!(hears(&samples, 440.0, 10.0..11.9));
        let [gap] = track.gaps[..] else {
            panic!("{:?}", track.gaps)
        };
        assert!(
            (7.8..8.2).contains(&(gap.start_sample as f64 / 48_000.0)),
            "{gap:?}"
        );
        assert!(gap.length_samples < 48_000, "{gap:?}");
    }

    /// Here and not in tests/live.rs, because it makes the recorder's own thread stand still.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs scripts/with-stack.sh"]
    async fn a_standstill_longer_than_the_queue_does_not_move_the_audio_after_it() {
        let stage = Stage::new("recorder-standstill");
        let host = stage.join("host").await;
        let zero = Instant::now();
        let (before, after) = (tone(440.0), tone(1000.0));
        let sound = move |t| if t < 6.5 { before(t) } else { after(t) };
        let microphone = Microphone::new(zero, Flaws::default(), sound);
        microphone.publish(&host, TrackSource::Microphone).await;

        let dir = tempfile::tempdir().unwrap();
        let (room, mut events) = join(&stage.url, &stage.recorder_token()).await.unwrap();
        let tracks = hear(&room, &mut events).await.unwrap();
        let (rec, meeting) = (RecordingId("rec".into()), RoomId(stage.room.clone()));
        let recording =
            Recording::create(dir.path().into(), rec, meeting, tracks.people()).unwrap();
        let (stop, stopped) = oneshot::channel();
        let until = |second| sleep((zero + Duration::from_secs(second)) - Instant::now());
        let stand_still = async {
            until(5).await;
            // Blocks `record` too, because both run in this task.
            std::thread::sleep(Duration::from_secs(2));
            until(9).await;
            stop.send(()).unwrap();
        };
        let (manifest, ()) = tokio::join!(
            record(&room, events, tracks, recording, zero, stopped),
            stand_still
        );
        let manifest = manifest.unwrap();

        let samples = read_wav(&dir.path().join(&manifest.participants[0].file));
        assert!(hears(&samples, 440.0, 3.0..4.7));
        // The queue holds one of the two seconds. The other is lost, and its silence belongs here.
        assert!(!hears(&samples, 440.0, 5.1..5.7));
        assert!(hears(&samples, 440.0, 6.1..6.4));
        assert!(hears(&samples, 1000.0, 6.6..8.9));
    }
}
