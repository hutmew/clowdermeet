//! Turns the recordings of one test into numbers. It only listens: it knows the far voice, what the
//! microphone picked up and what the other side got, and nothing about how the echo was removed.

use std::ops::Range;

use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

/// All sound outside this file.
pub const RATE: usize = 48_000;
/// Speech has little above 8 kHz, and the filters below get three times shorter.
const SLOW: usize = RATE / 3;
const FRAME: usize = SLOW / 50;
/// How long the reflections of a room are followed.
const ROOM: usize = SLOW / 4;
/// A voice frame counts as lost when it is this much quieter than it should be.
const LOST: f32 = -10.0;
/// Fewer frames say nothing about a person who should have read for 20 s.
const ENOUGH: usize = 100;

/// One test. All sounds are mono and start at the same moment.
pub struct Take {
    pub far: Vec<f32>,
    pub microphone: Vec<f32>,
    /// What the other side got.
    pub sent: Vec<f32>,
    pub parts: Parts,
}

/// When what happened, in seconds.
#[derive(Clone, Debug)]
pub struct Parts {
    pub silence: Range<f32>,
    pub far_only: Range<f32>,
    pub both: Range<f32>,
    pub near_only: Range<f32>,
}

/// Levels are in dB against the near voice, so that a path that makes everything louder gains
/// nothing.
#[derive(Debug)]
pub struct Findings {
    /// What the other side got while only the far voice spoke.
    pub echo_left: f32,
    /// Background noise in what the other side got. Echo below it cannot be heard or measured.
    pub noise: f32,
    /// None without a recording of the microphone, like the next one.
    pub echo_in_microphone: Option<f32>,
    pub echo_while_both: Option<EchoWhileBoth>,
    pub voice: Result<Voice, Unmeasurable>,
}

/// What the other side got of the far voice while both spoke. Below about -30 dB it cannot be told
/// from what is left of the near voice in its pauses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EchoWhileBoth {
    Measured(f32),
    /// Too few pauses of the near voice were found, and only they show every kind of echo.
    AtLeast(f32),
}

#[derive(Debug)]
pub struct Voice {
    /// None if the echo is too quiet to find.
    pub echo_delay_ms: Option<f32>,
    /// From the microphone to what the other side got.
    pub delay_ms: f32,
    pub loss: Loss,
    /// The same without the far voice. Anything but almost 0 means that the measuring is off.
    pub loss_alone: Loss,
}

#[derive(Clone, Copy, Debug)]
pub struct Loss {
    /// Part of the loud 20 ms frames of the near voice that is more than 10 dB too quiet.
    pub lost: f32,
    /// How much louder or quieter the middle one of them is, in dB.
    pub change: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Unmeasurable {
    #[error("相手側に届いた音に、あなたの声が見つかりません")]
    NoVoice,
    #[error("マイクの生の音を録れませんでした")]
    NoMicrophone,
    #[error(
        "声が流れている間の、あなたの声が足りません。\
【2】では、流れる声が止まるまで読み続けてください"
    )]
    TooLittleVoice,
    #[error(
        "エコーが大きすぎて、マイクの音からあなたの声を取り出せません。\
スピーカーの音量を2、3段下げて、もう一度実行してください"
    )]
    EchoCoversVoice,
}

pub fn measure(take: &Take) -> Result<Findings, Unmeasurable> {
    let parts = &take.parts;
    let sent = slow_down(&take.sent);
    let voice_level = loud_level(cut(&sent, &parts.near_only));
    let silence = power(cut(&sent, &parts.silence));
    if voice_level < -80.0 || voice_level < decibel(silence) + 10.0 {
        return Err(Unmeasurable::NoVoice);
    }
    // Cancellers need some seconds to learn the room.
    let settled = (parts.far_only.start + parts.far_only.end) / 2.0..parts.far_only.end;
    let echo = power(cut(&sent, &settled)) - silence;
    let microphone = Microphone::new(take);
    let (echo_while_both, voice) = match &microphone {
        Some(microphone) => {
            let (echo, voice) = microphone.compare(&sent, parts);
            (Some(echo), voice)
        }
        None => (None, Err(Unmeasurable::NoMicrophone)),
    };
    Ok(Findings {
        echo_left: decibel(echo) - voice_level,
        noise: decibel(silence) - voice_level,
        echo_in_microphone: microphone.map(|it| it.echo_level - it.voice_level),
        echo_while_both,
        voice,
    })
}

