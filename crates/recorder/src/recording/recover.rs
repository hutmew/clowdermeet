//! Takes up the files of a recorder that could not finish them, because it was killed or the power failed.

use std::io;
use std::path::Path;

use clowdermeet_protocol::{
    AudioTrack, ParticipantId, RecordingId, RecordingManifest, RoomId, UnixMillis,
};

use super::{MIXED_FILE, Participant, Recording, Silence, participant_file, read_manifest};
use crate::timeline::{SAMPLE_RATE, SLOT_SAMPLES, SLOTS_PER_SECOND};
use crate::wav::WavFile;

/// So much is read at a time. All of a recording is only read if its manifest is gone.
const CHUNK_SLOTS: u64 = 10 * SLOTS_PER_SECOND;
const SLOT: u64 = SLOT_SAMPLES as u64;

/// Makes playable whatever was written, up to the last sample of the longest file, and returns the manifest.
/// Files that end earlier get silence and a gap.
///
/// The ids and the time are for a recording whose manifest cannot be read. Its files are all there then, but
/// nobody knows whose they are.
pub fn recover(
    dir: &Path,
    recording_id: RecordingId,
    room_id: RoomId,
    started_at: UnixMillis,
) -> io::Result<RecordingManifest> {
    let known = read_manifest(dir);
    // Videos are only added when everything is finished.
    if matches!(&known, Ok(known) if !known.videos.is_empty()) {
        return known;
    }
    let known = known.unwrap_or_else(|_| RecordingManifest {
        recording_id,
        room_id,
        started_at,
        sample_rate: SAMPLE_RATE,
        duration_samples: 0,
        participants: Vec::new(),
        mixed_file: MIXED_FILE.into(),
        videos: Vec::new(),
    });

    let mixed = WavFile::reopen(&dir.join(MIXED_FILE))?;
    let mut whole = known.duration_samples.min(mixed.samples()?);
    let mut longest = mixed.samples()?;
    let mut tracks = Vec::new();
    for track in known.participants {
        let file = WavFile::reopen(&dir.join(&track.file))?;
        whole = whole.min(file.samples()?);
        tracks.push((track, file));
    }
    for number in tracks.len() + 1.. {
        let name = participant_file(number);
        if !dir.join(&name).exists() {
            break;
        }
        let file = WavFile::reopen(&dir.join(&name))?;
        let track = AudioTrack {
            participant_id: ParticipantId(format!("unknown-{number}")),
            display_name: format!("参加者{number}"),
            file: name,
            offset_samples: known.duration_samples,
            gaps: Vec::new(),
        };
        tracks.push((track, file));
    }
    for (_, file) in &tracks {
        longest = longest.max(file.samples()?);
    }

    // Up to here everything is as the manifest says. The rest is found out from the files.
    let begin = whole / SLOT;
    let end = longest.div_ceil(SLOT);
    let mut recording = Recording {
        dir: dir.into(),
        recording_id: known.recording_id,
        room_id: known.room_id,
        started_at: known.started_at,
        committed: begin,
        participants: (tracks.into_iter())
            .map(|(track, file)| reopened(track, file, begin))
            .collect(),
        unnamed: false,
        mixed,
    };
    while recording.committed < end {
        let first_sample = recording.committed * SLOT;
        let until = (recording.committed + CHUNK_SLOTS).min(end);
        let count = ((until - recording.committed) * SLOT) as usize;
        for index in 0..recording.participants.len() {
            let samples = recording.participants[index]
                .file
                .read(first_sample, count)?;
            for (slot, samples) in (recording.committed..).zip(samples.chunks(SLOT_SAMPLES)) {
                if samples.iter().any(|sample| *sample != 0) {
                    recording.add(index, slot, samples);
                }
            }
        }
        // The mix is made again only where there is none: it has what is missing in a file that was cut.
        let mixed = recording.mixed.read(first_sample, count)?;
        recording.commit(until)?;
        recording.mixed.write(first_sample, &mixed)?;
    }
    recording.checkpoint()
}

