//! Records synthetic participants through a real media stack:
//!
//!     scripts/with-stack.sh cargo test -p clowdermeet-recorder -- --ignored

use std::time::{Duration, Instant};

use clowdermeet_protocol::{AudioTrack, RecordingId, RecordingManifest, RoomId};
use clowdermeet_recorder::{RecorderConfig, RecorderHandle, read_manifest};
use livekit::SimulateScenario;
use livekit::prelude::*;
use tempfile::TempDir;
use tokio::time::sleep;

mod support;
use support::{Flaws, Microphone, SAMPLE_RATE, Stage, hears, level, read_wav, tone};

async fn start(stage: &Stage, dir: &TempDir) -> RecorderHandle {
    clowdermeet_recorder::start(RecorderConfig {
        livekit_url: stage.url.clone(),
        livekit_token: stage.recorder_token(),
        recording_id: RecordingId("rec".into()),
        room_id: RoomId(stage.room.clone()),
        output_dir: dir.path().join("rec"),
    })
    .await
    .unwrap()
}

fn microphone(frequency: f64) -> Microphone {
    Microphone::new(Instant::now(), Flaws::default(), tone(frequency))
}

const SECOND: Duration = Duration::from_secs(1);

struct Files {
    manifest: RecordingManifest,
    dir: TempDir,
}

impl Files {
    fn of(&self, id: &str) -> (&AudioTrack, Vec<i16>) {
        let mut tracks = self.manifest.participants.iter();
        let track = tracks.find(|track| track.participant_id.0 == id).unwrap();
        (track, self.samples(&track.file))
    }

