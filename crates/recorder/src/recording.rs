//! The files of one recording. Knows nothing about where the audio comes from.

mod recover;

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use clowdermeet_protocol::{
    AudioTrack, Gap, ParticipantId, RecordingId, RecordingManifest, RoomId, UnixMillis,
};

use crate::timeline::{SAMPLE_RATE, SLOT_SAMPLES, SLOTS_PER_SECOND};
use crate::wav::WavFile;

pub use recover::recover;

const MIXED_FILE: &str = "mixed.wav";
const MANIFEST_FILE: &str = "manifest.json";

pub struct Recording {
    dir: PathBuf,
    recording_id: RecordingId,
    room_id: RoomId,
    /// Sample 0. Until the clock starts this is only when the files were made.
    pub started_at: UnixMillis,
    /// Slots before this one are on disk and final.
    committed: u64,
    participants: Vec<Participant>,
    /// Whether somebody is there whom the manifest does not have yet.
    unnamed: bool,
    mixed: WavFile,
}

struct Participant {
    id: ParticipantId,
    name: String,
    file_name: String,
    file: WavFile,
    /// The slots from `committed` on that audio has arrived for.
    pending: Vec<Option<Slot>>,
    /// Where the first audio arrived.
    begin: Option<u64>,
    silence: Silence,
    gaps: Vec<Gap>,
}

/// Wider than the files, because one participant can have several tracks.
type Slot = Box<[i32; SLOT_SAMPLES]>;

impl Recording {
    /// Names `people` on the disk, so that they are known even if this program is killed right after the
    /// start.
    pub fn create(
        dir: PathBuf,
        recording_id: RecordingId,
        room_id: RoomId,
        people: impl IntoIterator<Item = (ParticipantId, String)>,
    ) -> io::Result<Self> {
        let mut recording = Self {
            mixed: WavFile::create(&dir.join(MIXED_FILE))?,
            dir,
            recording_id,
            room_id,
            started_at: SystemTime::now().into(),
            committed: 0,
            participants: Vec::new(),
            unnamed: false,
        };
        for (id, name) in people {
            recording.participant(id, name)?;
        }
        // Not a checkpoint: that waits for the disk once for every file, and they are all still empty.
        recording.save_manifest()?;
        // From now on it is there after a power failure too.
        if let Some(parent) = recording.dir.parent() {
            File::open(parent)?.sync_all()?;
        }
        Ok(recording)
    }

    /// Finds the file of a participant or begins one. Whoever comes back gets the same file again.
    pub fn participant(&mut self, id: ParticipantId, name: String) -> io::Result<usize> {
        if let Some(index) = self.participants.iter().position(|p| p.id == id) {
            self.participants[index].name = name;
            return Ok(index);
        }
        let file_name = participant_file(self.participants.len() + 1);
        self.participants.push(Participant {
            id,
            name,
            file: WavFile::create(&self.dir.join(&file_name))?,
            file_name,
            pending: Vec::new(),
            begin: None,
            silence: Silence::None,
            gaps: Vec::new(),
        });
        // Not written at once, because others may come at the same moment.
        self.unnamed = true;
        Ok(self.participants.len() - 1)
    }

    /// Adds one slot of audio. Tracks of the same participant are mixed.
    pub fn add(&mut self, participant: usize, slot: u64, samples: &[i16]) {
        let participant = &mut self.participants[participant];
        let Some(index) = slot.checked_sub(self.committed) else {
            return; // Too late, this part is already on disk.
        };
        let index = index as usize;
        if participant.pending.len() <= index {
            participant.pending.resize_with(index + 1, || None);
        }
        let sum = participant.pending[index].get_or_insert_with(|| Box::new([0; SLOT_SAMPLES]));
        for (sum, sample) in sum.iter_mut().zip(samples) {
            *sum += i32::from(*sample);
        }
        participant.begin.get_or_insert(slot);
    }

    /// Writes everything before slot `until` to the files. Missing audio becomes silence.
    pub fn commit(&mut self, until: u64) -> io::Result<()> {
        let written = self.write(until);
        if written.is_err() {
            // What was committed before is on disk, but players do not see it yet. To show it takes no
            // more space, so this works on a full disk too.
            let _ = self.checkpoint();
        }
        written
    }

