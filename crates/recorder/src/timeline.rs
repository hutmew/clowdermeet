//! Decides where in the files a piece of audio belongs. No input or output.
//!
//! Time is divided into slots of 10 ms, the size in which WebRTC delivers audio. It delivers one
//! frame for every track on each tick of one clock, so frames of the same tick get the same slot.
//! Frames carry no time stamp. The slot follows from counting them, and the arrival time only
//! serves to find the start and to notice lost frames.
//!
//! That gives the time at which audio is heard. WebRTC delays each track by a different and changing
//! amount to even out the network, so `Latency` moves the audio back to when it was spoken.

use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

pub const SAMPLE_RATE: u32 = 48_000;
pub const SLOT_SAMPLES: usize = 480;
pub const SLOTS_PER_SECOND: u64 = 100;
/// Audio waits in LiveKit's queue while the disk is slow. When it is full, the oldest is lost.
pub const QUEUE_SLOTS: u64 = SLOTS_PER_SECOND;
const SLOT_MICROS: i64 = 10_000;

/// Turns the time since the start of the recording into slots.
#[derive(Debug, Default)]
pub struct Clock {
    /// When the frame of slot 0 is due. Arrival is never early but often a little late, so this is
    /// the earliest seen. Unknown until the first frame.
    phase_micros: Option<i64>,
}

impl Clock {
    pub fn slot(&self, at: Duration) -> u64 {
        let since_phase = micros(at) - self.phase_micros.unwrap_or(0);
        (since_phase / SLOT_MICROS).max(0) as u64
    }
}

/// The place of one track on the timeline.
#[derive(Debug)]
pub struct Cursor {
    next: u64,
    /// Fewest slots that the frames of the current second were behind the clock.
    lag: u64,
    frames: u64,
}

impl Cursor {
    /// `at` is the arrival of the track's first frame.
    pub fn new(clock: &mut Clock, at: Duration) -> Self {
        clock.phase_micros.get_or_insert(micros(at) % SLOT_MICROS);
        Self {
            next: clock.slot(at),
            lag: u64::MAX,
            frames: 0,
        }
    }

    /// The slot of the frame that arrived at `at`, or nothing if the frame has to be left out.
    pub fn place(&mut self, clock: &mut Clock, at: Duration) -> Option<u64> {
        let phase = clock.phase_micros.get_or_insert(micros(at) % SLOT_MICROS);
        let late = micros(at) - *phase - self.next as i64 * SLOT_MICROS;
        if late < -SLOT_MICROS / 2 {
            // The first frame was so late that it took the slot of the one after it.
            return None;
        }
        *phase += late.min(0);

        // The queue keeps the newest frames. If more than it holds are due, those before this one
        // were lost.
        let behind = (late / SLOT_MICROS).max(0) as u64;
        let lost = (behind + 1).saturating_sub(QUEUE_SLOTS);
        self.next += lost;

        // One late frame means nothing. If all frames of a second are late, some were lost.
        self.lag = self.lag.min(behind - lost);
        self.frames += 1;
        if self.frames == SLOTS_PER_SECOND {
            self.next += self.lag;
            self.lag = u64::MAX;
            self.frames = 0;
        }

        let slot = self.next;
        self.next += 1;
        Some(slot)
    }
}

/// The time from a participant's microphone to the frame that arrives here, as far as it can be seen
/// from here. The way through the network is missing.
#[derive(Debug)]
pub struct Latency {
    /// In slots.
    estimate: u64,
    /// Follows `estimate`, but only in quiet moments.
    applied: u64,
    /// The last few readings of WebRTC's counters.
    readings: VecDeque<BufferReading>,
}

/// Two counters that WebRTC keeps for each track.
#[derive(Clone, Copy, Debug)]
pub struct BufferReading {
    /// Sum of the time that each sample has waited in the jitter buffer.
    pub waited_seconds: f64,
    /// Number of samples that have left the jitter buffer.
    pub samples: u64,
}

impl Latency {
    /// Clients send packets of 20 ms, so audio is this old before it can leave the microphone's side.
    const PACKET_SLOTS: u64 = 2;
    /// Assumed until there is a reading: a jitter buffer of 60 ms.
    const INITIAL_SLOTS: u64 = 6 + Self::PACKET_SLOTS;
    /// More than this is a misreading. The recording could not wait for such audio anyway.
    pub const MAX_SLOTS: u64 = SLOTS_PER_SECOND;
    const READINGS: usize = 4;