/// The microphone signal taken apart.
struct Microphone {
    voice: Vec<f32>,
    echo: Echo,
    /// How far below `echo` the rest of the echo is that is still in `voice`.
    remainder: f32,
    echo_delay: Option<isize>,
    echo_level: f32,
    voice_level: f32,
}

impl Microphone {
    /// None if it recorded nothing.
    fn new(take: &Take) -> Option<Self> {
        let (far, picked_up) = (slow_down(&take.far), slow_down(&take.microphone));
        let part = &take.parts.far_only;
        let noise = power(cut(&picked_up, &take.parts.silence));
        if decibel(power(cut(&picked_up, &take.parts.near_only))) < -80.0 {
            return None;
        }
        let late = delay(cut(&far, part), cut(&picked_up, part), -800..9600);
        let speaks = part.start..take.parts.both.end;
        let echo = echo_of(&far, &picked_up, &speaks, late - 160);
        let voice: Vec<f32> = (picked_up.iter().zip(&echo.fitted))
            .map(|(a, b)| a - b)
            .collect();
        let (all, explained) = (power(cut(&picked_up, part)), power(cut(&echo.fitted, part)));
        let remainder = (power(cut(&voice, part)) - noise).max(explained * 1e-4);
        Some(Self {
            voice_level: loud_level(cut(&voice, &take.parts.near_only)),
            voice,
            echo,
            remainder: decibel(remainder) - decibel(explained),
            echo_delay: (explained > all / 2.0).then_some(late),
            echo_level: decibel(all - noise),
        })
    }

    /// Looks for both sounds of the microphone in what the other side got.
    fn compare(&self, sent: &[f32], parts: &Parts) -> (EchoWhileBoth, Result<Voice, Unmeasurable>) {
        let part = &parts.near_only;
        let near = &self.voice;
        let late = delay(cut(near, part), cut(sent, part), -1600..24_000);
        let sent = &follow(near, sent, late);
        let path = Path::fit(cut(near, part), cut(sent, part), -160, SLOW / 25);
        let both = Both {
            voice: &path.apply(near),
            echo: &path.apply(&self.echo.fitted),
            foreseen: &path.apply(&self.echo.foreseen),
            sent,
        };
        let echo = self.echo_while_both(&both, parts);
        (echo, self.voice(&both, parts, late))
    }

    fn voice(&self, both: &Both, parts: &Parts, late: isize) -> Result<Voice, Unmeasurable> {
        let part = &parts.near_only;
        let loud = decibel(power(cut(both.voice, part))) - 10.0;

        let mut kept = Vec::new();
        let mut covered = 0;
        for frame in both.pieces(&parts.both, FRAME) {
            let level = decibel(power(frame.voice));
            if level < loud {
                continue;
            }
            // Where the rest of the echo is as loud as the voice, a canceller that does its work
            // would look like one that cuts the voice.
            match level > decibel(power(frame.echo)) + self.remainder + 6.0 {
                true => kept.push(frame.kept()),
                false => covered += 1,
            }
        }
        if kept.len() + covered < ENOUGH {
            return Err(Unmeasurable::TooLittleVoice);
        }
        if kept.len() < ENOUGH || covered > kept.len() {
            return Err(Unmeasurable::EchoCoversVoice);
        }
        let alone = both
            .pieces(part, FRAME)
            .filter(|frame| decibel(power(frame.voice)) > loud)
            .map(|frame| frame.kept())
            .collect();
        Ok(Voice {
            echo_delay_ms: self.echo_delay.map(milliseconds),
            delay_ms: milliseconds(late),
            loss: Loss::of(kept),
            loss_alone: Loss::of(alone),
        })
    }

