//! Measures how well the files of a recording are aligned with each other and with real time.
//!
//!     scripts/with-stack.sh cargo run -p clowdermeet-recorder --example alignment -- [minutes] [folder to keep the files in]
//!
//! Five synthetic participants hear the same click once a second at the same moment. Afterwards the
//! clicks are looked up in the recorded files.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use clowdermeet_protocol::{RecordingId, RecordingManifest, RoomId};
use clowdermeet_recorder::RecorderConfig;
use livekit::SimulateScenario;
use livekit::prelude::TrackSource;

#[path = "../tests/support/mod.rs"]
mod support;
use support::{Flaws, Microphone, SAMPLE_RATE, Stage, read_wav};

const CLICK_SECONDS: f64 = 0.01;
/// A click is looked for this far around the moment it was made.
const SEARCH_SECONDS: f64 = 0.45;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let minutes: f64 = args.next().map_or(Ok(1.0), |arg| arg.parse())?;
    let temporary = tempfile::tempdir()?;
    let dir = args.next().map_or(temporary.path().into(), PathBuf::from);

    let (manifest, zero) = tokio::runtime::Runtime::new()?.block_on(perform(minutes, &dir))?;
    report(&manifest, &dir, zero)
}

/// Returns the manifest and the unix time of second 0 of the participants' clock.
async fn perform(minutes: f64, dir: &Path) -> Result<(RecordingManifest, f64)> {
    let stage = Stage::new("alignment");
    let zero = Instant::now();
    let zero_unix = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
    let enter = async |name: &str, flaws| {
        let room = stage.join(name).await;
        let microphone = Microphone::new(zero, flaws, |t| click(t.rem_euclid(1.0)));
        microphone.publish(&room, TrackSource::Microphone).await;
        (room, microphone)
    };

    let _reference = enter("reference", Flaws::default()).await;
    let fast_clock = Flaws {
        clock_ppm: 200.0,
        ..Default::default()
    };
    let _fast_clock = enter("fast clock", fast_clock).await;
    let jitter = Flaws {
        jitter: Duration::from_millis(60),
        ..Default::default()
    };
    let _jitter = enter("network jitter", jitter).await;
    let (reconnecting, _microphone) = enter("reconnecting", Flaws::default()).await;

    let handle = clowdermeet_recorder::start(RecorderConfig {
        livekit_url: stage.url.clone(),
        livekit_token: stage.recorder_token(),
        recording_id: RecordingId("alignment".into()),
        room_id: RoomId(stage.room.clone()),
        output_dir: dir.into(),
    })
    .await?;

    // One step is a tenth of the recording. Somebody joins after the first, and somebody loses the
    // connection completely after the third and the sixth.
    let step = Duration::from_secs_f64(minutes * 6.0);
    let mut late = None;
    for n in 0..10 {
        match n {
            1 => late = Some(enter("late", Flaws::default()).await),
            3 | 6 => {
                reconnecting
                    .simulate_scenario(SimulateScenario::FullReconnect)
                    .await?
            }
            _ => {}
        }
        println!("step {n}: this process uses {} MB", resident_megabytes()?);
        tokio::time::sleep(step).await;
    }
    let manifest = handle.stop().await?;
    drop(late);
    Ok((manifest, zero_unix))
}

fn resident_megabytes() -> Result<u64> {
    let pid = std::process::id().to_string();
    let ps = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()?;
    Ok(String::from_utf8(ps.stdout)?.trim().parse::<u64>()? / 1024)
}

/// A sweep from 500 to 6000 Hz, whose position a correlation finds to the sample.
fn click(t: f64) -> f64 {
    if t >= CLICK_SECONDS {
        return 0.0;
    }
    let part = t / CLICK_SECONDS;
    let phase = 500.0 * t + 5500.0 * t * part / 2.0;
    0.5 * (std::f64::consts::PI * part).sin().powi(2) * (std::f64::consts::TAU * phase).sin()
}

