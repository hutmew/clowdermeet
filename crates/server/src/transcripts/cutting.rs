//! Where somebody speaks, and how that is packed for the speech service.
//!
//! The recorder writes one file for each person, with exact silence while they are muted or away. What is left of it are
//! pieces. Up to five minutes of them, with short pauses between, are a parcel, and one parcel is one request. The words
//! come back with their times in the parcel, and `place` gives them their times in the recording.
//!
//! No model decides what speech is, only how loud it is. Whatever is in doubt is sent: a piece too much costs next to
//! nothing, and a piece too little is a sentence that is missing and that nobody notices.

use std::fmt;
use std::io;
use std::iter::zip;
use std::ops::Range;
use std::sync::LazyLock;

use axum::body::Bytes;
use clowdermeet_recorder::AudioFile;
use serde::{Deserialize, Serialize};

use super::speech::{Sound, Word};

/// The files of the recorder have 48 samples for each millisecond, and a `Sound` has 16.
const RECORDED: u64 = 48;
const SENT: u64 = 16;
/// The silence between two pieces of a parcel.
const PAUSE_MS: u64 = 600;
const LONGEST_PARCEL_MS: u64 = 5 * 60_000;

/// The loudness is measured in frames of this length.
const FRAME_MS: u64 = 20;
const FRAME: u64 = FRAME_MS * RECORDED;

const fn frames(ms: u64) -> usize {
    (ms / FRAME_MS) as usize
}

/// The quiet of the room is found anew for each of these stretches, from so much before it and after it.
const QUIET_STRETCH: usize = frames(5_000);
const AROUND: usize = frames(30_000);
/// How far speech is above the quiet of the room, in dB. The line between the two is never drawn outside of these
/// limits, which are dB below full scale: nobody speaks more softly than the first, and whatever is louder than the
/// second counts, also if it never stops.
const ABOVE_QUIET: f32 = 9.;
const LINE: (f32, f32) = (-58., -38.);
/// What is so far below the voice of a person is somebody else, heard through their microphone.
const BELOW_VOICE: f32 = 30.;
/// What is added to speech, because words begin and end softly.
const BEFORE: usize = frames(300);
const AFTER: usize = frames(400);
/// Two stretches that are closer than this are one piece.
const APART: usize = frames(800);

/// A stretch of one person's file in which they speak, in samples of the recording. In the database it is
/// `[first, end]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "(u64, u64)", into = "(u64, u64)")]
pub struct Piece {
    pub first: u64,
    /// The first sample after it.
    pub end: u64,
}

impl From<(u64, u64)> for Piece {
    fn from((first, end): (u64, u64)) -> Self {
        Self { first, end }
    }
}

impl From<Piece> for (u64, u64) {
    fn from(piece: Piece) -> Self {
        (piece.first, piece.end)
    }
}

impl Piece {
    fn length(self) -> u64 {
        self.end.saturating_sub(self.first)
    }

    /// How many samples of a `Sound` it becomes.
    fn sent(self) -> u64 {
        self.length().div_ceil(RECORDED / SENT)
    }
}

/// What becomes one request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parcel {
    /// In their order.
    pub pieces: Vec<Piece>,
    /// How long the sound of it is, with the pauses.
    pub length_ms: u32,
}

/// A word with its place in the recording.
#[derive(Clone, PartialEq, Eq)]
pub struct Placed {
    pub text: String,
    /// Milliseconds since the recording began.
    pub start_ms: u64,
    pub end_ms: u64,
}

/// What was said stays out of every log.
impl fmt::Debug for Placed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Placed({} to {} ms)", self.start_ms, self.end_ms)
    }
}

/// Finds everything that this person has said. Reads the whole file, so it does not belong on a thread that answers
/// requests.
pub fn plan(file: &AudioFile) -> io::Result<Vec<Parcel>> {
    let samples = file.samples()?;
    let whole = Piece {
        first: 0,
        end: samples,
    };
    let mut levels = Vec::with_capacity(samples.div_ceil(FRAME) as usize);
    convert(file, whole, |sound| {
        levels.extend(sound.chunks((FRAME_MS * SENT) as usize).map(level));
    })?;
    Ok(pack(&find(&levels, samples), &levels))
}

/// The sound of a parcel with these pieces, as the services get it. An error if the file has become shorter.
pub fn sound_of(file: &AudioFile, pieces: &[Piece]) -> io::Result<Sound> {
    let mut sound = Vec::new();
    for (number, piece) in pieces.iter().enumerate() {
        if number > 0 {
            sound.resize(sound.len() + (PAUSE_MS * SENT * 2) as usize, 0);
        }
        convert(file, *piece, |samples| {
            sound.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        })?;
    }
    Ok(Sound(Bytes::from(sound)))
}

