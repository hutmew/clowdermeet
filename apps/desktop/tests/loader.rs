//! How far ahead of what is playing the bytes of a recording are read. Here nothing plays: a test asks as macOS would.

use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clowdermeet_desktop::api::{Failure, FileStream};
use clowdermeet_desktop::playback::loader::{Answer, GLANCE, Loader, PATIENCE};
use clowdermeet_protocol::ErrorCode;
use futures_util::FutureExt as _;
use gpui_kit::{Task, TestAppContext};

/// Of a WAV as the recorder writes it: one channel with 48,000 samples a second.
const SECOND: u64 = 96_000;
const HEADER: u64 = 44;

const FORBIDDEN: Failure = Failure::Refused(ErrorCode::Forbidden);

/// A server with one file.
struct Server {
    bytes: Vec<u8>,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    /// Each part that was asked for.
    asked: Vec<Range<u64>>,
    /// Bytes that somebody has taken.
    taken: u64,
    /// Answers that somebody still reads.
    open: usize,
    refuses: Option<Failure>,
    /// The next answer breaks off after so many bytes.
    breaks_off_after: Option<u64>,
}

/// What a question got.
#[derive(Clone, Default)]
struct Got(Arc<Mutex<(Vec<u8>, Option<bool>)>>);

impl Answer for Got {
    fn give(&mut self, bytes: Vec<u8>) {
        self.0.lock().unwrap().0.extend(bytes);
    }

    fn end(self, is_whole: bool) {
        self.0.lock().unwrap().1 = Some(is_whole);
    }
}

impl Got {
    fn length(&self) -> u64 {
        self.0.lock().unwrap().0.len() as u64
    }

    /// None while more may come.
    fn is_whole(&self) -> Option<bool> {
        self.0.lock().unwrap().1
    }
}

struct Stage<'a> {
    server: Arc<Server>,
    loader: Loader,
    cx: &'a mut TestAppContext,
}

impl<'a> Stage<'a> {
    fn new(bytes: Vec<u8>, seconds: f64, cx: &'a mut TestAppContext) -> Self {
        let size = bytes.len() as u64;
        let server = Arc::new(Server {
            bytes,
            seen: Default::default(),
        });
        let executor = cx.executor();
        let fetch = {
            let (server, executor) = (server.clone(), executor.clone());
            move |part: Range<u64>| {
                let mut seen = server.seen.lock().unwrap();
                seen.asked.push(part.clone());
                if let Some(failure) = seen.refuses.clone() {
                    return async { Err(failure) }.boxed();
                }
                seen.open += 1;
                let breaks_off_after = seen.breaks_off_after.take();
                let (sender, stream) = FileStream::new(part.end - part.start);
                let server = server.clone();
                let sending = executor.spawn(async move {
                    let mut left = breaks_off_after.unwrap_or(u64::MAX);
                    for piece in server.bytes[as_places(&part)].chunks(10_000) {
                        let is_last = left < piece.len() as u64;
                        let piece = match is_last {
                            true => Err(Failure::Unreachable),
                            false => Ok(piece.to_vec()),
                        };
                        let length = piece.as_ref().map_or(0, Vec::len) as u64;
                        if sender.send(piece).await.is_err() || is_last {
                            break;
                        }
                        left -= length;
                        server.seen.lock().unwrap().taken += length;
                    }
                    sender.closed().await;
                    server.seen.lock().unwrap().open -= 1;
                });
                sending.detach();
                async { Ok(stream) }.boxed()
            }
        };
        Self {
            loader: Loader::new(Arc::new(fetch), size, seconds, executor),
            server,
            cx,
        }
    }

    fn ask(&mut self, part: Range<u64>) -> (Got, Task<()>) {
        let got = Got::default();
        let answering = self.loader.answer(part, got.clone());
        self.cx.run_until_parked();
        (got, answering)
    }

    fn play_until(&mut self, second: f64) {
        self.loader.set_place(second);
        self.cx.run_until_parked();
    }

    fn wait(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
    }

    fn asked(&self) -> Vec<Range<u64>> {
        self.server.seen.lock().unwrap().asked.clone()
    }

    fn open(&self) -> usize {
        self.server.seen.lock().unwrap().open
    }

    #[track_caller]
    fn assert_same(&self, got: &Got, part: Range<u64>) {
        assert_eq!(got.length(), part.end - part.start);
        let is_same = got.0.lock().unwrap().0 == self.server.bytes[as_places(&part)];
        assert!(is_same, "other bytes than those at {part:?}");
    }
}

