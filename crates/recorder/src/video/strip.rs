//! The time in every picture.
//!
//! The page that Egress records, apps/web/src/egress, draws a strip below the picture that says which
//! place in the audio files it belongs to. That is the only thing that knows it for certain: Egress
//! begins a while after it was asked to, stands still when its machine is busy, and has a clock of
//! its own.

use mp4_atom::Avcc;
use rust_h264::decoder::Decoder;
use rust_h264::nal::parse_avcc;

use super::mp4::Pictures;
use super::{Result, unfit};
use crate::timeline::SAMPLE_RATE;

/// Rows of the picture.
pub const HEIGHT: usize = 16;
const FIELDS: usize = 40;
const SAMPLES_PER_MS: i64 = SAMPLE_RATE as i64 / 1000;
/// One strip is up to 40 ms off, because the browser and Egress take their pictures at different moments.
/// This many before and after it are looked at too, which is half a minute. In that time the clock of
/// Egress goes wrong by some milliseconds at most.
const NEIGHBOURS: usize = 8;

/// What the strip of a key picture says, in samples of the audio files.
pub fn read(format: &Avcc, picture: &[u8]) -> Option<i64> {
    let mut decoder = Decoder::new();
    let parameters = (format.sequence_parameter_sets.iter()).chain(&format.picture_parameter_sets);
    let mut units = Vec::new();
    for parameters in parameters {
        units.extend((parameters.len() as u32).to_be_bytes());
        units.extend(parameters);
    }
    units.extend(picture);
    for unit in parse_avcc(&units, 4) {
        decoder.decode_nal(&unit).ok()?;
    }
    let frame = decoder.flush()?;
    read_fields(&frame.y, frame.width as usize, frame.height as usize)
}

fn read_fields(luma: &[u8], width: usize, height: usize) -> Option<i64> {
    let row = height.checked_sub(HEIGHT / 2)? * width;
    let mut fields = (0..FIELDS).map(|n| luma[row + (2 * n + 1) * width / (2 * FIELDS)] > 128);
    let mut byte = || {
        (0..8).fold(0u8, |byte, _| {
            byte << 1 | u8::from(fields.next() == Some(true))
        })
    };
    let time = [byte(), byte(), byte(), byte()];
    let check = time
        .iter()
        .fold(0x5Au8, |sum, byte| sum.wrapping_mul(31).wrapping_add(*byte));
    (check == byte()).then(|| i64::from(u32::from_be_bytes(time)) * SAMPLES_PER_MS)
}

/// Tells where in the audio files a time in the file of Egress is.
pub struct PictureClock {
    /// Times in the file, and how much later that is in the audio files.
    ahead: Vec<(i64, i64)>,
}

impl PictureClock {
    pub fn read(video: &Pictures) -> Result<Self> {
        let mut read = Vec::new();
        for picture in video.list.iter().filter(|picture| picture.key) {
            if let Some(time) = self::read(&video.format.avcc, &video.read(picture)?) {
                read.push((picture.show, time - picture.show));
            }
        }
        if read.is_empty() {
            return Err(unfit("no picture says when it was made"));
        }
        Ok(Self::new(&read))
    }

    fn new(read: &[(i64, i64)]) -> Self {
        let median = |n: usize| {
            let near = &read[n.saturating_sub(NEIGHBOURS)..read.len().min(n + NEIGHBOURS + 1)];
            let mut near: Vec<i64> = near.iter().map(|(_, ahead)| *ahead).collect();
            near.sort_unstable();
            near[near.len() / 2]
        };
        let ahead = (0..read.len()).map(|n| (read[n].0, median(n))).collect();
        Self { ahead }
    }

    pub fn position(&self, time: i64) -> i64 {
        let next = self.ahead.partition_point(|(at, _)| *at <= time);
        let (_, last) = self.ahead[self.ahead.len() - 1];
        let ahead = match (next.checked_sub(1), self.ahead.get(next)) {
            (None, _) => self.ahead[0].1,
            (Some(_), None) => last,
            (Some(before), Some(&(end, to))) => {
                let (begin, from) = self.ahead[before];
                from + (to - from) * (time - begin) / (end - begin)
            }
        };
        time + ahead
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: i64 = SAMPLE_RATE as i64;

    /// The same strip as in apps/web/src/egress/strip.test.ts.
    #[test]
    fn reads_what_the_page_draws() {
        let fields = "0000011101011011110011010001010101110110";
        let draw = |fields: &str| {
            let row: Vec<u8> = (fields.bytes())
                .flat_map(|field| [if field == b'1' { 215 } else { 40 }; 32])
                .collect();
            [vec![90; 1280 * 720], row.repeat(HEIGHT)].concat()
        };
        assert_eq!(
            read_fields(&draw(fields), 1280, 736),
            Some(123_456_789 * 48)
        );
        let wrong = fields.replacen('1', "0", 1);
        assert_eq!(read_fields(&draw(&wrong), 1280, 736), None);
        assert_eq!(read_fields(&[90; 1280 * 736], 1280, 736), None);
    }

    #[test]
    fn follows_a_clock_that_runs_fast_and_ignores_a_standstill() {
        // 0.02% fast, every strip up to 30 ms off, and pictures 2 s old for a while.
        let read: Vec<(i64, i64)> = (0..450)
            .map(|n| {
                let time = n * 4 * SECOND;
                let noise = (n * 7919 % 61 - 30) * SECOND / 1000;
                let old = if (200..204).contains(&n) {
                    2 * SECOND
                } else {
                    0
                };
                (time, 3 * SECOND - time / 5000 + noise - old)
            })
            .collect();
        let clock = PictureClock::new(&read);
        for time in (0..1800).map(|second| second * SECOND) {
            let wrong = clock.position(time) - (time + 3 * SECOND - time / 5000);
            assert!(
                wrong.abs() < SECOND * 25 / 1000,
                "{wrong} at {}",
                time / SECOND
            );
        }
        let positions: Vec<i64> = (0..54_000)
            .map(|n| clock.position(n * SECOND / 30))
            .collect();
        assert!(positions.is_sorted_by(|a, b| a < b));
    }
}
