//! Makes the video that people get.
//!
//! Egress records pictures only. They stay as they are. They get the sound of `mixed.wav` and the times
//! that the strip in them says, and the strip is cut off.

mod h264;
mod mp4;
mod pieces;
mod sound;
mod strip;

use std::fmt::Display;
use std::fs::{self, File};
use std::path::Path;

use clowdermeet_protocol::{CompositeVideo, RecordingManifest, UnixMillis};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::default::formats::IsoMp4Reader;

use self::mp4::Pictures;
use self::sound::Sound;
use self::strip::PictureClock;
use crate::RecorderError;
use crate::timeline::SAMPLE_RATE;
use crate::wav;

type Result<T> = std::result::Result<T, RecorderError>;

const SECOND: i64 = SAMPLE_RATE as i64;
/// How far the pictures may be from the sound.
const TOLERANCE: i64 = SECOND * 80 / 1000;
/// So many samples of the sound are compared at a time.
const COMPARED: usize = 10 * SAMPLE_RATE as usize;
/// The loudness below which it does not matter whether two sounds are alike.
const QUIET: f64 = 0.001;

fn unfit(why: impl Display) -> RecorderError {
    RecorderError::UnfinishedVideo(why.to_string())
}

/// The name under which `finish_video` leaves its result.
pub fn finished_name(file: &str) -> String {
    format!("{file}.finished")
}

/// The folder beside a video into which Egress also writes it in pieces of a few seconds. They are all that
/// is left of a video whose job dies.
pub fn pieces_of(file: &str) -> String {
    format!("{file}.pieces")
}

/// What a video is called that was put together from its pieces. Not like the video itself, because a job
/// that was only thought to be dead may still write that.
pub fn rescued_name(file: &str) -> String {
    file.replace(".mp4", "-rescued.mp4")
}

/// Makes the finished video from `file` in the folder of a recording that has ended, or from its pieces if
/// `file` is missing or broken, and checks it. It is written beside the original, which is not needed any
/// more then, and the answer has the name that it should get. Reads and writes all of the video.
pub fn finish_video(
    directory: &Path,
    manifest: &RecordingManifest,
    file: &str,
) -> Result<CompositeVideo> {
    let finished = directory.join(finished_name(file));
    let mixed = directory.join(&manifest.mixed_file);
    let finish = |pictures| finish(pictures, &finished, &mixed, manifest.duration_samples);

    let whole = Pictures::open(&directory.join(file))
        .map_err(|error| RecorderError::BrokenVideo(error.to_string()))
        .and_then(finish);
    let made = match whole {
        Ok(begin) => Ok((file.to_owned(), begin)),
        Err(error) => join_pieces(directory, file)
            .and_then(finish)
            .map(|begin| (rescued_name(file), begin))
            .map_err(|_| error),
    };
    if made.is_err() {
        let _ = fs::remove_file(&finished);
    }
    let (file, begin) = made?;
    Ok(CompositeVideo {
        file,
        started_at: UnixMillis(manifest.started_at.0 + (begin * 1000 / SECOND) as u64),
    })
}

fn join_pieces(directory: &Path, file: &str) -> Result<Pictures> {
    let store = directory.join(format!("{file}.joined"));
    let mut options = File::options();
    let options = options.read(true).write(true).create(true).truncate(true);
    let joined = options.open(&store)?;
    // The space is free again as soon as nobody has it open, whatever happens.
    fs::remove_file(store)?;
    pieces::join(&directory.join(pieces_of(file)), joined)
}

fn finish(mut video: Pictures, finished: &Path, mixed: &Path, recorded: u64) -> Result<i64> {
    let clock = PictureClock::read(&video)?;
    for picture in &mut video.list {
        picture.decode = clock.position(picture.decode);
        picture.show = clock.position(picture.show);
    }
    // If the server crashed, Egress went on, but from then on there is no sound.
    let recorded = recorded as i64;
    let with_sound = (video.list).partition_point(|picture| picture.decode < recorded);
    video.list.truncate(with_sound);
    let shown = || video.list.iter().map(|picture| picture.show);
    let (begin, last) = (shown().min().unwrap_or(0), shown().max().unwrap_or(0));
    // The last words may be a little longer than the pictures. The last one stays until then.
    let end = recorded.min(last + SECOND);
    if video.list.is_empty() || recorded <= begin {
        return Err(RecorderError::VideoTooLate);
    }
    if begin < 0 {
        return Err(unfit("the pictures are not from the time of the recording"));
    }
    let mixed = File::open(mixed)?;
    let sound = Sound::new(mixed.try_clone()?, begin as u64, end as u64)?;
    let delay = sound.delay();
    mp4::write(&video, begin, sound, finished)?;
    check_pictures(&video, begin, finished)?;
    check_sound(finished, &mixed, begin as u64, end as u64, delay)?;
    Ok(begin)
}