fn report(manifest: &RecordingManifest, dir: &Path, zero_unix: f64) -> Result<()> {
    // Second 0 of the participants' clock, counted from sample 0.
    let zero = zero_unix - manifest.started_at.0 as f64 / 1000.0;
    let seconds = manifest.duration_samples as f64 / f64::from(SAMPLE_RATE);
    let clicks: Vec<f64> = (0..)
        .map(|n| n as f64 + zero)
        .skip_while(|t| *t < SEARCH_SECONDS)
        .take_while(|t| *t < seconds - SEARCH_SECONDS - CLICK_SECONDS)
        .collect();

    // For each participant and click: how many ms after it was made the click is in the file.
    let mut delays = Vec::new();
    for track in &manifest.participants {
        let samples = read_wav(&dir.join(&track.file));
        let found: Vec<_> = clicks.iter().map(|t| delay(&samples, *t)).collect();
        println!(
            "{:15} {} begins at {:7.2} s, {} gaps: {:?}",
            track.display_name,
            track.file,
            track.offset_samples as f64 / f64::from(SAMPLE_RATE),
            track.gaps.len(),
            track
                .gaps
                .iter()
                .map(|gap| (gap.start_sample / 48, gap.length_samples / 48))
                .collect::<Vec<_>>(),
        );
        delays.push((&track.display_name, found));
    }

    println!(
        "\n{:.0} s, {} clicks. Delay of the file against real time, in ms:",
        seconds,
        clicks.len()
    );
    for (name, found) in &delays {
        println!("{name:15} {}", summary(found));
    }

    let (_, reference) = delays
        .iter()
        .find(|(name, _)| *name == "reference")
        .context("no reference")?;
    println!("\nOffset against the file of 'reference', in ms:");
    for (name, found) in &delays {
        let offsets: Vec<_> = found
            .iter()
            .zip(reference)
            .map(|(a, b)| Some((*a)? - (*b)?))
            .collect();
        println!("{name:15} {}", summary(&offsets));
        let minutes: Vec<_> = offsets
            .chunks(60)
            .map(|minute| match sorted(minute)[..] {
                [] => "-".into(),
                ref found => format!("{:.1}", found[found.len() / 2]),
            })
            .collect();
        println!("{:15} median of each minute: {}", "", minutes.join(" "));
    }
    Ok(())
}

fn sorted(values: &[Option<f64>]) -> Vec<f64> {
    let mut found: Vec<f64> = values.iter().flatten().copied().collect();
    found.sort_by(f64::total_cmp);
    found
}

fn summary(values: &[Option<f64>]) -> String {
    let found = sorted(values);
    if found.is_empty() {
        return "no click found".into();
    }
    let at = |part: f64| found[((found.len() - 1) as f64 * part) as usize];
    format!(
        "min {:6.1}  5% {:6.1}  median {:6.1}  95% {:6.1}  max {:6.1}  ({} of {} clicks found)",
        at(0.0),
        at(0.05),
        at(0.5),
        at(0.95),
        at(1.0),
        found.len(),
        values.len()
    )
}

/// Finds the click made at second `t` and returns how many ms later it is in the file.
fn delay(samples: &[i16], t: f64) -> Option<f64> {
    let rate = f64::from(SAMPLE_RATE);
    let template: Vec<f64> = (0..(CLICK_SECONDS * rate) as usize)
        .map(|n| click(n as f64 / rate))
        .collect();
    let made_at = t * rate;
    let reach = SEARCH_SECONDS * rate;
    let from = (made_at - reach) as usize;
    let window = &samples[from..(made_at + reach) as usize];

    // The click is by far the loudest sound. Compare the exact shape only around it.
    let loudest = (0..window.len()).max_by_key(|n| window[*n].unsigned_abs())?;
    let nearby = loudest.saturating_sub(2 * template.len())..loudest + template.len();
    let energy = |values: &mut dyn Iterator<Item = f64>| values.map(|v| v * v).sum::<f64>();
    let template_energy = energy(&mut template.iter().copied());
    let (likeness, position) = nearby
        .filter_map(|n| {
            let part = window.get(n..n + template.len())?;
            let product: f64 = part
                .iter()
                .zip(&template)
                .map(|(a, b)| f64::from(*a) * b)
                .sum();
            let energy = energy(&mut part.iter().map(|v| f64::from(*v))).max(1.0);
            Some((product / (energy * template_energy).sqrt(), n))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    let clearly_a_click = window[loudest].unsigned_abs() > 3_000 && likeness > 0.6;
    clearly_a_click.then(|| ((from + position) as f64 - made_at) / rate * 1000.0)
}