    /// Looks for three signs of echo. Each misses some kinds of it and invents none, so the strongest
    /// counts.
    fn echo_while_both(&self, both: &Both, parts: &Parts) -> EchoWhileBoth {
        // Echo that comes through as it is can be recognized under the voice. That fails for an echo
        // which is already much quieter than the voice in the microphone, and nobody hears it there.
        let unchanged = match self.echo_level > self.voice_level - 15.0 {
            true => average(both.pieces(&parts.both, SLOW).map(|second| {
                let (_, share) = second.shares(second.foreseen);
                share * share * power(second.foreseen)
            })),
            false => 0.0,
        };
        // What is much louder than the voice is not the voice.
        let louder = average(both.pieces(&parts.both, FRAME).map(|frame| {
            let (voice, sent) = (power(frame.voice), power(frame.sent));
            if sent > 4.0 * voice {
                sent - voice
            } else {
                0.0
            }
        }));
        // Whatever else a canceller leaves shows when the voice pauses while the echo is loud.
        let pauses = self.pauses(both.sent, &parts.both);
        let loud = |(echo, _): &&(f32, f32)| decibel(*echo) > self.echo_level - 10.0;
        let between = (pauses.iter().filter(loud).count() >= 25).then(|| {
            let in_pauses = |pauses: Vec<(f32, f32)>| average(pauses.iter().map(|(_, sent)| *sent));
            // A voice is never quite silent in its pauses, also without echo.
            let alone = in_pauses(self.pauses(both.sent, &parts.near_only));
            (in_pauses(pauses) - alone).max(alone / 2.0)
        });

        let voice_level = loud_level(cut(both.sent, &parts.near_only));
        let level = |power: f32| decibel(power) - voice_level;
        let found = unchanged.max(louder);
        match between {
            Some(between) => EchoWhileBoth::Measured(level(found.max(between))),
            None => EchoWhileBoth::AtLeast(level(found)),
        }
    }

    /// The power of the echo in the microphone and of what the other side got, for every frame in a
    /// pause of the voice. Rests of the echo in `voice` hide short pauses, but they do not make a
    /// voice look quiet for 100 ms.
    fn pauses(&self, sent: &[f32], part: &Range<f32>) -> Vec<(f32, f32)> {
        let quiet = |frame: &&[f32]| decibel(power(frame)) < self.voice_level - 10.0;
        let voice: Vec<&[f32]> = frames(cut(&self.voice, part)).collect();
        let mut others = frames(cut(&self.echo.fitted, part)).zip(frames(cut(sent, part)));
        let mut found = Vec::new();
        for run in voice.chunk_by(|a, b| quiet(a) == quiet(b)) {
            let run_of_others = others.by_ref().take(run.len()).collect::<Vec<_>>();
            if run.len() >= 5 && quiet(&run[0]) {
                let inside = &run_of_others[1..run.len() - 1];
                found.extend(inside.iter().map(|(echo, sent)| (power(echo), power(sent))));
            }
        }
        found
    }
}

/// The sounds of the microphone as they would be in `sent` if nobody touched them, and `sent`. All in
/// step. The echo comes in both forms of `Echo`.
struct Both<'a> {
    voice: &'a [f32],
    echo: &'a [f32],
    foreseen: &'a [f32],
    sent: &'a [f32],
}

impl<'a> Both<'a> {
    fn pieces(&self, part: &Range<f32>, length: usize) -> impl ExactSizeIterator<Item = Both<'a>> {
        let [voice, echo, foreseen, sent] = [self.voice, self.echo, self.foreseen, self.sent]
            .map(|sound| cut(sound, part).chunks_exact(length));
        (voice.zip(echo).zip(foreseen.zip(sent))).map(|((voice, echo), (foreseen, sent))| Both {
            voice,
            echo,
            foreseen,
            sent,
        })
    }

    /// How much of the voice and of an echo is in `sent`. Looking for both at once keeps the one from
    /// being taken for the other.
    fn shares(&self, echo: &[f32]) -> (f32, f32) {
        let product = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let common = product(self.voice, echo);
        let voice_sent = product(self.voice, self.sent);
        let echo_sent = product(echo, self.sent);
        let voice = product(self.voice, self.voice) + 1e-9;
        // An echo far below the voice could explain anything if it were multiplied enough.
        let echo = product(echo, echo) + voice * 1e-3;
        let scale = voice * echo - common * common;
        (
            (voice_sent * echo - echo_sent * common) / scale,
            (echo_sent * voice - voice_sent * common) / scale,
        )
    }

    /// How much of the voice is there, in dB.
    fn kept(&self) -> f32 {
        20.0 * self.shares(self.echo).0.max(0.001).log10()
    }
}

