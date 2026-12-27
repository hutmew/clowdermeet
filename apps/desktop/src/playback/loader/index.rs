//! Where in a file the sound and the pictures of each second are. In a WAV every second has as many bytes as the others.
//! An MP4 has an index that says it, and it has to be read: a still picture takes a few bytes, and a second later somebody
//! moves.

use std::iter::repeat_n;
use std::ops::Range;

use super::Source;
use crate::api::Failure;

/// How many seconds of a recording the app has at most beyond the place that is playing.
pub const AHEAD: f64 = 10.;

/// Enough for the header of a WAV, and for the index of a short video.
const FIRST: u64 = 64 * 1024;
/// The index of a whole day has 50 MB.
const LARGEST_INDEX: u64 = 256 * 1024 * 1024;
/// Our files have five at most.
const MOST_BOXES: usize = 32;
const LONGEST: usize = 7 * 24 * 60 * 60;

/// What has to be known of a file before any of it can be held back.
pub struct Index {
    /// The sound and the pictures. Everything around them may be read at any time.
    media: Range<u64>,
    need: Need,
    /// What was read for this, each with its place in the file. macOS asks for the same.
    known: Vec<(u64, Vec<u8>)>,
}

/// How far one has to read.
enum Need {
    /// So many bytes for every second.
    Even(f64),
    /// For everything that begins before each second, the second 0 included.
    Until(Vec<u64>),
}

impl Index {
    /// `seconds` is how long the recording was. It counts if the file does not say what is where.
    pub async fn read(source: &Source, seconds: f64) -> Result<Self, Failure> {
        let first = source.whole(0..source.size.min(FIRST)).await?;
        match first.starts_with(b"RIFF") {
            true => Ok(Self::of_wav(first, source.size, seconds)),
            false => Self::of_mp4(first, source, seconds).await,
        }
    }

    fn of_wav(mut first: Vec<u8>, size: u64, seconds: f64) -> Self {
        // As `crates/recorder` writes it. The sizes in it are wrong beyond 4 GiB.
        let is_ours = first.get(36..40) == Some(b"data");
        let begin = if is_ours { 44 } else { 0 };
        let media = begin.min(size)..size;
        let told = number(&first, 28, u32::from_le_bytes).filter(|bytes| is_ours && *bytes > 0);
        first.truncate(begin as usize);
        Self {
            need: told.map_or_else(
                || Need::on_average(&media, seconds),
                |b| Need::Even(b.into()),
            ),
            media,
            known: vec![(0, first)],
        }
    }

    /// The index is in front of the pictures in the videos that the recorder has finished, and behind them in those of
    /// Egress.
    async fn of_mp4(mut first: Vec<u8>, source: &Source, seconds: f64) -> Result<Self, Failure> {
        let size = source.size;
        let mut media: Option<Range<u64>> = None;
        let mut need = None;
        let mut known = Vec::new();
        let mut at = 0;
        for _ in 0..MOST_BOXES {
            let header = at..size.min(at + 16);
            let header = match part(&first, &header) {
                Some(header) => header.to_vec(),
                None => source.whole(header).await?,
            };
            let Some((name, begin, length)) = box_header(&header, size - at) else {
                break;
            };
            let end = at.saturating_add(length).min(size);
            match &name {
                b"mdat" => {
                    let begin = media.map_or(at + begin, |media| media.start);
                    media = Some(begin..end);
                }
                b"moov" if end - at <= LARGEST_INDEX => {
                    let index = match part(&first, &(at..end)) {
                        Some(index) => index.to_vec(),
                        None => {
                            let here = part(&first, &(at..first.len() as u64)).unwrap_or_default();
                            let mut index = here.to_vec();
                            let rest = at + index.len() as u64..end;
                            index.extend(source.whole(rest).await?);
                            index
                        }
                    };
                    need = needs(&index[begin as usize..]);
                    known.push((at, index));
                }
                _ => {}
            }
            at = end;
        }
        let media = media.unwrap_or(0..size);
        first.truncate(usize::try_from(media.start).unwrap_or(usize::MAX));
        known.push((0, first));
        Ok(Self {
            need: need.map_or_else(|| Need::on_average(&media, seconds), Need::Until),
            media,
            known,
        })
    }

    /// What is known from this place on.
    pub fn known(&self, at: u64) -> Option<&[u8]> {
        self.known.iter().find_map(|(begin, bytes)| {
            let skipped = usize::try_from(at.checked_sub(*begin)?).ok()?;
            bytes.get(skipped..).filter(|rest| !rest.is_empty())
        })
    }

    /// How far one may read from `at` on while this second is playing. If that is `at` itself, one has to wait.
    pub fn reach(&self, at: u64, second: f64) -> u64 {
        if at >= self.media.end {
            return u64::MAX;
        }
        let second = second.max(0.) + AHEAD;
        let end = match &self.need {
            Need::Even(bytes) => self
                .media
                .start
                .saturating_add((second.floor() * bytes) as u64),
            Need::Until(ends) => ends.get(second as usize).copied().unwrap_or(u64::MAX),
        };
        match end >= self.media.end {
            true => u64::MAX,
            false => end.max(self.media.start).max(at),
        }
    }
}