/// Whether every key picture is there and nearly all are shown when they were made. One or two are not if
/// Egress stood still for some seconds and repeated an old one.
fn check_pictures(original: &Pictures, begin: i64, finished: &Path) -> Result<()> {
    let video = Pictures::open(finished)?;
    let keys = || video.list.iter().filter(|picture| picture.key);
    let mut wrong = 0;
    for picture in keys() {
        let made = strip::read(&original.format.avcc, &video.read(picture)?);
        let shown = begin + picture.show;
        wrong += usize::from(!made.is_some_and(|made| (made - shown).abs() <= TOLERANCE));
    }
    let count = keys().count();
    let allowed = (count / 10).max(2).min(count / 2);
    if video.list.len() != original.list.len() || wrong > allowed {
        return Err(unfit(format!("{wrong} of {count} key pictures are wrong")));
    }
    Ok(())
}

/// Whether a decoder gets the same sound out of the finished video as there is in the audio file.
fn check_sound(finished: &Path, mixed: &File, begin: u64, end: u64, delay: usize) -> Result<()> {
    let source = MediaSourceStream::new(Box::new(File::open(finished)?), Default::default());
    let mut file = IsoMp4Reader::try_new(source, FormatOptions::default()).map_err(unfit)?;
    let track = file.first_track(TrackType::Audio);
    let format = track.and_then(|track| Some((track.id, track.codec_params.as_ref()?.audio()?)));
    let (track, format) = format.ok_or_else(|| unfit("the finished video has no sound"))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(format, &AudioDecoderOptions::default())
        .map_err(unfit)?;

    let mut position = begin;
    let mut heard: Vec<f32> = Vec::new();
    let mut frame = Vec::new();
    let mut too_early = delay;
    while position < end {
        while heard.len() < COMPARED
            && let Some(packet) = file.next_packet().map_err(unfit)?
        {
            if packet.track_id == track {
                let audio = decoder.decode(&packet).map_err(unfit)?;
                audio.copy_to_vec_interleaved(&mut frame);
                heard.extend(&frame[too_early.min(frame.len())..]);
                too_early = too_early.saturating_sub(frame.len());
            }
        }
        let count = COMPARED.min((end - position) as usize);
        let recorded = wav::read(mixed, position, count)?;
        if heard.len() < count || !alike(&recorded, &heard[..count]) {
            let second = (position - begin) / u64::from(SAMPLE_RATE);
            return Err(unfit(format!("the sound is wrong at {second} s")));
        }
        heard.drain(..count);
        position += count as u64;
    }
    Ok(())
}

