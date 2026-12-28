use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::FileExt;
use std::path::Path;

use crate::timeline::SAMPLE_RATE;

const HEADER_BYTES: u64 = 44;
const BYTES_PER_SAMPLE: u64 = 2;

/// A mono 16-bit WAV file that is written by position. What is never written reads as silence, so a
/// person who joins after hours costs nothing.
///
/// Nothing is buffered here, so a crash of the process loses no audio that was written. Players
/// see the length of the last `set_length`.
#[derive(Debug)]
pub struct WavFile {
    file: File,
}

impl WavFile {
    pub fn create(path: &Path) -> io::Result<Self> {
        let file = File::create(path)?;
        file.write_all_at(&header(0), 0)?;
        Ok(Self { file })
    }

    /// Leaves what is there as it is, even if it is not a whole WAV file.
    pub fn reopen(path: &Path) -> io::Result<Self> {
        let mut options = File::options();
        let options = options.read(true).write(true).create(true).truncate(false);
        let file = options.open(path)?;
        // But for half a sample at the end.
        let bytes = file.metadata()?.len();
        file.set_len(bytes - bytes % BYTES_PER_SAMPLE)?;
        Ok(Self { file })
    }

    /// How many samples there really are, whatever the header says.
    pub fn samples(&self) -> io::Result<u64> {
        let bytes = self.file.metadata()?.len().saturating_sub(HEADER_BYTES);
        Ok(bytes / BYTES_PER_SAMPLE)
    }

    pub fn read(&self, first_sample: u64, count: usize) -> io::Result<Vec<i16>> {
        read(&self.file, first_sample, count)
    }

    #[cfg(test)]
    pub fn read_only(path: &Path) -> Self {
        Self {
            file: File::open(path).unwrap(),
        }
    }

    pub fn write(&self, first_sample: u64, samples: &[i16]) -> io::Result<()> {
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.file
            .write_all_at(&bytes, HEADER_BYTES + first_sample * BYTES_PER_SAMPLE)
    }

    /// Makes the first `samples` samples playable and safe against a power failure.
    pub fn set_length(&self, samples: u64) -> io::Result<()> {
        self.file
            .set_len(HEADER_BYTES + samples * BYTES_PER_SAMPLE)?;
        self.file.write_all_at(&header(samples), 0)?;
        self.file.sync_data()
    }
}

/// Reads from a file that `WavFile` has written. Returns fewer samples at its end.
pub fn read(mut file: &File, first_sample: u64, count: usize) -> io::Result<Vec<i16>> {
    file.seek(SeekFrom::Start(
        HEADER_BYTES + first_sample * BYTES_PER_SAMPLE,
    ))?;
    let mut bytes = Vec::new();
    file.take(count as u64 * BYTES_PER_SAMPLE)
        .read_to_end(&mut bytes)?;
    let (samples, _) = bytes.as_chunks();
    Ok(samples.iter().map(|b| i16::from_le_bytes(*b)).collect())
}

/// One of the audio files of a recording, for reading. Everything in it is counted in samples of the recording, so the
/// same place is the same number in all files of a recording. There are `RecordingManifest::sample_rate` in a second.
///
/// It reads what is really there, also while the recorder still writes, and whatever the header says after a crash.
#[derive(Debug)]
pub struct AudioFile {
    file: File,
}

impl AudioFile {
    /// An error if it is not there, or not a file that the recorder has written.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let mut beginning = [0; HEADER_BYTES as usize];
        file.read_exact_at(&mut beginning, 0)?;
        // The two lengths in a header are the only things that differ from file to file.
        let expected = header(0);
        let is_ours = [0..4, 8..40]
            .into_iter()
            .all(|part| beginning[part.clone()] == expected[part]);
        if !is_ours {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "this is no audio file of the recorder",
            ));
        }
        Ok(Self { file })
    }

    pub fn samples(&self) -> io::Result<u64> {
        let bytes = self.file.metadata()?.len().saturating_sub(HEADER_BYTES);
        Ok(bytes / BYTES_PER_SAMPLE)
    }

    /// Gives fewer samples at the end of the file, and none behind it. Several threads can read from one `AudioFile` at the
    /// same time.
    pub fn read(&self, first: u64, count: usize) -> io::Result<Vec<i16>> {
        let left = self.samples()?.saturating_sub(first);
        let count = left.min(count as u64) as usize;
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut bytes = vec![0; count * BYTES_PER_SAMPLE as usize];
        self.file
            .read_exact_at(&mut bytes, HEADER_BYTES + first * BYTES_PER_SAMPLE)?;
        let (samples, _) = bytes.as_chunks();
        Ok(samples.iter().map(|b| i16::from_le_bytes(*b)).collect())
    }
}