/// As it was when `begin` slots were on disk.
fn reopened(track: AudioTrack, file: WavFile, begin: u64) -> Participant {
    let mut gaps = track.gaps;
    gaps.retain(|gap| gap.start_sample < begin * SLOT);
    let open = gaps.pop_if(|gap| gap.start_sample + gap.length_samples >= begin * SLOT);
    Participant {
        id: track.participant_id,
        name: track.display_name,
        file_name: track.file,
        file,
        pending: Vec::new(),
        begin: Some(track.offset_samples / SLOT).filter(|slot| *slot < begin),
        silence: open.map_or(Silence::None, |gap| Silence::Since {
            slot: gap.start_sample / SLOT,
            any_missing: true,
        }),
        gaps,
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::path::PathBuf;

    use clowdermeet_protocol::Gap;

    use super::*;

    const HOST: &str = "participant-1.wav";
    const GUEST: &str = "participant-2.wav";
    const MANIFEST: &str = "manifest.json";
    /// How far the manifest goes, and how far the files do.
    const CHECKPOINT: u64 = 200;
    const END: u64 = 330;

    /// What is left when a recorder is killed: the host talks all the time, the guest comes later, is away
    /// for a while before and after the checkpoint, and is silent at the end.
    fn killed() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let ids = (RecordingId("rec1".into()), RoomId("r1".into()));
        let people = ["host", "guest"].map(|name| (ParticipantId(name.into()), name.into()));
        let mut recording = Recording::create(dir.path().into(), ids.0, ids.1, people).unwrap();
        recording.started_at = UnixMillis(1_000);
        let (host, guest) = (0, 1);
        for slot in 0..END {
            let loudness = 100 + slot as i16;
            recording.add(host, slot, &[loudness; SLOT_SAMPLES]);
            if matches!(slot, 50..100 | 120..180 | 230..300) {
                recording.add(guest, slot, &[-3 * loudness; SLOT_SAMPLES]);
            }
        }
        for until in (0..=END).step_by(10) {
            recording.commit(until).unwrap();
            if until == CHECKPOINT {
                recording.checkpoint().unwrap();
            }
        }
        dir
    }

    fn recover_again(dir: &Path) -> RecordingManifest {
        let ids = (RecordingId("other".into()), RoomId("r2".into()));
        recover(dir, ids.0, ids.1, UnixMillis(2_000)).unwrap()
    }

    fn read(path: PathBuf) -> Vec<i16> {
        let mut wav = hound::WavReader::open(path).unwrap();
        wav.samples().map(Result::unwrap).collect()
    }

    fn slots(gaps: &[Gap]) -> Vec<(u64, u64)> {
        let slots = |gap: &Gap| (gap.start_sample / SLOT, gap.length_samples / SLOT);
        gaps.iter().map(slots).collect()
    }

    #[test]
    fn everything_that_was_written_can_be_played() {
        let dir = killed();
        let manifest = recover_again(dir.path());
        assert_eq!(manifest.recording_id.0, "rec1");
        assert_eq!(manifest.started_at, UnixMillis(1_000));
        assert_eq!(manifest.duration_samples, END * SLOT);
        let [host, guest] = &manifest.participants[..] else {
            panic!("{manifest:?}")
        };
        assert_eq!((host.offset_samples, &host.gaps[..]), (0, &[][..]));
        assert_eq!(guest.offset_samples, 50 * SLOT);
        assert_eq!(slots(&guest.gaps), [(100, 20), (180, 50), (300, 30)]);

        let (host, guest) = (read(dir.path().join(HOST)), read(dir.path().join(GUEST)));
        let mixed = read(dir.path().join(MIXED_FILE));
        for files in [&host, &guest, &mixed] {
            assert_eq!(files.len() as u64, END * SLOT);
        }
        let last = (END * SLOT) as usize - 1;
        assert_eq!((host[last], guest[last], mixed[last]), (429, 0, 429));
        let sum = |n: usize| host[n] + guest[n];
        assert!((0..=last).all(|n| mixed[n] == sum(n)));
        assert_eq!(recover_again(dir.path()), manifest, "it can be done again");
    }

    #[test]
    fn whoever_was_there_at_the_start_has_a_name_even_if_nothing_was_written() {
        let dir = tempfile::tempdir().unwrap();
        let ids = (RecordingId("rec1".into()), RoomId("r1".into()));
        let people = ["参加者A", "参加者B"].map(|name| (ParticipantId(name.into()), name.into()));
        Recording::create(dir.path().into(), ids.0, ids.1, people).unwrap();
        let manifest = recover_again(dir.path());
        assert_eq!(manifest.recording_id.0, "rec1");
        assert_eq!(manifest.duration_samples, 0);
        let tracks = manifest.participants.iter();
        let names = tracks.map(|track| (&*track.file, &*track.display_name));
        assert_eq!(
            names.collect::<Vec<_>>(),
            [(HOST, "参加者A"), (GUEST, "参加者B")]
        );
    }

    #[test]
    fn somebody_who_has_not_said_anything_yet_begins_with_the_first_word() {
        let dir = killed();
        let mut before = read_manifest(dir.path()).unwrap();
        before.participants[1].offset_samples = CHECKPOINT * SLOT;
        before.participants[1].gaps.clear();
        super::super::write_manifest(dir.path(), &before).unwrap();
        let guest = &recover_again(dir.path()).participants[1];
        assert_eq!(guest.offset_samples, 230 * SLOT);
        assert_eq!(slots(&guest.gaps), [(300, 30)]);
    }

    /// As a power failure may leave it.
    #[test]
    fn a_file_that_was_cut_anywhere_costs_only_what_was_cut() {
        let whole = killed();
        recover_again(whole.path());
        let reference = |name: &str| read(whole.path().join(name));
        let originals = [HOST, GUEST, MIXED_FILE].map(|name| (name, reference(name)));
        let place = |slot: u64| 44 + slot * SLOT * 2;
        let places = [
            0,
            1,
            43,
            44,
            45,
            place(60) + 7,
            place(CHECKPOINT) - 1,
            place(CHECKPOINT),
            place(250) + 333,
        ];
        for cut in [HOST, GUEST, MIXED_FILE] {
            for bytes in places {
                let dir = killed();
                let file = File::options().write(true).open(dir.path().join(cut));
                file.unwrap().set_len(bytes).unwrap();
                let manifest = recover_again(dir.path());
                assert_eq!(manifest.duration_samples, END * SLOT, "{cut} {bytes}");
                let left = (bytes.saturating_sub(44) / 2) as usize;
                for (name, original) in &originals {
                    let samples = read(dir.path().join(name));
                    assert_eq!(samples.len(), original.len(), "{cut} {bytes} {name}");
                    // The mix can be made again. The others are silent from the cut on.
                    let same = match *name == cut && cut != MIXED_FILE {
                        true => left,
                        false => original.len(),
                    };
                    assert!(samples[..same] == original[..same], "{cut} {bytes} {name}");
                    assert!(samples[same..].iter().all(|sample| *sample == 0));
                }
                let index = [HOST, GUEST].iter().position(|name| *name == cut);
                let Some(track) = index.map(|index| &manifest.participants[index]) else {
                    continue;
                };
                let heard = read(dir.path().join(cut));
                let gap_at = |n: u64| {
                    (track.gaps.iter()).any(|gap| {
                        (gap.start_sample..gap.start_sample + gap.length_samples).contains(&n)
                    })
                };
                for slot in 0..END {
                    let first = slot * SLOT;
                    let sound = heard[first as usize..][..SLOT_SAMPLES]
                        .iter()
                        .any(|s| *s != 0);
                    let declared = first < track.offset_samples || gap_at(first);
                    assert_eq!(sound, !declared, "{cut} {bytes} slot {slot}");
                }
            }
        }
    }

    #[test]
    fn without_a_manifest_the_files_are_there_all_the_same() {
        for left in [
            None,
            Some(""),
            Some("{\n  \"recording_id\": \"rec1\",\n  \"roo"),
        ] {
            let dir = killed();
            match left {
                None => fs::remove_file(dir.path().join(MANIFEST)).unwrap(),
                Some(left) => fs::write(dir.path().join(MANIFEST), left).unwrap(),
            }
            let manifest = recover_again(dir.path());
            assert_eq!(manifest.recording_id.0, "other");
            assert_eq!(manifest.started_at, UnixMillis(2_000));
            assert_eq!(manifest.duration_samples, END * SLOT);
            let [host, guest] = &manifest.participants[..] else {
                panic!("{manifest:?}")
            };
            assert_eq!((&*host.file, &*host.display_name), (HOST, "参加者1"));
            assert_eq!((&*guest.file, &*guest.display_name), (GUEST, "参加者2"));
            assert_eq!(guest.offset_samples, 50 * SLOT);
            assert_eq!(slots(&guest.gaps), [(100, 20), (180, 50), (300, 30)]);
            assert_eq!(read(dir.path().join(HOST)).len() as u64, END * SLOT);
        }
    }
}