    fn samples(&self, file: &str) -> Vec<i16> {
        let samples = read_wav(&self.dir.path().join("rec").join(file));
        assert_eq!(
            samples.len() as u64,
            self.manifest.duration_samples,
            "{file}"
        );
        samples
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn people_come_mute_and_go() {
    let stage = Stage::new("people");
    let host = stage.join("host").await;
    let host_microphone = microphone(440.0);
    host_microphone
        .publish(&host, TrackSource::Microphone)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let handle = start(&stage, &dir).await;
    let begin = Instant::now();
    let until = async |second: u32| sleep((begin + second * SECOND) - Instant::now()).await;

    until(2).await;
    let guest = stage.join("guest").await;
    let guest_microphone = microphone(1000.0);
    guest_microphone
        .publish(&guest, TrackSource::Microphone)
        .await;
    until(4).await;
    host_microphone.track.mute();
    until(7).await;
    host_microphone.track.unmute();
    // A second track of the same person, like the sound of a shared screen.
    let shared = microphone(2500.0);
    shared.publish(&guest, TrackSource::ScreenshareAudio).await;
    until(9).await;
    guest.close().await.unwrap();
    until(11).await;
    let guest = stage.join("guest").await;
    guest_microphone
        .publish(&guest, TrackSource::Microphone)
        .await;
    until(13).await;
    assert!(
        host.remote_participants()
            .keys()
            .all(|id| id.as_str() == "guest")
    );
    let manifest = handle.stop().await.unwrap();

    let seconds = manifest.duration_samples as f64 / f64::from(SAMPLE_RATE);
    assert!((12.9..13.3).contains(&seconds), "{seconds} s");
    assert_eq!(manifest.participants.len(), 2);
    let files = Files { manifest, dir };

    let (track, samples) = files.of("host");
    assert!(hears(&samples, 440.0, 1.0..3.9));
    assert!(!hears(&samples, 440.0, 4.5..7.0));
    assert!(hears(&samples, 440.0, 7.5..12.9));
    let [muted] = track.gaps[..] else {
        panic!("{:?}", track.gaps)
    };
    assert!((2.5..3.5).contains(&(muted.length_samples as f64 / 48_000.0)));

    let (track, samples) = files.of("guest");
    assert!((2.0..2.7).contains(&(track.offset_samples as f64 / 48_000.0)));
    assert!(!hears(&samples, 1000.0, 0.0..2.0));
    assert!(hears(&samples, 1000.0, 3.0..8.9));
    assert!(!hears(&samples, 2500.0, 3.0..7.0));
    assert!(hears(&samples, 2500.0, 8.0..8.9));
    assert!(!hears(&samples, 1000.0, 9.2..11.0));
    assert!(hears(&samples, 1000.0, 12.0..12.9));
    let [away] = track.gaps[..] else {
        panic!("{:?}", track.gaps)
    };
    assert!((1.8..2.8).contains(&(away.length_samples as f64 / 48_000.0)));

    let mixed = files.samples(&files.manifest.mixed_file);
    assert!(hears(&mixed, 440.0, 1.0..3.9));
    assert!(hears(&mixed, 1000.0, 3.0..8.9));
    assert!(hears(&mixed, 2500.0, 8.0..8.9));
    assert!(!hears(&mixed, 440.0, 4.5..7.0));

    let on_disk = std::fs::read(files.dir.path().join("rec/manifest.json")).unwrap();
    let on_disk: RecordingManifest = serde_json::from_slice(&on_disk).unwrap();
    assert_eq!(on_disk, files.manifest);
}

/// The files of several people cost some time at the start, and each has to be there from the first sample on.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn everybody_who_is_there_is_recorded_from_the_first_moment() {
    let stage = Stage::new("start");
    let hertz = |n: u32| 500.0 + 300.0 * f64::from(n);
    let mut people = Vec::new();
    for n in 0..6 {
        let room = stage.join(&format!("person-{n}")).await;
        let microphone = microphone(hertz(n));
        microphone.publish(&room, TrackSource::Microphone).await;
        people.push((room, microphone));
    }
    // Nothing comes from this one, and nobody has to wait for that.
    people[5].1.track.mute();
    sleep(SECOND).await;

    let dir = tempfile::tempdir().unwrap();
    let asked = Instant::now();
    let handle = start(&stage, &dir).await;
    println!("started after {:?}", asked.elapsed());
    assert!(asked.elapsed() < SECOND);
    // Killed now it would leave no sound, but everybody's name.
    let left = read_manifest(&dir.path().join("rec")).unwrap();
    let mut names: Vec<_> = (left.participants.iter())
        .map(|track| &*track.display_name)
        .collect();
    names.sort();
    let everybody = [0, 1, 2, 3, 4, 5].map(|n| format!("person-{n}"));
    assert_eq!(names, everybody);
    sleep(2 * SECOND).await;
    let files = Files {
        manifest: handle.stop().await.unwrap(),
        dir,
    };
    for n in 0..5 {
        let (_, samples) = files.of(&format!("person-{n}"));
        let steps = samples[..SAMPLE_RATE as usize].as_chunks::<240>().0.iter();
        let silent: Vec<_> = (0..)
            .step_by(5)
            .zip(steps)
            .filter(|(_, step)| level(&step[..], hertz(n)) < 4000.0)
            .map(|(ms, _)| ms)
            .collect();
        println!("person-{n} is not heard at these ms: {silent:?}");
        assert!(silent.is_empty(), "person-{n}: {silent:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn the_start_does_not_wait_long_for_somebody_who_cannot_be_heard() {
    let stage = Stage::new("frozen");
    let (host, frozen) = (stage.join("host").await, stage.join("frozen").await);
    let host_microphone = microphone(440.0);
    host_microphone
        .publish(&host, TrackSource::Microphone)
        .await;
    let frozen_microphone = microphone(1000.0);
    frozen_microphone
        .publish(&frozen, TrackSource::Microphone)
        .await;
    sleep(SECOND).await;
    // The track stays, but nothing is sent any more.
    drop(frozen_microphone);
    sleep(SECOND).await;

    let dir = tempfile::tempdir().unwrap();
    let asked = Instant::now();
    let handle = start(&stage, &dir).await;
    let waited = asked.elapsed();
    println!("started after {waited:?}");
    assert!((2.0..3.0).contains(&waited.as_secs_f64()), "{waited:?}");
    sleep(2 * SECOND).await;
    let files = Files {
        manifest: handle.stop().await.unwrap(),
        dir,
    };
    assert!(hears(&files.of("host").1, 440.0, 0.0..1.9));
    assert!(!hears(&files.of("frozen").1, 1000.0, 0.0..1.9));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn the_last_words_before_leaving_are_recorded() {
    let stage = Stage::new("leaving");
    let dir = tempfile::tempdir().unwrap();
    let handle = start(&stage, &dir).await;
    let begin = Instant::now();
    // The second one's packets arrive up to 0.15 s late, so more of them wait in the jitter buffer.
    let jitter = Duration::from_millis(150);
    let guests = [("steady", Duration::ZERO), ("jittery", jitter)];
    for (n, (name, jitter)) in (0..).zip(guests) {
        let last_word = f64::from(6 * n + 5);
        let speech = tone(1000.0);
        let sound = move |t| if t < last_word { speech(t) } else { 0.0 };
        let microphone = Microphone::new(
            begin,
            Flaws {
                jitter,
                ..Default::default()
            },
            sound,
        );
        let guest = stage.join(name).await;
        microphone.publish(&guest, TrackSource::Microphone).await;
        let leaves = begin + Duration::from_secs_f64(last_word) + jitter;
        sleep(leaves - Instant::now()).await;
        guest.close().await.unwrap();
    }
    sleep(SECOND).await;
    let files = Files {
        manifest: handle.stop().await.unwrap(),
        dir,
    };
    for (n, (name, _)) in (0..).zip(guests) {
        let (_, samples) = files.of(name);
        let last = f64::from(6 * n + 5);
        assert!(hears(&samples, 1000.0, last - 2.0..last - 0.1), "{name}");
        let heard = |part: &[i16; 240]| level(part, 1000.0) > 4000.0;
        let end = samples.as_chunks().0.iter().rposition(heard).unwrap() as f64 / 200.0;
        // Less than nothing for the one whose packets were late, because the file does not know it.
        println!(
            "{name}: the tone ends {:.0} ms before it should",
            (last - end) * 1000.0
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_participant_who_comes_back_again_and_again_goes_on_in_the_same_file() {
    let stage = Stage::new("reloads");
    let dir = tempfile::tempdir().unwrap();
    let handle = start(&stage, &dir).await;
    let begin = Instant::now();
    let microphone = microphone(440.0);
    let until = async |second: f64| sleep((begin + SECOND.mul_f64(second)) - Instant::now()).await;
    let times = [(1.0, 4.0), (6.0, 9.0), (9.5, 13.0), (16.0, 19.0)];
    for (comes, leaves) in times {
        until(comes).await;
        let host = stage.join("host").await;
        microphone.publish(&host, TrackSource::Microphone).await;
        until(leaves).await;
        host.close().await.unwrap();
    }
    until(20.0).await;
    let files = Files {
        manifest: handle.stop().await.unwrap(),
        dir,
    };
    assert_eq!(files.manifest.participants.len(), 1);
    let (track, samples) = files.of("host");
    for (comes, leaves) in times {
        assert!(hears(&samples, 440.0, comes + 0.9..leaves - 0.1), "{comes}");
    }
    // One for each absence, and the last one goes on to the end.
    let seconds = |samples| samples as f64 / f64::from(SAMPLE_RATE);
    let gaps: Vec<_> = (track.gaps.iter())
        .map(|gap| (seconds(gap.start_sample), seconds(gap.length_samples)))
        .collect();
    println!("{gaps:.2?}");
    assert_eq!(gaps.len(), 4, "{gaps:?}");
    for ((_, leaves), (gap, _)) in times.iter().zip(&gaps) {
        assert!((gap - leaves).abs() < 0.15, "{gaps:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_participant_who_reconnects_goes_on_in_the_same_file() {
    let stage = Stage::new("reconnect");
    let host = stage.join("host").await;
    let host_microphone = microphone(440.0);
    host_microphone
        .publish(&host, TrackSource::Microphone)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let handle = start(&stage, &dir).await;
    sleep(3 * SECOND).await;
    host.simulate_scenario(SimulateScenario::FullReconnect)
        .await
        .unwrap();
    sleep(4 * SECOND).await;
    let files = Files {
        manifest: handle.stop().await.unwrap(),
        dir,
    };

    assert_eq!(files.manifest.participants.len(), 1);
    let (track, samples) = files.of("host");
    assert!(hears(&samples, 440.0, 1.0..2.9));
    assert!(hears(&samples, 440.0, 5.0..6.9));
    assert_eq!(track.gaps.len(), 1, "{:?}", track.gaps);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn when_the_room_is_closed_the_recording_ends_with_finished_files() {
    let stage = Stage::new("closed");
    let host = stage.join("host").await;
    let host_microphone = microphone(440.0);
    host_microphone
        .publish(&host, TrackSource::Microphone)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let mut handle = start(&stage, &dir).await;
    sleep(3 * SECOND).await;
    stage.close_room().await;
    tokio::time::timeout(5 * SECOND, handle.ended())
        .await
        .unwrap();
    let files = Files {
        manifest: handle.stop().await.unwrap(),
        dir,
    };
    let (_, samples) = files.of("host");
    assert!(hears(&samples, 440.0, 1.0..2.7));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_token_that_is_not_valid_is_an_error() {
    let stage = Stage::new("token");
    let dir = tempfile::tempdir().unwrap();
    let result = clowdermeet_recorder::start(RecorderConfig {
        livekit_url: stage.url.clone(),
        livekit_token: clowdermeet_protocol::LivekitToken("nonsense".into()),
        recording_id: RecordingId("rec".into()),
        room_id: RoomId(stage.room.clone()),
        output_dir: dir.path().into(),
    })
    .await;
    assert!(
        matches!(result, Err(clowdermeet_recorder::RecorderError::Join(_))),
        "{result:?}"
    );
}