/// Gives the words of a parcel with these pieces their place in the recording. A word belongs to the piece in which its
/// middle lies, or to the nearest one if it lies in a pause, and it never reaches out of that piece.
pub fn place(words: Vec<Word>, pieces: &[Piece]) -> Vec<Placed> {
    // Where each piece begins in the parcel. Everything here is counted in samples of the recording.
    let begins = pieces.iter().scan(0, |next, piece| {
        let begin = *next;
        *next += piece.sent() * (RECORDED / SENT) + PAUSE_MS * RECORDED;
        Some((begin, *piece))
    });
    let begins: Vec<(u64, Piece)> = begins.collect();

    let placed = words.into_iter().filter_map(|word| {
        let start = u64::from(word.start_ms) * RECORDED;
        let end = u64::from(word.end_ms.max(word.start_ms)) * RECORDED;
        let middle = (start + end) / 2;
        let distance = |(begin, piece): &&(u64, Piece)| {
            begin.saturating_sub(middle) + middle.saturating_sub(begin + piece.length())
        };
        let (begin, piece) = *begins.iter().min_by_key(distance)?;
        let there = |at: u64| (piece.first + at.saturating_sub(begin)).min(piece.end) / RECORDED;
        Some(Placed {
            text: word.text,
            start_ms: there(start),
            end_ms: there(end),
        })
    });
    placed.collect()
}

/// In dB below full scale. Exact zeros are below everything.
fn level(sound: &[i16]) -> f32 {
    let squares = sound.iter().map(|sample| f32::from(*sample).powi(2));
    let power = squares.sum::<f32>() / sound.len() as f32;
    10. * (power / 32_768_f32.powi(2)).log10()
}

/// The value that so many percent of them are below.
fn percentile(levels: &mut [f32], percent: usize) -> Option<f32> {
    let at = levels.len() * percent / 100;
    let (_, value, _) =
        (at < levels.len()).then(|| levels.select_nth_unstable_by(at, f32::total_cmp))?;
    Some(*value)
}

/// The stretches in which somebody speaks, from the loudness of all frames.
fn find(levels: &[f32], samples: u64) -> Vec<Piece> {
    // A tenth of the minute around is quieter than this. Exact zeros count in it. Without them the quiet around somebody
    // who is muted whenever they do not speak would be their own voice, and their soft answers would be lost.
    let quiet = (0..levels.len()).step_by(QUIET_STRETCH).map(|first| {
        let end = levels.len().min(first + QUIET_STRETCH + AROUND);
        let around = &levels[first.saturating_sub(AROUND)..end];
        percentile(&mut around.to_vec(), 10).unwrap_or(f32::NEG_INFINITY)
    });
    let quiet: Vec<f32> = quiet.collect();
    let above_quiet = |frame: usize| quiet[frame / QUIET_STRETCH] + ABOVE_QUIET;

    let (lowest, highest) = LINE;
    let is_heard = |frame: &usize| levels[*frame] > above_quiet(*frame).max(lowest);
    let heard = (0..levels.len()).filter(is_heard);
    let mut heard: Vec<f32> = heard.map(|frame| levels[frame]).collect();
    // How loud this person is when they are loud.
    let voice = percentile(&mut heard, 95).unwrap_or(f32::NEG_INFINITY);

    let is_loud = |frame: usize| {
        let line = above_quiet(frame).clamp(lowest, highest);
        levels[frame] > line && levels[frame] > voice - BELOW_VOICE
    };
    // A click is loud too, but not for long.
    let is_speech = |frame: &usize| {
        let around = frame.saturating_sub(2)..levels.len().min(frame + 3);
        around.filter(|frame| is_loud(*frame)).count() >= 3
    };

    let mut stretches: Vec<Range<usize>> = Vec::new();
    for frame in (0..levels.len()).filter(is_speech) {
        let first = frame.saturating_sub(BEFORE);
        let end = levels.len().min(frame + 1 + AFTER);
        match stretches.last_mut() {
            Some(last) if first < last.end + APART => last.end = end,
            _ => stretches.push(first..end),
        }
    }
    let pieces = stretches.into_iter().map(|stretch| Piece {
        first: stretch.start as u64 * FRAME,
        end: samples.min(stretch.end as u64 * FRAME),
    });
    pieces.collect()
}