impl Loss {
    fn of(mut kept: Vec<f32>) -> Self {
        let lost = kept.iter().filter(|db| **db < LOST).count();
        kept.sort_by(f32::total_cmp);
        Self {
            lost: lost as f32 / kept.len() as f32,
            change: kept[kept.len() / 2],
        }
    }
}

/// Moves `sent` so that it runs in step with `near`. The jitter buffer of the other side stretches and
/// shortens the sound now and then, mostly in quiet moments, so the delay changes during a call.
fn follow(near: &[f32], sent: &[f32], late: isize) -> Vec<f32> {
    const STEP: usize = 2 * FRAME;
    const REACH: usize = SLOW * 3 / 10;
    const LAGS: usize = 2 * REACH + 1;
    /// What another delay must gain to be believed. A step in which everything fits gains 1.
    const CHANGE: f32 = 1.5;
    /// One sample more or less costs little, because two clocks never run alike.
    const SLIDE: f32 = 0.1;

    let sent = |from: isize, count: usize| -> Vec<f32> {
        let at = |place| sent.get(usize::try_from(place).ok()?).copied();
        (from..from + count as isize)
            .map(|place| at(place).unwrap_or_default())
            .collect()
    };
    let first = |step: usize| (step * STEP) as isize + late - REACH as isize;
    let highest = |values: &[f32]| (0..LAGS).max_by(|a, b| values[*a].total_cmp(&values[*b]));
    // High tones show the delay more exactly than the pitch of the voice.
    let sharp = differences(near);
    let usual = power(&sharp).max(1e-12);

    // For every step and every delay: the best sum so far, and from which delay it came.
    let mut sums = vec![0.0; LAGS];
    let mut origins = Vec::new();
    for (number, near) in sharp.chunks(STEP).enumerate() {
        let there = &differences(&sent(first(number) - 1, near.len() + LAGS))[1..];
        let energies = there.windows(near.len()).map(power);
        let weight = (power(near) / usual).min(1.0) / near.len() as f32;
        let gains: Vec<f32> = correlate(near, there, 0, LAGS)
            .iter()
            .zip(energies)
            .map(|(product, energy)| {
                weight * *product as f32 / (power(near) * energy).sqrt().max(1e-9)
            })
            .collect();
        let leader = highest(&sums).expect("there are delays");
        let (origin, next): (Vec<_>, Vec<_>) = (0..LAGS)
            .zip(gains)
            .map(|(lag, gain)| {
                let (from, sum) = [
                    (lag, 0.0),
                    (lag.saturating_sub(1), SLIDE),
                    ((lag + 1).min(LAGS - 1), SLIDE),
                    (leader, CHANGE),
                ]
                .map(|(from, cost)| (from, sums[from] - cost))
                .into_iter()
                .max_by(|(_, a), (_, b)| a.total_cmp(b))
                .expect("four ways");
                (from, sum + gain)
            })
            .unzip();
        origins.push(origin);
        sums = next;
    }

    let mut lag = highest(&sums).expect("there are delays");
    let mut lags = Vec::new();
    for origin in origins.iter().rev() {
        lags.push(lag as isize);
        lag = origin[lag];
    }
    let steps = near.chunks(STEP).zip(lags.iter().rev()).enumerate();
    steps
        .flat_map(|(number, (near, lag))| sent(first(number) + lag, near.len()))
        .collect()
}

fn differences(sound: &[f32]) -> Vec<f32> {
    let before = std::iter::once(&0.0).chain(sound);
    sound
        .iter()
        .zip(before)
        .map(|(now, before)| now - 0.95 * before)
        .collect()
}

/// The part of a recording that a linear way through the room makes of the far voice.
struct Echo {
    /// The closest fit. It holds a little of the near voice, because the way was looked for in the same
    /// sound: about as much as an echo 15 dB below that voice.
    fitted: Vec<f32>,
    /// Less close, but free of the near voice: the way comes from the sound just before or after.
    foreseen: Vec<f32>,
}