    pub fn new() -> Self {
        Self {
            estimate: Self::INITIAL_SLOTS,
            applied: Self::INITIAL_SLOTS,
            readings: VecDeque::new(),
        }
    }

    /// How old the audio is that arrives now.
    pub fn applied(&self) -> Duration {
        Duration::from_secs_f64(self.applied as f64 / SLOTS_PER_SECOND as f64)
    }

    pub fn read(&mut self, reading: BufferReading) {
        if self
            .readings
            .back()
            .is_some_and(|last| reading.samples < last.samples)
        {
            self.readings.clear(); // The counters began again.
        }
        self.readings.push_back(reading);
        if self.readings.len() > Self::READINGS {
            self.readings.pop_front();
        }

        let first = self.readings[0];
        let samples = reading.samples - first.samples;
        if samples == 0 {
            return;
        }
        let waited = (reading.waited_seconds - first.waited_seconds) / samples as f64;
        let slots = waited * SLOTS_PER_SECOND as f64 + Self::PACKET_SLOTS as f64;
        // Not on every small change, or the audio would be cut all the time.
        if (slots - self.estimate as f64).abs() > 0.8 {
            self.estimate = (slots.round().max(0.0) as u64).min(Self::MAX_SLOTS);
        }
    }

    /// The slots to fill with a frame that was heard in slot `heard`: normally one. To catch up with
    /// the estimate, a quiet frame is left out or used twice.
    pub fn compensate(&mut self, heard: u64, quiet: bool) -> Range<u64> {
        let before = self.applied;
        if quiet {
            self.applied = self.estimate.clamp(before.saturating_sub(1), before + 1);
        }
        let end = (heard + 1).saturating_sub(self.applied);
        let start = heard.saturating_sub(before);
        start.min(end)..end
    }
}