/// Being one millisecond apart is enough to make talk or music unlike.
fn alike(recorded: &[i16], heard: &[f32]) -> bool {
    let (mut both, mut of_recorded, mut of_heard) = (0.0, 0.0, 0.0);
    for (recorded, heard) in recorded.iter().zip(heard) {
        let (recorded, heard) = (f64::from(*recorded) / 32768.0, f64::from(*heard));
        both += recorded * heard;
        of_recorded += recorded * recorded;
        of_heard += heard * heard;
    }
    let quiet = recorded.len() as f64 * QUIET * QUIET;
    if of_recorded < quiet {
        return of_heard < 4.0 * quiet;
    }
    both > 0.9 * (of_recorded * of_heard).sqrt()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clowdermeet_protocol::{RecordingId, RoomId};
    use tempfile::TempDir;

    use super::*;
    use crate::support::random;

    /// Somebody without a camera, recorded for 5 s by Egress.
    const EGRESS: &[u8] = include_bytes!("../tests/data/egress.mp4");
    /// Another one, and its pieces.
    const WHOLE: &[u8] = include_bytes!("../tests/data/pieces/whole.mp4");
    const PIECES: [&[u8]; 2] = [
        include_bytes!("../tests/data/pieces/piece_00000.ts"),
        include_bytes!("../tests/data/pieces/piece_00001.ts"),
    ];
    const SECONDS: u32 = 9;

    struct Folder(TempDir);

    impl Folder {
        fn new(video: &[u8], sound: impl Fn(u32) -> f64) -> Self {
            let folder = Self(tempfile::tempdir().unwrap());
            fs::write(folder.path("video.mp4"), video).unwrap();
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: SAMPLE_RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut mixed = hound::WavWriter::create(folder.path("mixed.wav"), spec).unwrap();
            for n in 0..SECONDS * SAMPLE_RATE {
                mixed.write_sample((sound(n) * 32767.0) as i16).unwrap();
            }
            mixed.finalize().unwrap();
            folder
        }

        fn path(&self, file: &str) -> PathBuf {
            self.0.path().join(file)
        }

        fn finish(&self) -> Result<CompositeVideo> {
            let manifest = self.manifest(u64::from(SECONDS * SAMPLE_RATE));
            finish_video(self.0.path(), &manifest, "video.mp4")
        }

        fn manifest(&self, duration_samples: u64) -> RecordingManifest {
            RecordingManifest {
                recording_id: RecordingId("rec".into()),
                room_id: RoomId("room".into()),
                started_at: UnixMillis(1_000_000),
                sample_rate: SAMPLE_RATE,
                duration_samples,
                participants: Vec::new(),
                mixed_file: "mixed.wav".into(),
                videos: Vec::new(),
            }
        }
    }

    /// Like talk, it is nowhere the same and has pauses.
    fn talk(n: u32) -> f64 {
        let loud = random(u64::from(n / 9_600)) > 0.4;
        f64::from(u8::from(loud)) * 0.4 * (random(u64::from(n / 24)) - 0.5)
    }

    #[test]
    fn the_finished_video_has_the_right_sound_from_beginning_to_end() {
        let folder = Folder::new(EGRESS, talk);
        let video = folder.finish().unwrap();
        // What the strip in the first picture says.
        let begin = video.started_at.0 - 1_000_000;
        assert!((1_430..1_445).contains(&begin), "{begin} ms");

        let finished = folder.path(&finished_name("video.mp4"));
        let mixed = File::open(folder.path("mixed.wav")).unwrap();
        let pictures = Pictures::open(&finished).unwrap();
        let size = &pictures.format.visual;
        assert_eq!((size.width, size.height), (1280, 720));
        assert_eq!(pictures.list[0].show, 0);
        let bytes = fs::read(&finished).unwrap();
        let place = |name: &[u8; 4]| bytes.windows(4).position(|part| part == name).unwrap();
        assert!(
            place(b"moov") < place(b"mdat"),
            "a player needs the end to begin"
        );
        assert!(
            place(b"roll") < place(b"mdat"),
            "Apple would play the sound 44 ms early"
        );

        // The checks that every finished video has to pass notice small mistakes.
        let begin = begin * 48;
        let end = begin + 4 * u64::from(SAMPLE_RATE);
        let delay = Sound::new(mixed.try_clone().unwrap(), 0, 1)
            .unwrap()
            .delay();
        check_sound(&finished, &mixed, begin, end, delay).unwrap();
        check_sound(&finished, &mixed, begin + 240, end, delay).unwrap_err();
        let original = Pictures::open(&folder.path("video.mp4")).unwrap();
        check_pictures(&original, begin as i64, &finished).unwrap();
        check_pictures(&original, begin as i64 + SECOND / 8, &finished).unwrap_err();
    }

    #[test]
    fn a_video_that_was_never_finished_is_put_together_from_its_pieces() {
        let begin = Folder::new(WHOLE, talk).finish().unwrap().started_at;
        for whole in [None, Some(&b""[..]), Some(&WHOLE[..WHOLE.len() / 2])] {
            let folder = Folder::new(whole.unwrap_or_default(), talk);
            if whole.is_none() {
                fs::remove_file(folder.path("video.mp4")).unwrap();
            }
            let pieces = folder.path(&pieces_of("video.mp4"));
            fs::create_dir(&pieces).unwrap();
            for (n, piece) in PIECES.iter().enumerate() {
                fs::write(pieces.join(format!("piece_0000{n}.ts")), piece).unwrap();
            }
            let video = folder.finish().unwrap();
            assert_eq!(
                (&*video.file, video.started_at),
                ("video-rescued.mp4", begin)
            );
            assert!(folder.path(&finished_name("video.mp4")).exists());
            assert_eq!(folder.path("video.mp4").exists(), whole.is_some());
            assert!(!folder.path("video.mp4.joined").exists());
        }
    }

    /// As after a crash of the server, when Egress goes on.
    #[test]
    fn pictures_from_after_the_end_of_the_audio_are_left_out() {
        let folder = Folder::new(EGRESS, talk);
        let short = 3 * u64::from(SAMPLE_RATE);
        let video = finish_video(folder.0.path(), &folder.manifest(short), "video.mp4").unwrap();
        let begin = (video.started_at.0 - 1_000_000) as i64 * SECOND / 1000;
        let finished = Pictures::open(&folder.path(&finished_name("video.mp4"))).unwrap();
        let last = finished.list.iter().map(|picture| picture.show).max();
        let end = begin + last.unwrap();
        assert!((short as i64 - end).abs() < SECOND / 10, "{end}");

        let too_short = folder.manifest(u64::from(SAMPLE_RATE));
        assert!(matches!(
            finish_video(folder.0.path(), &too_short, "video.mp4"),
            Err(RecorderError::VideoTooLate)
        ));
    }

    #[test]
    fn silence_is_a_sound_too() {
        Folder::new(EGRESS, |_| 0.0).finish().unwrap();
    }

    #[test]
    fn whatever_cannot_be_finished_stays_as_it_is() {
        let folder = Folder::new(b"not a video", talk);
        assert!(matches!(
            folder.finish(),
            Err(RecorderError::BrokenVideo(_))
        ));

        // Without the pictures that say when they were made.
        let mut video = EGRESS.to_vec();
        let begin = 48;
        let index = video.windows(4).rposition(|part| part == b"moov").unwrap();
        video[begin..index - 4].fill(0);
        let folder = Folder::new(&video, talk);
        assert!(matches!(
            folder.finish(),
            Err(RecorderError::UnfinishedVideo(_))
        ));
        assert_eq!(fs::read(folder.path("video.mp4")).unwrap(), video);
        assert!(!folder.path(&finished_name("video.mp4")).exists());
    }
}