    fn write(&mut self, until: u64) -> io::Result<()> {
        let count = until.saturating_sub(self.committed) as usize;
        if self.unnamed {
            // Nobody could tell after a crash whose audio it is.
            self.checkpoint()?;
        }
        let first_sample = self.committed * SLOT_SAMPLES as u64;
        let mut mix = vec![0; count * SLOT_SAMPLES];
        for participant in &mut self.participants {
            let arrived = count.min(participant.pending.len());
            let mut slots = participant.pending.drain(..arrived);
            let mut samples = Vec::with_capacity(arrived * SLOT_SAMPLES);
            for slot in self.committed..self.committed + count as u64 {
                let audio = slots.next().flatten();
                let state = match &audio {
                    None => SlotState::Missing,
                    Some(audio) if audio.iter().all(|sample| *sample == 0) => SlotState::Silent,
                    Some(_) => SlotState::Sound,
                };
                if participant.begin.is_some_and(|begin| slot >= begin) {
                    participant
                        .gaps
                        .extend(participant.silence.next(slot, state));
                }
                match audio {
                    Some(audio) => samples.extend(audio.iter().map(|sample| clip(*sample))),
                    None => samples.extend([0; SLOT_SAMPLES]),
                }
            }
            if samples.iter().any(|sample| *sample != 0) {
                participant.file.write(first_sample, &samples)?;
            }
            for (sum, sample) in mix.iter_mut().zip(&samples) {
                *sum += i32::from(*sample);
            }
        }
        if mix.iter().any(|sample| *sample != 0) {
            let mix: Vec<i16> = mix.into_iter().map(clip).collect();
            self.mixed.write(first_sample, &mix)?;
        }
        self.committed += count as u64;
        Ok(())
    }

    /// Makes all that is committed playable and brings the manifest up to date.
    pub fn checkpoint(&mut self) -> io::Result<RecordingManifest> {
        let duration_samples = self.committed * SLOT_SAMPLES as u64;
        let participants = self
            .participants
            .iter()
            .map(|participant| &participant.file);
        let mut done = Ok(());
        for file in std::iter::once(&self.mixed).chain(participants) {
            // The others too if one fails.
            done = done.and(file.set_length(duration_samples));
        }
        done?;
        self.save_manifest()
    }

    fn save_manifest(&mut self) -> io::Result<RecordingManifest> {
        let manifest = RecordingManifest {
            recording_id: self.recording_id.clone(),
            room_id: self.room_id.clone(),
            started_at: self.started_at,
            sample_rate: SAMPLE_RATE,
            duration_samples: self.committed * SLOT_SAMPLES as u64,
            participants: self.tracks(),
            mixed_file: MIXED_FILE.into(),
            videos: Vec::new(),
        };
        write_manifest(&self.dir, &manifest)?;
        self.unnamed = false;
        Ok(manifest)
    }

    fn tracks(&self) -> Vec<AudioTrack> {
        let track = |participant: &Participant| AudioTrack {
            participant_id: participant.id.clone(),
            display_name: participant.name.clone(),
            file: participant.file_name.clone(),
            offset_samples: participant.begin.unwrap_or(self.committed) * SLOT_SAMPLES as u64,
            gaps: (participant.gaps.iter().copied())
                .chain(participant.silence.gap(self.committed))
                .collect(),
        };
        self.participants.iter().map(track).collect()
    }
}

/// Not named after the participant, whose id could contain anything.
fn participant_file(number: usize) -> String {
    format!("participant-{number}.wav")
}

pub fn read_manifest(dir: &Path) -> io::Result<RecordingManifest> {
    Ok(serde_json::from_slice(&fs::read(dir.join(MANIFEST_FILE))?)?)
}

/// Renamed into place, so that neither a crash nor a power failure leaves half a manifest.
pub fn write_manifest(dir: &Path, manifest: &RecordingManifest) -> io::Result<()> {
    let new = dir.join("manifest.json.new");
    let mut file = File::create(&new)?;
    file.write_all(&serde_json::to_vec_pretty(manifest)?)?;
    file.sync_data()?;
    fs::rename(new, dir.join(MANIFEST_FILE))?;
    File::open(dir)?.sync_all()
}