fn as_places(part: &Range<u64>) -> Range<usize> {
    part.start as usize..part.end as usize
}

/// Bytes that are not the same anywhere near.
fn noise(length: usize) -> impl Iterator<Item = u8> {
    (0..length as u32).map(|place| (place.wrapping_mul(2_654_435_761) >> 24) as u8)
}

fn wav(seconds: u64) -> Vec<u8> {
    let length = (seconds * SECOND) as u32;
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((length + 36).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    bytes.extend(48_000u32.to_le_bytes());
    bytes.extend((SECOND as u32).to_le_bytes());
    bytes.extend(b"\x02\0\x10\0data");
    bytes.extend(length.to_le_bytes());
    bytes.extend(noise(length as usize));
    assert_eq!(bytes.len() as u64, HEADER + seconds * SECOND);
    bytes
}

/// Where the sound of this second begins.
fn at(second: u64) -> u64 {
    HEADER + second * SECOND
}

fn boxed(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let contents = parts.concat();
    let length = contents.len() as u32 + 8;
    [&length.to_be_bytes()[..], name, &contents].concat()
}

/// The version of a box, the number of its rows, and the rows.
fn table(rows: &[&[u32]]) -> Vec<u8> {
    let numbers = [0, rows.len() as u32].into_iter();
    let numbers = numbers.chain(rows.iter().copied().flatten().copied());
    numbers.flat_map(u32::to_be_bytes).collect()
}

/// A video as the recorder writes it: with the index in front, and for each second first its picture and then its sound.
/// It moves only in every second quarter of a minute.
struct Video {
    bytes: Vec<u8>,
    /// Where each second begins, and the end of the last one.
    seconds: Vec<u64>,
}

const SOUND: u32 = 16_000;

fn picture(second: u32) -> u32 {
    if second / 15 % 2 == 1 { 200_000 } else { 900 }
}

fn video(seconds: u32, index_in_front: bool) -> Video {
    // Makes the index longer than what is read at first.
    let filling = boxed(b"free", &[&vec![0; 200_000]]);
    let index = |begin: u64| {
        let track = |size: &dyn Fn(u32) -> u32, before: &dyn Fn(u32) -> u32| {
            let mut place = begin;
            let mut places = Vec::new();
            for second in 0..seconds {
                places.push(place + u64::from(before(second)));
                place += u64::from(picture(second) + SOUND);
            }
            let mut header = [0; 24];
            header[12..16].copy_from_slice(&1_000u32.to_be_bytes());
            let sizes: Vec<_> = (0..seconds).map(size).collect();
            let sizes = [&[0; 4][..], &table(&[&sizes])].concat();
            let mut sizes = sizes;
            sizes[8..12].copy_from_slice(&seconds.to_be_bytes());
            let halves = places
                .iter()
                .map(|place| [(place >> 32) as u32, *place as u32]);
            let halves: Vec<_> = halves.collect();
            let rows: Vec<&[u32]> = halves.iter().map(|half| &half[..]).collect();
            let samples = boxed(
                b"stbl",
                &[
                    &boxed(b"stts", &[&table(&[&[seconds, 1_000]])]),
                    &boxed(b"stsc", &[&table(&[&[1, 1, 1]])]),
                    &boxed(b"stsz", &[&sizes]),
                    &boxed(b"co64", &[&table(&rows)]),
                ],
            );
            let media = [boxed(b"mdhd", &[&header]), boxed(b"minf", &[&samples])];
            boxed(b"trak", &[&boxed(b"mdia", &[&media.concat()])])
        };
        let pictures = track(&picture, &|_| 0);
        let sounds = track(&|_| SOUND, &picture);
        boxed(b"moov", &[&filling, &pictures, &sounds])
    };
    let kind = boxed(b"ftyp", &[b"isom"]);
    let length: u32 = (0..seconds).map(|second| picture(second) + SOUND).sum();
    let mut media = Vec::from(1u32.to_be_bytes());
    media.extend(b"mdat");
    media.extend((u64::from(length) + 16).to_be_bytes());
    let index_length = if index_in_front { index(0).len() } else { 0 };
    let begin = (kind.len() + index_length + media.len()) as u64;
    media.extend(noise(length as usize));
    let bytes = match index_in_front {
        true => [kind, index(begin), media].concat(),
        false => [kind, media, index(begin)].concat(),
    };
    let mut places = vec![begin];
    for second in 0..seconds {
        places.push(places[second as usize] + u64::from(picture(second) + SOUND));
    }
    Video {
        bytes,
        seconds: places,
    }
}

#[gpui_kit::test]
fn of_a_sound_ten_seconds_are_read_and_then_as_much_as_is_played(cx: &mut TestAppContext) {
    let bytes = wav(60);
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 60., cx);
    let (got, _answering) = stage.ask(0..size);
    stage.assert_same(&got, 0..at(10));
    stage.play_until(0.);
    stage.assert_same(&got, 0..at(10));
    stage.play_until(0.9);
    stage.assert_same(&got, 0..at(10));
    stage.play_until(1.);
    stage.assert_same(&got, 0..at(11));
    for second in 2..50 {
        stage.play_until(second as f64);
        assert_eq!(got.length(), at(second + 10).min(size));
    }
    stage.play_until(50.);
    stage.assert_same(&got, 0..size);
    assert_eq!(got.is_whole(), Some(true));
    // Once for the header, and once for everything after it.
    assert_eq!(stage.asked(), [0..64 * 1024, HEADER..size]);
}