/// Puts the pieces into parcels, in their order. Only one that is longer than a parcel is cut.
fn pack(pieces: &[Piece], levels: &[f32]) -> Vec<Parcel> {
    let mut parcels: Vec<(u64, Vec<Piece>)> = Vec::new();
    for piece in pieces.iter().flat_map(|piece| cut(*piece, levels)) {
        match parcels.last_mut() {
            Some((length, pieces))
                if *length + PAUSE_MS * SENT + piece.sent() <= LONGEST_PARCEL_MS * SENT =>
            {
                *length += PAUSE_MS * SENT + piece.sent();
                pieces.push(piece);
            }
            _ => parcels.push((piece.sent(), vec![piece])),
        }
    }
    let parcels = parcels.into_iter().map(|(length, pieces)| Parcel {
        pieces,
        length_ms: length.div_ceil(SENT) as u32,
    });
    parcels.collect()
}

/// Cuts what does not fit into one parcel, at the quietest moment of the last 20 seconds that do.
fn cut(piece: Piece, levels: &[f32]) -> Vec<Piece> {
    let mut parts = Vec::new();
    let mut rest = piece;
    while rest.length() > LONGEST_PARCEL_MS * RECORDED {
        let latest = rest.first + LONGEST_PARCEL_MS * RECORDED;
        // A piece ends with silence. What is left after the last cut has to have more than that in it.
        let latest = latest.min(rest.end - 1_000 * RECORDED);
        let last = (latest / FRAME) as usize;
        let quietest = (last - frames(20_000)..last)
            .min_by(|one, other| levels[*one].total_cmp(&levels[*other]))
            .expect("20 seconds have frames");
        let middle = quietest as u64 * FRAME + FRAME / 2;
        parts.push(Piece {
            first: rest.first,
            end: middle,
        });
        rest.first = middle;
    }
    parts.push(rest);
    parts
}

/// A low-pass for the way from 48 to 16 kHz. It leaves speech up to 5 kHz as it is. What is above 8 kHz would turn into
/// other sounds, and of that nothing is left that anybody could hear.
static TAPS: LazyLock<[f32; TAP_COUNT]> = LazyLock::new(|| {
    use std::f64::consts::{PI, TAU};
    let cutoff = 7_200. / 48_000.;
    let taps: [f64; TAP_COUNT] = std::array::from_fn(|number| {
        let from_middle = number as f64 - REACH as f64;
        let wave = if from_middle == 0. {
            2. * cutoff
        } else {
            (TAU * cutoff * from_middle).sin() / (PI * from_middle)
        };
        // The window of Blackman.
        let turn = TAU * number as f64 / (TAP_COUNT - 1) as f64;
        wave * (0.42 - 0.5 * turn.cos() + 0.08 * (2. * turn).cos())
    });
    let sum: f64 = taps.iter().sum();
    taps.map(|tap| (tap / sum) as f32)
});
const TAP_COUNT: usize = 73;
/// How many samples the filter needs on each side of a sample.
const REACH: u64 = TAP_COUNT as u64 / 2;

/// Gives the sound of a piece with 16 samples for each millisecond, some seconds at a time. So no recording is ever in
/// memory as a whole. All but the last time there are whole frames.
fn convert(file: &AudioFile, piece: Piece, mut give: impl FnMut(&[i16])) -> io::Result<()> {
    const BLOCK: u64 = 500 * FRAME;
    for first in (piece.first..piece.end).step_by(BLOCK as usize) {
        let end = piece.end.min(first + BLOCK);
        // The sound around it is needed too. Before the file and behind it there is silence.
        let before = first.min(REACH);
        let count = before + (end - first) + REACH;
        let samples = file.read(first - before, count as usize)?;
        if (samples.len() as u64) < before + (end - first) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if samples.iter().all(|sample| *sample == 0) {
            give(&vec![0; Piece { first, end }.sent() as usize]);
            continue;
        }
        let mut sound = vec![0.; (REACH - before) as usize];
        sound.extend(samples.into_iter().map(f32::from));
        sound.resize((REACH + (end - first) + REACH) as usize, 0.);
        let every_third = sound.windows(TAP_COUNT).step_by((RECORDED / SENT) as usize);
        let taps = &*TAPS;
        let low: Vec<i16> = every_third.map(|around| weigh(around, taps)).collect();
        give(&low);
    }
    Ok(())
}