fn micros(time: Duration) -> i64 {
    time.as_micros() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: f64) -> Duration {
        Duration::from_secs_f64(ms / 1000.0)
    }

    /// Ticks at 3, 13, 23, ... ms.
    fn tick(n: u64) -> f64 {
        3.0 + n as f64 * 10.0
    }

    #[test]
    fn late_frames_keep_their_order_and_place() {
        let mut clock = Clock::default();
        let mut cursor = Cursor::new(&mut clock, ms(tick(0)));
        for n in 0..1000 {
            let late = if n % 50 == 7 { 35.0 } else { (n % 3) as f64 };
            assert_eq!(cursor.place(&mut clock, ms(tick(n) + late)), Some(n));
        }
    }

    #[test]
    fn tracks_heard_in_the_same_tick_share_a_slot() {
        let mut clock = Clock::default();
        // The very first frame is late, so the clock has to find its phase.
        let mut first = Cursor::new(&mut clock, ms(tick(0) + 2.5));
        first.place(&mut clock, ms(tick(0) + 2.5));
        for n in 1..500 {
            first.place(&mut clock, ms(tick(n)));
        }
        let mut second = Cursor::new(&mut clock, ms(tick(500) + 4.0));
        let slot = second.place(&mut clock, ms(tick(500) + 4.0));
        assert_eq!(first.place(&mut clock, ms(tick(500))), slot);
    }

    #[test]
    fn a_first_frame_that_is_a_whole_slot_late_is_corrected() {
        let mut clock = Clock::default();
        let mut steady = Cursor::new(&mut clock, ms(tick(0)));
        for n in 0..100 {
            steady.place(&mut clock, ms(tick(n)));
        }
        let mut track = Cursor::new(&mut clock, ms(tick(100) + 12.0));
        track.place(&mut clock, ms(tick(100) + 12.0));
        track.place(&mut clock, ms(tick(101) + 2.1));
        for n in 102..110 {
            assert_eq!(track.place(&mut clock, ms(tick(n))), Some(n));
        }
    }

    #[test]
    fn lost_frames_leave_a_hole_instead_of_moving_the_rest() {
        let mut clock = Clock::default();
        let mut cursor = Cursor::new(&mut clock, ms(tick(0)));
        for n in 0..300 {
            cursor.place(&mut clock, ms(tick(n)));
        }
        let mut last = None;
        for n in 350..600 {
            last = cursor.place(&mut clock, ms(tick(n)));
        }
        assert_eq!(last, Some(599));
    }

    #[test]
    fn after_a_standstill_longer_than_the_queue_every_frame_is_in_its_place() {
        let mut clock = Clock::default();
        let mut cursor = Cursor::new(&mut clock, ms(tick(0)));
        for n in 0..330 {
            assert_eq!(cursor.place(&mut clock, ms(tick(n))), Some(n));
        }
        // Nothing is read until shortly after frame 479. The queue has kept the newest 100 frames.
        for n in 380..480 {
            assert_eq!(cursor.place(&mut clock, ms(tick(479) + 4.0)), Some(n));
        }
        for n in 480..900 {
            assert_eq!(cursor.place(&mut clock, ms(tick(n))), Some(n));
        }
    }

    /// Readings once a second of a jitter buffer that holds everything back for `ms`.
    fn buffer(latency: &mut Latency, from: &mut BufferReading, ms: f64, seconds: usize) {
        for _ in 0..seconds {
            from.samples += 48_000;
            from.waited_seconds += ms / 1000.0 * 48_000.0;
            latency.read(*from);
        }
    }

    const NOTHING_READ: BufferReading = BufferReading {
        waited_seconds: 0.0,
        samples: 0,
    };

    #[test]
    fn audio_is_moved_back_by_what_the_jitter_buffer_and_the_packet_took() {
        let mut latency = Latency::new();
        buffer(&mut latency, &mut NOTHING_READ.clone(), 120.0, 5);
        for heard in 100..200 {
            latency.compensate(heard, true);
        }
        assert_eq!(latency.compensate(200, false), 186..187);
    }

    #[test]
    fn a_change_of_latency_leaves_no_hole_and_nothing_twice() {
        let mut latency = Latency::new();
        let mut reading = NOTHING_READ;
        let mut next = None;
        for (second, ms) in [60.0, 150.0, 150.0, 20.0, 90.0, 90.0]
            .into_iter()
            .enumerate()
        {
            buffer(&mut latency, &mut reading, ms, 5);
            for heard in (second as u64 + 1) * 100..(second as u64 + 2) * 100 {
                let slots = latency.compensate(heard, heard % 3 == 0);
                assert_eq!(slots.start, next.unwrap_or(slots.start));
                next = Some(slots.end);
            }
        }
        assert_eq!(next, Some(700 - 11));
    }

    #[test]
    fn speech_is_not_cut_to_follow_the_latency() {
        let mut latency = Latency::new();
        let before = latency.compensate(100, false);
        buffer(&mut latency, &mut NOTHING_READ.clone(), 200.0, 5);
        for n in 1..100 {
            let slots = latency.compensate(100 + n, false);
            assert_eq!(slots, before.start + n..before.end + n);
        }
    }

    #[test]
    fn small_fluctuations_are_ignored() {
        let mut latency = Latency::new();
        let mut reading = NOTHING_READ;
        buffer(&mut latency, &mut reading, 80.0, 5);
        for n in 0..50 {
            buffer(&mut latency, &mut reading, 80.0 + [7.0, -7.0][n % 2], 1);
            assert_eq!(latency.estimate, 10);
        }
    }

    #[test]
    fn counters_that_begin_again_do_no_harm() {
        let mut latency = Latency::new();
        buffer(&mut latency, &mut NOTHING_READ.clone(), 100.0, 5);
        latency.read(NOTHING_READ);
        assert_eq!(latency.estimate, 12);
        buffer(&mut latency, &mut NOTHING_READ.clone(), 40.0, 5);
        assert_eq!(latency.estimate, 6);
    }

    #[test]
    fn audio_from_before_the_recording_is_left_out() {
        let mut latency = Latency::new();
        assert!(latency.compensate(0, false).is_empty());
        assert!(latency.compensate(7, false).is_empty());
        assert_eq!(latency.compensate(8, false), 0..1);
    }

    #[test]
    fn hours_do_not_add_up_to_an_offset() {
        let mut clock = Clock::default();
        let mut cursor = Cursor::new(&mut clock, ms(tick(0)));
        let ten_hours = 10 * 3600 * SLOTS_PER_SECOND;
        for n in 0..ten_hours {
            // Everything from on time to three slots late.
            let late = (n * 7919 % 3000) as f64 / 100.0;
            assert_eq!(cursor.place(&mut clock, ms(tick(n) + late)), Some(n));
        }
    }
}