fn clip(sample: i32) -> i16 {
    sample.clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SlotState {
    Sound,
    /// A track delivered exact zeros. WebRTC does so while nothing arrives from the participant,
    /// for example when muted, but also for fractions of a second when somebody is just quiet.
    Silent,
    /// No track delivered anything.
    Missing,
}

/// Finds the gaps of one participant.
#[derive(Clone, Copy, Debug)]
enum Silence {
    None,
    Since { slot: u64, any_missing: bool },
}

impl Silence {
    /// Returns the gap that ends with this slot, if one does.
    fn next(&mut self, slot: u64, state: SlotState) -> Option<Gap> {
        if state == SlotState::Sound {
            let gap = self.gap(slot);
            *self = Self::None;
            return gap;
        }
        let missing = state == SlotState::Missing;
        *self = match *self {
            Self::None => Self::Since {
                slot,
                any_missing: missing,
            },
            Self::Since { slot, any_missing } => Self::Since {
                slot,
                any_missing: any_missing || missing,
            },
        };
        None
    }

    /// The silence up to `end`, if it counts as a gap.
    fn gap(&self, end: u64) -> Option<Gap> {
        match *self {
            Self::Since { slot, any_missing } if any_missing || end - slot >= SLOTS_PER_SECOND => {
                Some(Gap {
                    start_sample: slot * SLOT_SAMPLES as u64,
                    length_samples: (end - slot) * SLOT_SAMPLES as u64,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording(dir: &Path) -> Recording {
        let id = RecordingId("rec1".into());
        Recording::create(dir.into(), id, RoomId("r1".into()), []).unwrap()
    }

    fn person(recording: &mut Recording, id: &str) -> usize {
        let id = ParticipantId(id.into());
        recording.participant(id, "参加者A".into()).unwrap()
    }

    fn say(recording: &mut Recording, who: usize, slots: std::ops::Range<u64>, value: i16) {
        for slot in slots {
            recording.add(who, slot, &[value; SLOT_SAMPLES]);
        }
    }

    /// One value per slot.
    fn read(dir: &Path, file: &str) -> Vec<i16> {
        let mut wav = hound::WavReader::open(dir.join(file)).unwrap();
        assert_eq!((wav.spec().channels, wav.spec().sample_rate), (1, 48_000));
        let samples: Vec<i16> = wav.samples().map(Result::unwrap).collect();
        assert_eq!(samples.len() % SLOT_SAMPLES, 0);
        let slots = samples.chunks(SLOT_SAMPLES);
        slots
            .map(|slot| {
                assert!(slot.iter().all(|sample| *sample == slot[0]));
                slot[0]
            })
            .collect()
    }

    fn slots(gap: &Gap) -> (u64, u64) {
        let per_slot = SLOT_SAMPLES as u64;
        (gap.start_sample / per_slot, gap.length_samples / per_slot)
    }

    #[test]
    fn everybody_gets_a_file_of_the_same_length_with_silence_where_they_were_away() {
        let dir = tempfile::tempdir().unwrap();
        let mut recording = recording(dir.path());
        let host = person(&mut recording, "host");
        say(&mut recording, host, 0..10, 100);
        recording.commit(4).unwrap();
        let late = person(&mut recording, "../late");
        say(&mut recording, late, 6..8, 7);
        recording.commit(10).unwrap();
        assert_eq!(person(&mut recording, "../late"), late);
        say(&mut recording, late, 11..12, 9);
        recording.commit(12).unwrap();
        let manifest = recording.checkpoint().unwrap();

        assert_eq!(
            read(dir.path(), "participant-1.wav"),
            [100, 100, 100, 100, 100, 100, 100, 100, 100, 100, 0, 0]
        );
        assert_eq!(
            read(dir.path(), "participant-2.wav"),
            [0, 0, 0, 0, 0, 0, 7, 7, 0, 0, 0, 9]
        );
        assert_eq!(
            read(dir.path(), "mixed.wav"),
            [100, 100, 100, 100, 100, 100, 107, 107, 100, 100, 0, 9]
        );
        assert_eq!(manifest.duration_samples, 12 * 480);
        let [host, late] = &manifest.participants[..] else {
            panic!("{manifest:?}")
        };
        assert_eq!(host.offset_samples, 0);
        assert_eq!(host.gaps.iter().map(slots).collect::<Vec<_>>(), [(10, 2)]);
        assert_eq!(late.offset_samples, 6 * 480);
        assert_eq!(late.gaps.iter().map(slots).collect::<Vec<_>>(), [(8, 3)]);
    }

    #[test]
    fn the_manifest_names_everybody_before_their_audio_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let mut recording = recording(dir.path());
        for (name, until) in [("host", 5), ("guest", 10)] {
            let index = person(&mut recording, name);
            say(&mut recording, index, until - 5..until, 100);
            recording.commit(until).unwrap();
            let manifest = read_manifest(dir.path()).unwrap();
            assert_eq!(manifest.participants.last().unwrap().participant_id.0, name);
        }
        // Also while it is too early to write any audio.
        person(&mut recording, "late");
        recording.commit(10).unwrap();
        assert_eq!(read_manifest(dir.path()).unwrap().participants.len(), 3);
    }

    #[test]
    fn several_tracks_of_one_person_are_mixed_and_loud_sums_do_not_wrap() {
        let dir = tempfile::tempdir().unwrap();
        let mut recording = recording(dir.path());
        let host = person(&mut recording, "host");
        say(&mut recording, host, 0..2, 30_000);
        say(&mut recording, host, 1..3, 20_000);
        recording.commit(3).unwrap();
        recording.checkpoint().unwrap();
        assert_eq!(
            read(dir.path(), "participant-1.wav"),
            [30_000, i16::MAX, 20_000]
        );
    }

    #[test]
    fn delivered_silence_is_a_gap_only_when_it_is_long() {
        let dir = tempfile::tempdir().unwrap();
        let mut recording = recording(dir.path());
        let host = person(&mut recording, "host");
        say(&mut recording, host, 0..10, 5);
        say(&mut recording, host, 10..50, 0);
        say(&mut recording, host, 50..60, 5);
        say(&mut recording, host, 60..200, 0);
        say(&mut recording, host, 200..210, 5);
        for until in 0..=210 {
            recording.commit(until).unwrap();
        }
        let manifest = recording.checkpoint().unwrap();
        let gaps: Vec<_> = manifest.participants[0].gaps.iter().map(slots).collect();
        assert_eq!(gaps, [(60, 140)]);
    }

    #[test]
    fn audio_for_a_part_that_is_already_written_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut recording = recording(dir.path());
        let host = person(&mut recording, "host");
        say(&mut recording, host, 0..3, 5);
        recording.commit(3).unwrap();
        say(&mut recording, host, 1..4, 1);
        recording.commit(4).unwrap();
        recording.checkpoint().unwrap();
        assert_eq!(read(dir.path(), "participant-1.wav"), [5, 5, 5, 1]);
    }

    #[test]
    fn when_the_disk_is_full_everything_committed_before_can_be_played() {
        let dir = tempfile::tempdir().unwrap();
        let mut recording = recording(dir.path());
        let host = person(&mut recording, "host");
        let guest = person(&mut recording, "guest");
        say(&mut recording, host, 0..10, 5);
        say(&mut recording, guest, 0..10, 7);
        recording.commit(8).unwrap();
        // A file that refuses every write.
        recording.participants[guest].file = WavFile::read_only(&dir.path().join("mixed.wav"));
        recording.commit(10).unwrap_err();

        assert_eq!(read(dir.path(), "participant-1.wav"), [5; 8]);
        assert_eq!(read(dir.path(), "mixed.wav"), [12; 8]);
    }

    #[test]
    fn without_a_proper_end_everything_up_to_the_last_checkpoint_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let mut recording = recording(dir.path());
        let host = person(&mut recording, "host");
        say(&mut recording, host, 0..10, 5);
        recording.commit(6).unwrap();
        recording.checkpoint().unwrap();
        recording.commit(8).unwrap();
        std::mem::forget(recording);

        assert_eq!(read(dir.path(), "participant-1.wav"), [5; 6]);
        assert_eq!(read(dir.path(), "mixed.wav"), [5; 6]);
        let manifest = fs::read(dir.path().join("manifest.json")).unwrap();
        let manifest: RecordingManifest = serde_json::from_slice(&manifest).unwrap();
        assert_eq!(manifest.duration_samples, 6 * 480);
        assert_eq!(manifest.participants.len(), 1);
    }
}