/// One sample out of those around it.
fn weigh(sound: &[f32], taps: &[f32; TAP_COUNT]) -> i16 {
    // Eight sums side by side, because a processor can add eight pairs at once.
    let (sounds, last_sound) = sound.as_chunks::<8>();
    let (weights, last_weight) = taps.as_chunks::<8>();
    let mut sums = [0.; 8];
    for (sound, weight) in zip(sounds, weights) {
        for lane in 0..8 {
            sums[lane] += sound[lane] * weight[lane];
        }
    }
    let rest: f32 = zip(last_sound, last_weight).map(|(s, w)| s * w).sum();
    (sums.iter().sum::<f32>() + rest).round() as i16
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;
    use std::time::{Duration, Instant};

    use super::*;

    const SECOND: usize = 1_000 * RECORDED as usize;

    /// What the recorder would have written.
    fn recorded(samples: &[i16]) -> AudioFile {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let path = tempfile::NamedTempFile::new().unwrap();
        let mut file = hound::WavWriter::create(&path, spec).unwrap();
        for sample in samples {
            file.write_sample(*sample).unwrap();
        }
        file.finalize().unwrap();
        AudioFile::open(path.path()).unwrap()
    }

    fn piece(first_ms: u64, end_ms: u64) -> Piece {
        Piece {
            first: first_ms * RECORDED,
            end: end_ms * RECORDED,
        }
    }

    fn pieces_of(parcels: &[Parcel]) -> Vec<Piece> {
        let pieces = parcels.iter().flat_map(|parcel| &parcel.pieces);
        pieces.copied().collect()
    }

    fn samples_of(file: &AudioFile, pieces: &[Piece]) -> Vec<i16> {
        let Sound(bytes) = sound_of(file, pieces).unwrap();
        let (samples, rest) = bytes.as_chunks();
        assert!(rest.is_empty());
        let samples = samples.iter().map(|sample| i16::from_le_bytes(*sample));
        samples.collect()
    }

    struct Noise(u64);

    impl Noise {
        /// From -1 to 1.
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % 65_536) as f32 / 32_768. - 1.
        }

        fn at(level: f32) -> (Self, f32) {
            (Self(42), 10_f32.powf(level / 20.) * 3_f32.sqrt())
        }
    }

    fn tone(hertz: f32, level: f32, samples: usize) -> Vec<i16> {
        let loudest = 10_f32.powf(level / 20.) * 2_f32.sqrt() * 32_767.;
        // From the place within a second, because an f32 is not exact enough for hours.
        let sample = |n: usize| (TAU * hertz * (n % SECOND) as f32 / SECOND as f32).sin() * loudest;
        (0..samples).map(|n| sample(n) as i16).collect()
    }

    /// Talk without words. An even tone is no voice: its softest tenth is as loud as the rest of it. This has syllables of
    /// different lengths with overtones, with a soft beginning and end and a short gap behind them. Every fifth one is
    /// weaker, and sometimes there is a pause.
    fn say(syllables: usize, pitch: f32) -> Vec<f32> {
        let mut sound = Vec::new();
        for number in 0..syllables {
            let samples = 48 * (90 + (number * 37) % 80);
            let weight = if number % 5 == 3 { 0.25 } else { 1. };
            let hertz = pitch * (1. + 0.02 * ((number * 7) % 5) as f32);
            for n in 0..samples {
                let turn = TAU * hertz * n as f32 / SECOND as f32;
                let overtones = (1..=12).map(|k| (turn * k as f32).sin() / k as f32);
                let edge = (n.min(samples - n) as f32 / 960.).min(1.);
                sound.push(overtones.sum::<f32>() * edge * weight * 0.15);
            }
            let gap = match number % 11 {
                10 => 350,
                _ => 15 + (number * 13) % 40,
            };
            sound.resize(sound.len() + 48 * gap, 0.);
        }
        sound
    }

    /// How somebody is heard while they talk with somebody else.
    struct Place {
        name: &'static str,
        gain: f32,
        /// The quiet of the room in dB. None: it is exact zeros, because they are muted while they do not speak.
        room: Option<f32>,
        /// How much of the other one gets into their microphone.
        leak: f32,
    }

    const fn place_of(name: &'static str, gain: f32, room: Option<f32>, leak: f32) -> Place {
        Place {
            name,
            gain,
            room,
            leak,
        }
    }

    /// 28 dB below the voice. Then the words of the other one go along, and nothing is done about it.
    const LOUD_LEAK: f32 = 0.02;

    const PLACES: [Place; 8] = [
        place_of("a quiet room", 1., Some(-65.), 0.),
        place_of("a voice 18 dB softer", 0.12, Some(-62.), 0.),
        place_of("a loud fan", 0.5, Some(-45.), 0.),
        place_of("the other one 38 dB below", 0.5, Some(-60.), 0.006),
        place_of("the other one 28 dB below", 0.5, Some(-60.), LOUD_LEAK),
        place_of("muted between", 0.5, None, 0.),
        place_of("muted between, a softer voice", 0.12, None, 0.),
        place_of("muted between, the other one 38 dB below", 0.5, None, 0.006),
    ];

    struct Heard {
        spoken: Duration,
        lost: Duration,
        sent: Duration,
        /// How long finding and converting took.
        took: Duration,
        parcels: Vec<Parcel>,
    }

    /// Two people take turns, and this is the file of one of them. Their short answers are 20 dB softer than the rest.
    fn talk(place: &Place, minutes: usize) -> Heard {
        let voices = [210., 120.].map(|pitch| {
            let lines = [52, 2, 15, 2, 38, 6, 36, 6];
            lines.map(|syllables| say(syllables, pitch))
        });
        let samples = minutes * 60 * SECOND;
        let mut own = vec![0.; samples];
        let mut other = vec![0.; samples];
        let mut noise = Noise(42);
        let (mut at, mut turn) = (3 * SECOND, 0);
        while at + 15 * SECOND < samples {
            let line = &voices[turn % 2][(turn * 5 + turn / 7) % 8];
            let (into, gain) = match turn % 2 {
                0 if line.len() < SECOND => (&mut own, place.gain * 0.1),
                0 => (&mut own, place.gain),
                _ => (&mut other, place.leak),
            };
            for (into, sample) in into[at..].iter_mut().zip(line) {
                *into = sample * gain;
            }
            at += line.len() + SECOND / 5 + (noise.next().abs() * 90_000.) as usize;
            turn += 1;
        }

        let spoken = own.iter().filter(|sample| **sample != 0.);
        let (squares, count) = spoken.fold((0., 0.), |(squares, count), sample| {
            (squares + f64::from(*sample).powi(2), count + 1.)
        });
        // What of the voice stands out from the room, and is not the last bit of a word that dies away.
        let least = (10. * (squares / count).log10() as f32 - 45.)
            .max(place.room.map_or(-90., |room| room + 6.));
        let is_spoken = own.chunks(FRAME as usize).map(|frame| {
            let frame: Vec<i16> = frame
                .iter()
                .map(|sample| (sample * 32_767.) as i16)
                .collect();
            level(&frame) > least
        });
        let is_spoken: Vec<bool> = is_spoken.collect();

        let (mut noise, loudest) = Noise::at(place.room.unwrap_or(-200.));
        let sound = zip(own, other)
            .map(|(own, other)| ((own + other + noise.next() * loudest) * 32_767.) as i16);
        let file = recorded(&sound.collect::<Vec<_>>());

        let began = Instant::now();
        let parcels = plan(&file).unwrap();
        for parcel in &parcels {
            let Sound(bytes) = sound_of(&file, &parcel.pieces).unwrap();
            // What is counted against the limit of the day is what is sent.
            assert_eq!(bytes.len() as u64, u64::from(parcel.length_ms) * SENT * 2);
        }
        let took = began.elapsed();

        let mut is_sent = vec![false; is_spoken.len()];
        for piece in pieces_of(&parcels) {
            is_sent[(piece.first / FRAME) as usize..piece.end.div_ceil(FRAME) as usize].fill(true);
        }
        let lost = zip(&is_spoken, &is_sent).filter(|(spoken, sent)| **spoken && !**sent);
        let frames = |count| Duration::from_millis(count as u64 * FRAME_MS);
        let sent = parcels.iter().map(|parcel| u64::from(parcel.length_ms));
        Heard {
            spoken: frames(is_spoken.iter().filter(|spoken| **spoken).count()),
            lost: frames(lost.count()),
            sent: Duration::from_millis(sent.sum()),
            took,
            parcels,
        }
    }

    fn is_in_order(parcels: &[Parcel]) -> bool {
        let pieces = pieces_of(parcels);
        let is_whole = pieces.iter().all(|piece| piece.first < piece.end);
        is_whole && pieces.is_sorted_by(|one, next| one.end <= next.first)
    }

    fn nothing_is_lost(place: &Place, minutes: usize) -> Heard {
        let heard = talk(place, minutes);
        let Place { name, leak, .. } = place;
        let length = Duration::from_secs(60 * minutes as u64);
        println!(
            "{name}: {:.0?} spoken, {:.2?} lost, {:.0?} of {length:?} sent in {} parcels with {} pieces, in {:.2?}",
            heard.spoken,
            heard.lost,
            heard.sent,
            heard.parcels.len(),
            pieces_of(&heard.parcels).len(),
            heard.took,
        );
        assert!(heard.spoken > length / 5, "{name}: nobody has spoken");
        assert_eq!(heard.lost, Duration::ZERO, "{name}");
        assert!(is_in_order(&heard.parcels), "{name}");
        if *leak < LOUD_LEAK {
            assert!(heard.sent < length * 11 / 20, "{name}: too much is sent");
        }
        heard
    }

    #[test]
    fn of_a_talk_nothing_is_lost_and_silence_is_not_sent() {
        std::thread::scope(|scope| {
            for place in &PLACES {
                scope.spawn(|| nothing_is_lost(place, 3));
            }
        });
    }

    #[test]
    #[ignore = "an hour for each voice, for a release build with nothing beside it"]
    fn an_hour_is_cut_in_less_than_three_seconds() {
        for place in &PLACES {
            let heard = nothing_is_lost(place, 60);
            assert!(heard.took < Duration::from_secs(3), "{:?}", heard.took);
        }
    }

    /// Frames of 20 ms in these levels, for so many milliseconds each.
    fn levels(stretches: &[(f32, u64)]) -> Vec<f32> {
        let frames = stretches
            .iter()
            .map(|(level, ms)| vec![*level; frames(*ms)]);
        frames.collect::<Vec<_>>().concat()
    }

    fn found(stretches: &[(f32, u64)]) -> Vec<Piece> {
        let levels = levels(stretches);
        find(&levels, levels.len() as u64 * FRAME)
    }

    const ROOM: f32 = -70.;

    #[test]
    fn a_click_is_not_speech() {
        for click in [20, 40] {
            assert_eq!(found(&[(ROOM, 5_000), (-10., click), (ROOM, 5_000)]), []);
        }
        // With what is added before and after.
        assert_eq!(
            found(&[(ROOM, 5_000), (-20., 60), (ROOM, 5_000)]),
            [piece(4_700, 5_460)]
        );
        // Three of five are enough.
        assert_eq!(
            found(&[
                (ROOM, 5_000),
                (-20., 40),
                (ROOM, 20),
                (-20., 40),
                (ROOM, 5_000)
            ]),
            [piece(4_720, 5_480)]
        );
    }

    #[test]
    fn a_short_pause_does_not_end_a_piece() {
        let with_pause = |ms| {
            found(&[
                (ROOM, 5_000),
                (-20., 1_000),
                (ROOM, ms),
                (-20., 1_000),
                (ROOM, 5_000),
            ])
        };
        // 700 ms of it belong to the two words.
        assert_eq!(with_pause(1_480), [piece(4_700, 8_880)]);
        assert_eq!(
            with_pause(1_500),
            [piece(4_700, 6_400), piece(7_200, 8_900)]
        );
    }

    #[test]
    fn what_is_far_below_the_voice_is_somebody_else() {
        let with_other =
            |level| found(&[(-20., 4_000), (ROOM, 3_000), (level, 2_000), (ROOM, 3_000)]);
        assert_eq!(with_other(-49.), [piece(0, 4_400), piece(6_700, 9_400)]);
        assert_eq!(with_other(-51.), [piece(0, 4_400)]);
    }

    #[test]
    fn the_line_follows_the_quiet_of_the_room() {
        let talk = |room, voice| {
            let minute = [(room, 10_000), (voice, 5_000)].repeat(4);
            found(&minute).len()
        };
        // Beside a fan at -50 dB something at -42 dB is the fan, and at -40 dB it is not.
        assert_eq!((talk(-50., -42.), talk(-50., -40.)), (0, 4));
        // In a room without any sound nobody whispers at -59 dB.
        assert_eq!((talk(-90., -59.), talk(-90., -57.)), (0, 4));
        // Whatever is louder than -38 dB is sent, also if it never stops.
        assert_eq!((talk(-37., -37.), talk(-39., -39.)), (1, 0));
    }

    /// Somebody has the fan on for the first half of the recording.
    #[test]
    fn the_quiet_of_the_room_is_that_of_the_minute_around() {
        let talk = |room| [(room, 10_000), (-45., 5_000)].repeat(8);
        assert_eq!(found(&talk(ROOM)).len(), 8);
        assert_eq!(found(&talk(-50.)).len(), 0);
        let both = [talk(-50.), talk(ROOM)].concat();
        let pieces = found(&both);
        assert_eq!(pieces.last(), Some(&piece(234_700, 240_000)));
        // Half a minute before the fan stops, its noise counts already.
        assert_eq!(pieces[0].first, 94_700 * RECORDED, "{pieces:?}");
    }

    #[test]
    fn of_silence_nothing_is_sent() {
        for samples in [0, 1, 959, 960, 961, 3 * SECOND] {
            assert_eq!(plan(&recorded(&vec![0; samples])).unwrap(), []);
        }
        // The noise of a room in which nobody speaks.
        let (mut noise, loudest) = Noise::at(-50.);
        let room = (0..20 * SECOND).map(|_| (noise.next() * loudest * 32_767.) as i16);
        assert_eq!(plan(&recorded(&room.collect::<Vec<_>>())).unwrap(), []);
    }

    #[test]
    fn whoever_never_stops_is_sent_from_the_first_sample_to_the_last() {
        // 7 samples are neither a frame nor a sample of 16 kHz.
        let samples = 20 * SECOND + 7;
        let file = recorded(&tone(440., -20., samples));
        let all = Piece {
            first: 0,
            end: samples as u64,
        };
        let parcel = Parcel {
            pieces: vec![all],
            length_ms: 20_001,
        };
        assert_eq!(plan(&file).unwrap(), [parcel]);
        assert_eq!(samples_of(&file, &[all]).len(), 20 * 16_000 + 3);
    }

    #[test]
    fn a_fifth_of_a_second_is_enough_to_be_heard() {
        let mut samples = vec![0; 10 * SECOND];
        samples[4 * SECOND..][..SECOND / 5].copy_from_slice(&tone(300., -30., SECOND / 5));
        let parcels = plan(&recorded(&samples)).unwrap();
        assert_eq!(pieces_of(&parcels), [piece(3_700, 4_600)]);
        assert_eq!(parcels[0].length_ms, 900);
    }

    #[test]
    fn pieces_fill_a_parcel_up_to_five_minutes() {
        // 28 pieces of 10 seconds and the pauses between them are 296.2 seconds.
        let pieces: Vec<Piece> = (0..60)
            .map(|n| piece(n * 12_000, n * 12_000 + 10_000))
            .collect();
        let parcels = pack(&pieces, &[]);
        let counts: Vec<_> = parcels.iter().map(|parcel| parcel.pieces.len()).collect();
        let lengths: Vec<_> = parcels.iter().map(|parcel| parcel.length_ms).collect();
        assert_eq!(counts, [28, 28, 4]);
        assert_eq!(lengths, [296_200, 296_200, 41_800]);
        assert_eq!(pieces_of(&parcels), pieces);
        // To the last millisecond.
        let two = |ms: u64| pack(&[piece(0, 200_000), piece(300_000, 300_000 + ms)], &[]).len();
        assert_eq!((two(99_400), two(99_401)), (1, 2));
    }

    #[test]
    fn a_piece_of_twelve_minutes_is_cut_where_it_is_quietest() {
        // The quietest moment of all is too early, and one that is nearly as quiet is just early enough.
        let levels = levels(&[
            (-20., 250_000),
            (-60., 20),
            (-20., 45_000),
            (-50., 20),
            (-20., 289_000),
            (-50., 20),
            (-20., 135_940),
        ]);
        let whole = piece(0, 720_000);
        assert_eq!(find(&levels, whole.end), [whole]);
        let parcels = pack(&[whole], &levels);
        assert_eq!(
            pieces_of(&parcels),
            [
                piece(0, 295_030),
                piece(295_030, 584_050),
                piece(584_050, 720_000)
            ]
        );
        assert_eq!(parcels.len(), 3);
        // Exactly five minutes are not cut.
        assert_eq!(cut(piece(0, 300_000), &levels).len(), 1);
    }

    /// Otherwise a request could have nothing in it but the silence behind the last word, and a service may refuse that.
    #[test]
    fn what_is_left_after_a_cut_has_speech_in_it() {
        let levels = levels(&[(-20., 299_900), (ROOM, 400)]);
        let parts = cut(piece(0, 300_300), &levels);
        assert_eq!(parts.len(), 2);
        assert!(parts[1].length() >= 1_000 * RECORDED, "{parts:?}");
    }

    /// Short tones at places that nobody has told `place`. They are looked for in what the service would hear.
    #[test]
    fn every_word_comes_back_to_where_it_was_said() {
        let mut noise = Noise(7);
        let mut spoken = Vec::new();
        let mut at = 100;
        while at < 170_000 {
            spoken.push((at, at + 150));
            at += 400 + (noise.next().abs().powi(3) * 9_000.) as u64;
        }
        let mut samples = vec![0; 175 * SECOND];
        for (start, end) in &spoken {
            let word = tone(500., -15., ((end - start) * RECORDED) as usize);
            samples[(start * RECORDED) as usize..][..word.len()].copy_from_slice(&word);
        }
        let file = recorded(&samples);
        let parcels = plan(&file).unwrap();
        let [Parcel { pieces, .. }] = &parcels[..] else {
            panic!("one parcel is enough: {parcels:?}");
        };
        assert!(pieces.len() > 20, "there are only {}", pieces.len());

        let mut words: Vec<Word> = Vec::new();
        for (n, sample) in samples_of(&file, pieces).iter().enumerate() {
            let ms = (n / 16) as u32;
            match words.last_mut() {
                _ if sample.abs() < 1_000 => {}
                Some(word) if ms < word.end_ms + 100 => word.end_ms = ms,
                _ => words.push(Word {
                    text: words.len().to_string(),
                    start_ms: ms,
                    end_ms: ms,
                }),
            }
        }
        let placed = place(words, pieces);
        assert_eq!(placed.len(), spoken.len());
        for (number, (word, (start, end))) in zip(placed, spoken).enumerate() {
            assert_eq!(word.text, number.to_string());
            assert!(word.start_ms.abs_diff(start) <= 1, "{word:?} at {start}");
            assert!(word.end_ms.abs_diff(end) <= 1, "{word:?} until {end}");
        }
    }

    #[test]
    fn a_word_stays_in_its_piece() {
        // In the parcel they are from 0 to 1000, from 1600 to 2600 and from 3200 to 3700.
        let pieces = [
            piece(5_000, 6_000),
            piece(9_000, 10_000),
            piece(20_000, 20_500),
        ];
        let at = |start_ms, end_ms| {
            let word = Word {
                text: "あ".into(),
                start_ms,
                end_ms,
            };
            let placed = place(vec![word], &pieces);
            (placed[0].start_ms, placed[0].end_ms)
        };
        assert_eq!(at(0, 400), (5_000, 5_400));
        assert_eq!(at(1_600, 2_600), (9_000, 10_000));
        // Its middle says where it belongs, and there it is held.
        assert_eq!(at(700, 1_200), (5_700, 6_000));
        assert_eq!(at(1_200, 2_100), (9_000, 9_500));
        // In a pause, with the nearer piece.
        assert_eq!(at(1_100, 1_200), (6_000, 6_000));
        assert_eq!(at(1_400, 1_500), (9_000, 9_000));
        // Before its beginning, and behind the end of everything.
        assert_eq!(at(1_900, 200), (9_300, 9_300));
        assert_eq!(at(9_000, u32::MAX), (20_500, 20_500));
        assert_eq!(place(Vec::new(), &pieces), []);
    }

    #[test]
    fn what_is_too_high_for_the_service_is_taken_out() {
        let change = |hertz| {
            let recording = tone(hertz, -10., SECOND);
            let sent = samples_of(&recorded(&recording), &[piece(0, 1_000)]);
            // Without the ends, where the tone begins and stops at once.
            level(&sent[1_000..15_000]) - level(&recording)
        };
        for hertz in [100., 1_000., 5_000.] {
            assert!(change(hertz).abs() < 0.1, "{hertz}: {}", change(hertz));
        }
        for hertz in [10_000., 11_000., 15_000., 20_000.] {
            assert!(change(hertz) < -55., "{hertz}: {}", change(hertz));
        }
    }

    #[test]
    fn a_piece_sounds_as_it_does_in_the_whole_recording() {
        let sound: Vec<f32> = say(200, 150.);
        let sound: Vec<i16> = sound.iter().map(|s| (s * 32_767.) as i16).collect();
        let file = recorded(&sound);
        let samples = file.samples().unwrap();
        let whole = Piece {
            first: 0,
            end: samples,
        };
        let whole = samples_of(&file, &[whole]);
        assert!(samples > 25_000 * RECORDED);
        // It is read in other stretches.
        for (first, end) in [(3_330, 24_440), (10, 20), (20_000, 25_000)] {
            let part = samples_of(&file, &[piece(first, end)]);
            assert!(
                part == whole[first as usize * 16..end as usize * 16],
                "{first}"
            );
        }
        let two = samples_of(&file, &[piece(0, 1_000), piece(2_000, 3_000)]);
        assert_eq!(two.len(), 16 * 2_600);
        assert!(two[16_000..25_600].iter().all(|sample| *sample == 0));
        assert!(two[25_600..] == whole[32_000..48_000]);
    }

    /// Something has cut the file since it was planned. Silence in its place would be a lie.
    #[test]
    fn a_piece_that_is_not_in_the_file_any_more_is_an_error() {
        let file = recorded(&tone(440., -20., 2 * SECOND));
        for piece in [piece(1_000, 2_001), piece(5_000, 6_000)] {
            let error = sound_of(&file, &[piece]).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        }
    }

    #[test]
    fn the_database_has_a_piece_as_two_numbers() {
        let json = serde_json::to_string(&[piece(1, 2)]).unwrap();
        assert_eq!(json, "[[48,96]]");
        let read: Vec<Piece> = serde_json::from_str(&json).unwrap();
        assert_eq!(read, [piece(1, 2)]);
    }
}