/// The way changes when the person moves, so it is looked for in 7 s from every second on, and each
/// second takes the one that explains most of it. The near voice does not disturb this much: it has
/// nothing to do with the far voice.
fn echo_of(far: &[f32], picked_up: &[f32], speaks: &Range<f32>, delay: isize) -> Echo {
    const HOP: usize = SLOW;
    const WINDOW: usize = 7 * SLOW;
    let end = ((speaks.end * SLOW as f32) as usize)
        .min(far.len())
        .min(picked_up.len());
    // A call that broke off may have ended before.
    let start = ((speaks.start * SLOW as f32) as usize).min(end);
    let hops: Vec<Range<usize>> = (start..end)
        .step_by(HOP)
        .map(|hop| hop..(hop + HOP).min(end))
        .collect();
    let empty = || (vec![0.0; picked_up.len()], vec![f32::MAX; hops.len()]);
    let (mut fitted, mut foreseen) = (empty(), empty());
    let last = end.saturating_sub(WINDOW).max(start);
    for from in (start..last).step_by(HOP).chain([last]) {
        let to = (from + WINDOW).min(end);
        let path = Path::fit(&far[from..to], &picked_up[from..to], delay, ROOM);
        // What was played just before is still in the room.
        let around = from.saturating_sub(2 * HOP)..(to + HOP).min(end);
        let found = path.apply(&far[around.clone()]);
        for (number, hop) in hops.iter().enumerate() {
            let inside = from <= hop.start && hop.end <= to;
            let just_before = hop.end <= from && from < hop.end + HOP;
            let just_after = to <= hop.start && hop.end <= to + HOP;
            let (echo, least) = match inside {
                true => &mut fitted,
                false if just_before || just_after => &mut foreseen,
                false => continue,
            };
            let found = &found[hop.start - around.start..hop.end - around.start];
            let rest: Vec<f32> = (picked_up[hop.clone()].iter().zip(found))
                .map(|(all, echo)| all - echo)
                .collect();
            if power(&rest) < least[number] {
                least[number] = power(&rest);
                echo[hop.clone()].copy_from_slice(found);
            }
        }
    }
    Echo {
        fitted: fitted.0,
        foreseen: foreseen.0,
    }
}

/// A linear way from one sound to another: delay, colouring and reflections.
struct Path {
    delay: isize,
    taps: Vec<f32>,
}

impl Path {
    /// The filter that comes closest in the sense of least squares.
    fn fit(from: &[f32], to: &[f32], delay: isize, taps: usize) -> Self {
        let correlation = |a, b, first| correlate(a, b, first, taps);
        let mut own = correlation(from, from, 0);
        own[0] *= 1.0001;
        let taps = solve_toeplitz(&own, &correlation(from, to, delay));
        Self { delay, taps }
    }

    fn apply(&self, sound: &[f32]) -> Vec<f32> {
        // Filtering is correlating with the filter backwards.
        let backwards: Vec<f32> = self.taps.iter().rev().copied().collect();
        let first = 1 - self.taps.len() as isize - self.delay;
        correlate(&backwards, sound, first, sound.len())
            .into_iter()
            .map(|sample| sample as f32)
            .collect()
    }
}

/// The sum of a[t] * b[t + lag] for `count` lags from `first` on.
fn correlate(a: &[f32], b: &[f32], first: isize, count: usize) -> Vec<f64> {
    let size = (a.len() + b.len()).next_power_of_two();
    let (a, b) = (spectrum(a, size), spectrum(b, size));
    let mut product: Vec<_> = a.iter().zip(&b).map(|(a, b)| a.conj() * b).collect();
    let sums = back(&mut product);
    let known = 1 - (size as isize) / 2..size as isize;
    (first..first + count as isize)
        .map(|lag| match known.contains(&lag) {
            true => sums[lag.rem_euclid(size as isize) as usize],
            false => 0.0,
        })
        .collect()
}

/// By how many samples `to` is behind `from`. All frequencies count the same, which gives one sharp
/// peak where speech by itself would give one for every period of the voice.
fn delay(from: &[f32], to: &[f32], range: Range<isize>) -> isize {
    let size = (from.len() + to.len()).next_power_of_two();
    let (from, to) = (spectrum(from, size), spectrum(to, size));
    let mut product: Vec<_> = from.iter().zip(&to).map(|(a, b)| a.conj() * b).collect();
    let floor = product.iter().map(|p| p.norm()).sum::<f64>() / size as f64 * 1e-3 + 1e-12;
    product.iter_mut().for_each(|p| *p /= p.norm() + floor);
    let sums = back(&mut product);
    range
        .max_by(|a, b| {
            let at = |lag: &isize| sums[lag.rem_euclid(size as isize) as usize].abs();
            at(a).total_cmp(&at(b))
        })
        .expect("the range is not empty")
}