impl Need {
    fn on_average(media: &Range<u64>, seconds: f64) -> Self {
        Self::Even((media.end - media.start) as f64 / seconds.max(1.))
    }
}

/// None if not all of it is here.
fn part<'a>(first: &'a [u8], wanted: &Range<u64>) -> Option<&'a [u8]> {
    let begin = usize::try_from(wanted.start).ok()?;
    first.get(begin..usize::try_from(wanted.end).ok()?)
}

/// The name of a box, where its contents begin, and how long all of it is. `left` is what there is of the file.
fn box_header(bytes: &[u8], left: u64) -> Option<([u8; 4], u64, u64)> {
    let name = bytes.get(4..8)?.try_into().ok()?;
    let (begin, length) = match number(bytes, 0, u32::from_be_bytes)? {
        0 => (8, left),
        1 => (16, number(bytes, 8, u64::from_be_bytes)?),
        length => (8, length.into()),
    };
    (length >= begin).then_some((name, begin, length))
}

fn number<const N: usize, T>(bytes: &[u8], at: usize, read: impl Fn([u8; N]) -> T) -> Option<T> {
    Some(read(bytes.get(at..at + N)?.try_into().ok()?))
}

/// The contents of the first box with this name.
fn inside<'a>(mut bytes: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    while let Some((found, contents, rest)) = next_box(bytes) {
        if found == *name {
            return Some(contents);
        }
        bytes = rest;
    }
    None
}

fn next_box(bytes: &[u8]) -> Option<([u8; 4], &[u8], &[u8])> {
    let (name, begin, length) = box_header(bytes, bytes.len() as u64)?;
    let (this, rest) = bytes.split_at_checked(usize::try_from(length).ok()?)?;
    Some((name, this.get(begin as usize..)?, rest))
}

/// `Need::Until` for all tracks together. None if it is not written as our files are.
fn needs(mut index: &[u8]) -> Option<Vec<u64>> {
    let mut ends = vec![0];
    while let Some((name, contents, rest)) = next_box(index) {
        if name == *b"trak" {
            add_track(&mut ends, contents)?;
        }
        index = rest;
    }
    let mut furthest = 0;
    for end in &mut ends {
        furthest = furthest.max(*end);
        *end = furthest;
    }
    (furthest > 0).then_some(ends)
}

/// The edit lists of our files move the times by less than a tenth of a second, so they do not count here.
fn add_track(ends: &mut Vec<u64>, track: &[u8]) -> Option<()> {
    let media = inside(track, b"mdia")?;
    let header = inside(media, b"mdhd")?;
    let place = if *header.first()? == 1 { 20 } else { 12 };
    let scale = number(header, place, u32::from_be_bytes)?;
    let table = inside(inside(media, b"minf")?, b"stbl")?;

    let mut durations = entries::<2>(inside(table, b"stts")?)?
        .flat_map(|[count, duration]| repeat_n(u64::from(duration), count as usize));
    let sizes = inside(table, b"stsz")?;
    if number(sizes, 4, u32::from_be_bytes)? != 0 {
        // All have the same.
        return None;
    }
    let mut sizes = entries::<1>(&sizes[4..])?;
    let mut runs = entries::<3>(inside(table, b"stsc")?)?.peekable();
    let long = inside(table, b"co64").and_then(entries::<2>);
    let short = inside(table, b"stco").and_then(entries::<1>);
    let long = long.into_iter().flatten();
    let long = long.map(|[high, low]| u64::from(high) << 32 | u64::from(low));
    let chunks = long.chain(short.into_iter().flatten().map(|[offset]| offset.into()));

    let (mut time, mut in_chunk) = (0, 0);
    for (chunk, mut at) in (1..).zip(chunks) {
        while let Some([_, count, _]) = runs.next_if(|[first, ..]| *first <= chunk) {
            in_chunk = count;
        }
        for [size] in sizes.by_ref().take(in_chunk as usize) {
            at = at.saturating_add(size.into());
            let after = usize::try_from(time / u64::from(scale.max(1))).ok()? + 1;
            if after > LONGEST {
                return None;
            }
            if ends.len() <= after {
                ends.resize(after + 1, 0);
            }
            ends[after] = ends[after].max(at);
            time += durations.next()?;
        }
    }
    Some(())
}

/// The rows of a table, which has its version and their number in front.
fn entries<const N: usize>(table: &[u8]) -> Option<impl Iterator<Item = [u32; N]>> {
    let count = number(table, 4, u32::from_be_bytes)?;
    let (numbers, _) = table.get(8..)?.as_chunks::<4>();
    let (rows, _) = numbers.as_chunks::<N>();
    let rows = rows.iter().take(count as usize);
    Some(rows.map(|row| row.map(u32::from_be_bytes)))
}