#[gpui_kit::test]
fn what_is_not_given_is_not_read_either(cx: &mut TestAppContext) {
    let bytes = wav(60);
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 60., cx);
    let (got, _answering) = stage.ask(0..size);
    let taken = stage.server.seen.lock().unwrap().taken;
    // Of the header question, and at most two pieces that are on their way.
    assert!(taken <= 64 * 1024 + got.length() + 20_000, "{taken}");
}

#[gpui_kit::test]
fn of_a_video_the_whole_index_and_ten_seconds_are_read(cx: &mut TestAppContext) {
    let Video { bytes, seconds } = video(60, true);
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 60., cx);
    let (got, _answering) = stage.ask(0..size);
    assert!(seconds[0] > 200_000);
    stage.assert_same(&got, 0..seconds[10]);
    for second in 0..=50 {
        stage.play_until(second as f64);
        assert_eq!(got.length(), seconds[second + 10], "at {second}");
    }
    assert_eq!(got.is_whole(), Some(true));
    stage.assert_same(&got, 0..size);
}

#[gpui_kit::test]
fn an_index_at_the_end_is_there_at_once(cx: &mut TestAppContext) {
    let Video { bytes, seconds } = video(60, false);
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 60., cx);
    stage.play_until(0.);
    let (index, _answering) = stage.ask(seconds[60]..size);
    stage.assert_same(&index, seconds[60]..size);
    assert_eq!(index.is_whole(), Some(true));
    let (got, _answering) = stage.ask(0..size);
    stage.assert_same(&got, 0..seconds[10]);
    // One question reads over both.
    stage.play_until(55.);
    stage.assert_same(&got, 0..size);
}

/// It has its index at the end, and is so short that all of it may be read.
#[gpui_kit::test]
fn a_video_of_egress_is_read(cx: &mut TestAppContext) {
    let bytes = include_bytes!("../../../crates/recorder/tests/data/egress.mp4").to_vec();
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 6., cx);
    stage.play_until(0.);
    let (got, _answering) = stage.ask(0..size);
    stage.assert_same(&got, 0..size);
}

/// Whatever it says then, the file is all there in the end.
#[gpui_kit::test]
fn a_broken_index_stops_nobody(cx: &mut TestAppContext) {
    let whole = include_bytes!("../../../crates/recorder/tests/data/egress.mp4");
    let size = whole.len() as u64;
    let index = whole.windows(4).rposition(|name| name == b"moov");
    let index = index.expect("it has one") - 4;
    for place in (index..whole.len()).step_by(5) {
        for value in [0, 1, 255] {
            let mut bytes = whole.to_vec();
            bytes[place] = value;
            let mut stage = Stage::new(bytes, 6., cx);
            let (got, _answering) = stage.ask(0..size);
            stage.play_until(1_000_000.);
            stage.assert_same(&got, 0..size);
            assert_eq!(got.is_whole(), Some(true));
        }
    }
}

#[gpui_kit::test]
fn without_an_index_that_we_know_the_average_counts(cx: &mut TestAppContext) {
    let mut bytes = boxed(b"ftyp", &[b"isom"]);
    let begin = bytes.len() as u64 + 8;
    bytes.extend(boxed(b"mdat", &[&noise(600_000).collect::<Vec<_>>()]));
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 60., cx);
    stage.play_until(0.);
    let (got, _answering) = stage.ask(0..size);
    assert_eq!(got.length(), begin + 100_000);
    stage.play_until(20.);
    assert_eq!(got.length(), begin + 300_000);
}