fn spectrum(sound: &[f32], size: usize) -> Vec<Complex<f64>> {
    let padding = std::iter::repeat_n(0.0, size - sound.len());
    let mut buffer: Vec<_> = (sound.iter().copied().chain(padding))
        .map(|sample| Complex::from(f64::from(sample)))
        .collect();
    FftPlanner::new()
        .plan_fft_forward(size)
        .process(&mut buffer);
    buffer
}

fn back(spectrum: &mut [Complex<f64>]) -> Vec<f64> {
    let size = spectrum.len();
    FftPlanner::new().plan_fft_inverse(size).process(spectrum);
    spectrum.iter().map(|c| c.re / size as f64).collect()
}

/// Levinson's recursion. Solves the equations whose matrix has `own[|i - j|]` at (i, j).
fn solve_toeplitz(own: &[f64], right: &[f64]) -> Vec<f32> {
    if own[0] <= 0.0 {
        return vec![0.0; right.len()];
    }
    let mut helper = vec![1.0];
    let mut solution = vec![right[0] / own[0]];
    let mut error = own[0];
    for n in 1..right.len() {
        let against = |known: &[f64]| -> f64 {
            let own = own[1..=n].iter().rev();
            known.iter().zip(own).map(|(a, b)| a * b).sum()
        };
        let reflection = -against(&helper) / error;
        helper.push(0.0);
        let old = helper.clone();
        for (new, old) in helper.iter_mut().zip(old.iter().rev()) {
            *new += reflection * old;
        }
        error *= 1.0 - reflection * reflection;
        let step = (right[n] - against(&solution)) / error;
        solution.push(0.0);
        for (sum, helper) in solution.iter_mut().zip(helper.iter().rev()) {
            *sum += step * helper;
        }
    }
    solution.into_iter().map(|tap| tap as f32).collect()
}

/// Every third sample, after taking out what is above 7.2 kHz.
fn slow_down(sound: &[f32]) -> Vec<f32> {
    const HALF: isize = 48;
    let filter: Vec<f32> = (-HALF..=HALF)
        .map(|n| {
            let turns = 2.0 * 7200.0 / RATE as f32 * n as f32 * std::f32::consts::PI;
            let sinc = if n == 0 { 1.0 } else { turns.sin() / turns };
            let window = 0.5 + 0.5 * (std::f32::consts::PI * n as f32 / HALF as f32).cos();
            0.3 * sinc * window
        })
        .collect();
    (0..sound.len() as isize)
        .step_by(RATE / SLOW)
        .map(|at| {
            let sample = |n: isize| usize::try_from(at + n).ok().and_then(|n| sound.get(n));
            (-HALF..=HALF)
                .zip(&filter)
                .map(|(n, tap)| tap * sample(n).unwrap_or(&0.0))
                .sum()
        })
        .collect()
}

fn cut<'a>(sound: &'a [f32], part: &Range<f32>) -> &'a [f32] {
    let at = |seconds: f32| ((seconds * SLOW as f32) as usize).min(sound.len());
    &sound[at(part.start)..at(part.end)]
}

fn frames(sound: &[f32]) -> impl Iterator<Item = &[f32]> {
    sound.as_chunks::<FRAME>().0.iter().map(|frame| &frame[..])
}

/// How loud a voice is while it speaks, in dB. Pauses do not count.
pub fn loud_level(sound: &[f32]) -> f32 {
    let limit = power(sound) / 10.0;
    let loud: Vec<f32> = frames(sound).map(power).filter(|p| *p > limit).collect();
    decibel(loud.iter().sum::<f32>() / loud.len() as f32)
}

fn average(values: impl ExactSizeIterator<Item = f32>) -> f32 {
    let count = values.len().max(1) as f32;
    values.sum::<f32>() / count
}

pub fn power(sound: &[f32]) -> f32 {
    sound.iter().map(|s| s * s).sum::<f32>() / sound.len().max(1) as f32
}

pub fn decibel(power: f32) -> f32 {
    10.0 * power.max(1e-12).log10()
}

fn milliseconds(samples: isize) -> f32 {
    samples as f32 * 1000.0 / SLOW as f32
}