fn header(samples: u64) -> Vec<u8> {
    // WAV cannot say more than 4 GiB, which is 12 hours. The audio beyond that is still written.
    let size = |bytes: u64| u32::try_from(bytes).unwrap_or(u32::MAX).to_le_bytes();
    let data_bytes = samples * BYTES_PER_SAMPLE;

    let mut header = Vec::with_capacity(HEADER_BYTES as usize);
    header.extend(b"RIFF");
    header.extend(size(HEADER_BYTES - 8 + data_bytes));
    header.extend(b"WAVEfmt ");
    header.extend(16u32.to_le_bytes());
    header.extend(1u16.to_le_bytes()); // PCM
    header.extend(1u16.to_le_bytes()); // channels
    header.extend(SAMPLE_RATE.to_le_bytes());
    header.extend((SAMPLE_RATE * BYTES_PER_SAMPLE as u32).to_le_bytes());
    header.extend((BYTES_PER_SAMPLE as u16).to_le_bytes());
    header.extend((8 * BYTES_PER_SAMPLE as u16).to_le_bytes());
    header.extend(b"data");
    header.extend(size(data_bytes));
    header
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_beyond_the_limit_of_wav_keeps_the_audio() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.wav");
        let wav = WavFile::create(&path).unwrap();
        let thirteen_hours = 13 * 3600 * u64::from(SAMPLE_RATE);
        wav.write(thirteen_hours - 2, &[1, -2]).unwrap();
        wav.set_length(thirteen_hours).unwrap();

        let file = File::open(&path).unwrap();
        assert_eq!(file.metadata().unwrap().len(), 44 + 2 * thirteen_hours);
        let (mut size, mut end) = ([0; 4], [0; 4]);
        file.read_exact_at(&mut size, 40).unwrap();
        file.read_exact_at(&mut end, 44 + 2 * (thirteen_hours - 2))
            .unwrap();
        assert_eq!(size, [0xFF; 4]);
        assert_eq!(end, [1, 0, 0xFE, 0xFF]);

        let audio = AudioFile::open(&path).unwrap();
        assert_eq!(audio.samples().unwrap(), thirteen_hours);
        assert_eq!(audio.read(thirteen_hours - 3, 9).unwrap(), [0, 1, -2]);
    }

    #[test]
    fn an_audio_file_gives_what_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p1.wav");
        let wav = WavFile::create(&path).unwrap();
        wav.write(2, &[1, -2, i16::MAX, i16::MIN]).unwrap();
        // The header still says that there is nothing, as after a crash.
        let audio = AudioFile::open(&path).unwrap();
        assert_eq!(audio.samples().unwrap(), 6);
        assert_eq!(audio.read(0, 4).unwrap(), [0, 0, 1, -2]);
        assert_eq!(audio.read(4, 100).unwrap(), [i16::MAX, i16::MIN]);
        assert!(audio.read(6, 1).unwrap().is_empty());
        assert!(audio.read(u64::MAX, usize::MAX).unwrap().is_empty());

        // Written on, and broken off in the middle of a sample.
        wav.write(6, &[7]).unwrap();
        assert_eq!(audio.read(6, 9).unwrap(), [7]);
        let file = File::options().append(true).open(&path).unwrap();
        file.set_len(44 + 2 * 7 + 1).unwrap();
        assert_eq!(audio.samples().unwrap(), 7);
        assert_eq!(audio.read(5, 9).unwrap(), [i16::MIN, 7]);
    }

    #[test]
    fn what_the_recorder_has_not_written_is_no_audio_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p1.wav");
        assert_eq!(
            AudioFile::open(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let whole = header(3);
        // With two channels, and with another number of samples in a second.
        let (mut stereo, mut slower) = (whole.clone(), whole.clone());
        stereo[22] = 2;
        slower[24..28].copy_from_slice(&16_000u32.to_le_bytes());
        for bytes in [b"RIFF".to_vec(), vec![0; 100], stereo, slower] {
            std::fs::write(&path, bytes).unwrap();
            assert!(AudioFile::open(&path).is_err());
        }
        std::fs::write(&path, whole).unwrap();
        assert_eq!(AudioFile::open(&path).unwrap().samples().unwrap(), 0);
    }
}