#[gpui_kit::test]
fn whoever_jumps_begins_with_ten_seconds_there(cx: &mut TestAppContext) {
    let bytes = wav(120);
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 120., cx);
    stage.play_until(0.);
    let (_got, answering) = stage.ask(0..size);
    // macOS gives up its question before it asks for the new place.
    drop(answering);
    stage.play_until(70.);
    assert_eq!(stage.open(), 0);
    let (forward, answering) = stage.ask(at(70)..size);
    stage.assert_same(&forward, at(70)..at(80));
    drop(answering);
    stage.play_until(20.);
    let (back, _answering) = stage.ask(at(20)..size);
    stage.assert_same(&back, at(20)..at(30));
    assert_eq!(stage.open(), 1);
}

#[gpui_kit::test]
fn while_it_opens_a_file_macos_may_glance_anywhere(cx: &mut TestAppContext) {
    let bytes = wav(60);
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 60., cx);
    let (end, _answering) = stage.ask(size - 100..size);
    stage.assert_same(&end, size - 100..size);
    let (middle, _answering) = stage.ask(at(30)..size);
    stage.assert_same(&middle, at(30)..at(30) + GLANCE);
    // Not any more when it plays.
    stage.play_until(0.);
    let (later, _answering) = stage.ask(at(30)..size);
    assert_eq!(later.length(), 0);
    stage.play_until(25.);
    stage.assert_same(&later, at(30)..at(35));
    stage.assert_same(&middle, at(30)..at(35));
}

#[gpui_kit::test]
fn after_five_seconds_of_waiting_the_answer_is_dropped_and_later_asked_for_again(
    cx: &mut TestAppContext,
) {
    let bytes = wav(60);
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 60., cx);
    stage.play_until(0.);
    let (got, _answering) = stage.ask(0..size);
    stage.wait(PATIENCE - Duration::from_millis(1));
    assert_eq!(stage.open(), 1);
    stage.wait(Duration::from_millis(1));
    assert_eq!(stage.open(), 0);
    // Somebody comes back from lunch.
    stage.wait(Duration::from_secs(3_600));
    assert_eq!(stage.asked().len(), 2);
    stage.assert_same(&got, 0..at(10));
    assert_eq!(got.is_whole(), None);
    stage.play_until(3.);
    assert_eq!(stage.asked().len(), 3);
    assert_eq!(stage.asked().last(), Some(&(at(10)..size)));
    stage.assert_same(&got, 0..at(13));
    // The patience begins anew.
    stage.wait(PATIENCE / 2);
    stage.play_until(4.);
    stage.wait(PATIENCE / 2);
    stage.play_until(5.);
    assert_eq!((stage.asked().len(), stage.open()), (3, 1));
    stage.assert_same(&got, 0..at(15));
}

#[gpui_kit::test]
fn whoever_has_lost_the_right_gets_no_more(cx: &mut TestAppContext) {
    let bytes = wav(60);
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 60., cx);
    stage.play_until(0.);
    let (got, _answering) = stage.ask(0..size);
    stage.wait(PATIENCE);
    stage.server.seen.lock().unwrap().refuses = Some(FORBIDDEN);
    assert_eq!(stage.loader.failure(), None);
    stage.play_until(5.);
    assert_eq!(stage.loader.failure(), Some(FORBIDDEN));
    assert_eq!(got.is_whole(), Some(false));
    stage.assert_same(&got, 0..at(10));
}

#[gpui_kit::test]
fn an_answer_that_breaks_off_is_a_failure(cx: &mut TestAppContext) {
    let bytes = wav(60);
    let size = bytes.len() as u64;
    let mut stage = Stage::new(bytes, 60., cx);
    stage.play_until(0.);
    // The header is known from then on.
    let (_header, _answering) = stage.ask(0..2);
    stage.server.seen.lock().unwrap().breaks_off_after = Some(300_000);
    let (got, _answering) = stage.ask(0..size);
    assert_eq!(got.length(), HEADER + 300_000);
    assert_eq!(got.is_whole(), Some(false));
    assert_eq!(stage.loader.failure(), Some(Failure::Unreachable));
    assert_eq!(stage.open(), 0);
}

#[gpui_kit::test]
fn a_file_that_cannot_be_opened_is_a_failure(cx: &mut TestAppContext) {
    let mut stage = Stage::new(wav(60), 60., cx);
    stage.server.seen.lock().unwrap().refuses = Some(FORBIDDEN);
    let (got, _answering) = stage.ask(0..2);
    assert_eq!((got.length(), got.is_whole()), (0, Some(false)));
    assert_eq!(stage.loader.failure(), Some(FORBIDDEN));
}
