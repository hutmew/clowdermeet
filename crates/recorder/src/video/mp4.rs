//! The MP4 file that Egress writes and the one that people get. All times are in samples of the audio
//! files.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Seek, SeekFrom, Write};
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::Path;

use mp4_atom::esds::{DecoderConfig, DecoderSpecific, EsDescriptor};
use mp4_atom::{
    AnySampleGroupEntry, Atom, Audio, Avc1, Co64, Codec, Ctts, CttsEntry, Dinf, Dref, Edts, Elst,
    ElstEntry, Encode, Esds, Ftyp, Hdlr, Header, Mdhd, Mdia, Minf, Moov, Mp4a, Mvhd, ReadAtom,
    ReadFrom, Sbgp, SbgpEntry, Sgpd, SgpdEntry, Smhd, Stbl, Stsc, StscEntry, Stsd, Stss, Stsz,
    StszSamples, Stts, SttsEntry, Tkhd, Trak, Url, Vmhd,
};

use super::h264;
use super::sound::{FRAME_SAMPLES, Sound};
use super::{Result, unfit};
use crate::timeline::SAMPLE_RATE;

/// Players load about this much at a time, so they find sound and pictures close together.
const CHUNK: i64 = SAMPLE_RATE as i64;

/// Says that each frame of sound needs the one before. Without it Apple's players take the file for an old
/// one, leave out 2112 samples more than the edit list says, and play the sound 44 ms early.
const ROLL: &[u8; 4] = b"roll";

/// The pictures in a file, in the order in which they are decoded.
pub struct Pictures {
    pub file: File,
    pub format: Avc1,
    pub list: Vec<Picture>,
}

pub struct Picture {
    pub offset: u64,
    pub bytes: usize,
    pub decode: i64,
    pub show: i64,
    pub key: bool,
}

impl Pictures {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let moov = index(&file)?;
        let track = (moov.trak.iter())
            .find(|track| track.mdia.minf.vmhd.is_some())
            .ok_or_else(|| unfit("there are no pictures"))?;
        let table = &track.mdia.minf.stbl;
        let Some(Codec::Avc1(format)) = table.stsd.codecs.first() else {
            return Err(unfit("the pictures are not H.264"));
        };
        let sizes = match &table.stsz.samples {
            StszSamples::Different { sizes } => sizes,
            StszSamples::Identical { .. } => return Err(unfit("all pictures have the same size")),
        };
        let mut offsets = offsets(table, sizes).into_iter();
        let mut durations = (table.stts.entries.iter())
            .flat_map(|run| std::iter::repeat_n(run.sample_delta, run.sample_count as usize));
        let mut delays = (table.ctts.iter().flat_map(|ctts| &ctts.entries))
            .flat_map(|run| std::iter::repeat_n(run.sample_offset, run.sample_count as usize));

        let edit = track
            .edts
            .as_ref()
            .and_then(|edits| edits.elst.as_ref()?.entries.last());
        let skipped = edit.and_then(|edit| edit.media_time).unwrap_or(0) as i64;

        let scale = i64::from(track.mdia.mdhd.timescale);
        let samples = |time: i64| time * i64::from(SAMPLE_RATE) / scale;
        let mut time = 0;
        let mut list = Vec::with_capacity(sizes.len());
        for &bytes in sizes {
            let (Some(offset), Some(duration)) = (offsets.next(), durations.next()) else {
                return Err(unfit("the index has holes"));
            };
            list.push(Picture {
                offset,
                bytes: bytes as usize,
                decode: samples(time - skipped),
                show: samples(time + delays.next().unwrap_or(0) - skipped),
                key: false,
            });
            time += i64::from(duration);
        }
        for number in table.stss.iter().flat_map(|keys| &keys.entries) {
            let picture = list.get_mut(*number as usize - 1);
            picture.ok_or_else(|| unfit("the index has holes"))?.key = true;
        }
        Ok(Self {
            file,
            format: format.clone(),
            list,
        })
    }

    pub fn read(&self, picture: &Picture) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; picture.bytes];
        self.file.read_exact_at(&mut bytes, picture.offset)?;
        Ok(bytes)
    }
}

fn index(file: &File) -> Result<Moov> {
    let mut file = BufReader::new(file);
    while let Some(header) = Option::<Header>::read_from(&mut file).map_err(unfit)? {
        if header.kind == Moov::KIND {
            return Moov::read_atom(&header, &mut file).map_err(unfit);
        }
        let size = header.size.ok_or_else(|| unfit("it was not finished"))?;
        file.seek_relative(size as i64)?;
    }
    Err(unfit("it has no index"))
}

fn offsets(table: &Stbl, sizes: &[u32]) -> Vec<u64> {
    let chunks: Vec<u64> = match (&table.co64, &table.stco) {
        (Some(co64), _) => co64.entries.clone(),
        (None, Some(stco)) => stco
            .entries
            .iter()
            .map(|offset| u64::from(*offset))
            .collect(),
        (None, None) => Vec::new(),
    };
    let runs = &table.stsc.entries;
    let mut run = 0;
    let mut sizes = sizes.iter();
    let mut offsets = Vec::with_capacity(sizes.len());
    for (chunk, mut offset) in (1..).zip(chunks) {
        if runs
            .get(run + 1)
            .is_some_and(|next| next.first_chunk <= chunk)
        {
            run += 1;
        }
        let count = runs.get(run).map_or(0, |run| run.samples_per_chunk);
        for size in sizes.by_ref().take(count as usize) {
            offsets.push(offset);
            offset += u64::from(*size);
        }
    }
    offsets
}

/// Writes the pictures of `source` with new times and with sound. The index comes first, so that a
/// player can begin before it has the whole file.
///
/// `source.list` already has the new times. The first picture and the sound begin at `begin`.
pub fn write(source: &Pictures, begin: i64, mut sound: Sound, path: &Path) -> Result<()> {
    let mut plan = Plan {
        format: h264::without_strip(&source.format)?,
        begin,
        pictures: &source.list,
        picture_sizes: source
            .list
            .iter()
            .map(|picture| picture.bytes as u32)
            .collect(),
        sound_delay: sound.delay(),
        sound_length: sound.length(),
        sound_sizes: vec![0; sound.frames()],
        chunks: Vec::new(),
    };
    for (size, picture) in plan.picture_sizes.iter_mut().zip(&source.list) {
        if picture.key {
            *size = h264::without_parameters(&source.read(picture)?).len() as u32;
        }
    }
    plan.divide();

    let ftyp = Ftyp {
        major_brand: b"isom".into(),
        minor_version: 0x200,
        compatible_brands: vec![
            b"isom".into(),
            b"iso2".into(),
            b"avc1".into(),
            b"mp41".into(),
        ],
    };
    let mut head = Vec::new();
    ftyp.encode(&mut head).map_err(unfit)?;
    let index_begins = head.len() as u64;
    // Its size does not depend on what is still missing, the sizes of the sound and the offsets.
    plan.index().encode(&mut head).map_err(unfit)?;
    let mdat_begins = head.len() as u64;
    head.extend(1u32.to_be_bytes());
    head.extend(b"mdat");
    head.extend([0; 8]);

    let mut file = BufWriter::with_capacity(1 << 20, File::create(path)?);
    file.write_all(&head)?;
    let mut at = head.len() as u64;
    for n in 0..plan.chunks.len() {
        let Chunk {
            pictures, frames, ..
        } = plan.chunks[n].clone();
        plan.chunks[n].pictures_at = at;
        for picture in &source.list[pictures] {
            let mut bytes = source.read(picture)?;
            if picture.key {
                bytes = h264::without_parameters(&bytes);
            }
            file.write_all(&bytes)?;
            at += bytes.len() as u64;
        }
        plan.chunks[n].frames_at = at;
        for frame in frames {
            let bytes = sound.next_frame()?;
            plan.sound_sizes[frame] = bytes.len() as u32;
            file.write_all(bytes)?;
            at += bytes.len() as u64;
        }
    }

    let mut index = Vec::new();
    plan.index().encode(&mut index).map_err(unfit)?;
    if index_begins + index.len() as u64 != mdat_begins {
        return Err(unfit("the index does not fit into its place"));
    }
    file.seek(SeekFrom::Start(index_begins))?;
    file.write_all(&index)?;
    file.seek(SeekFrom::Start(mdat_begins + 8))?;
    file.write_all(&(at - mdat_begins).to_be_bytes())?;
    file.into_inner()
        .map_err(|error| error.into_error())?
        .sync_all()?;
    Ok(())
}

/// Everything that the index of the new file says.
struct Plan<'a> {
    format: Avc1,
    begin: i64,
    pictures: &'a [Picture],
    picture_sizes: Vec<u32>,
    sound_delay: usize,
    sound_length: u64,
    sound_sizes: Vec<u32>,
    chunks: Vec<Chunk>,
}

/// About a second of pictures and then of sound.
#[derive(Clone)]
struct Chunk {
    pictures: Range<usize>,
    pictures_at: u64,
    frames: Range<usize>,
    frames_at: u64,
}

impl Plan<'_> {
    fn divide(&mut self) {
        let (mut picture, mut frame) = (0, 0);
        while picture < self.pictures.len() || frame < self.sound_sizes.len() {
            let end = (self.chunks.len() as i64 + 1) * CHUNK;
            let more = &self.pictures[picture..];
            let pictures = more.partition_point(|picture| picture.decode - self.begin < end);
            let frames = (end as usize / FRAME_SAMPLES).min(self.sound_sizes.len());
            self.chunks.push(Chunk {
                pictures: picture..picture + pictures,
                pictures_at: 0,
                frames: frame..frames,
                frames_at: 0,
            });
            (picture, frame) = (picture + pictures, frames);
        }
    }

    fn index(&self) -> Moov {
        let first = self.pictures[0].decode;
        let mut durations: Vec<i64> = self
            .pictures
            .windows(2)
            .map(|pair| pair[1].decode - pair[0].decode)
            .collect();
        durations.push(durations.last().copied().unwrap_or(CHUNK));
        let shown = self
            .pictures
            .iter()
            .map(|picture| picture.show)
            .max()
            .unwrap_or(first);
        let pictures_length = (shown - self.begin + durations[durations.len() - 1]) as u64;
        let delays = self
            .pictures
            .iter()
            .map(|picture| picture.show - picture.decode);
        let keys = (1..).zip(self.pictures).filter(|(_, picture)| picture.key);

        let mut visual = Track {
            id: 1,
            handler: b"vide",
            length: pictures_length,
            skipped: (self.begin - first) as u64,
            media_length: durations.iter().sum::<i64>() as u64,
            table: Stbl {
                stsd: Stsd {
                    codecs: vec![Codec::Avc1(self.format.clone())],
                },
                stts: Stts {
                    entries: runs(durations.into_iter())
                        .map(|(count, duration)| SttsEntry {
                            sample_count: count,
                            sample_delta: duration as u32,
                        })
                        .collect(),
                },
                ctts: Some(Ctts {
                    entries: runs(delays)
                        .map(|(sample_count, sample_offset)| CttsEntry {
                            sample_count,
                            sample_offset,
                        })
                        .collect(),
                }),
                stss: Some(Stss {
                    entries: keys.map(|(number, _)| number).collect(),
                }),
                ..self.table(&self.picture_sizes, |chunk| {
                    (chunk.pictures.len(), chunk.pictures_at)
                })
            },
        }
        .build();
        visual.tkhd.width = self.format.visual.width.into();
        visual.tkhd.height = self.format.visual.height.into();
        visual.mdia.minf.vmhd = Some(Vmhd::default());

        let mut audible = Track {
            id: 2,
            handler: b"soun",
            length: self.sound_length,
            skipped: self.sound_delay as u64,
            media_length: (self.sound_sizes.len() * FRAME_SAMPLES) as u64,
            table: Stbl {
                stsd: Stsd {
                    codecs: vec![Codec::Mp4a(aac())],
                },
                stts: Stts {
                    entries: vec![SttsEntry {
                        sample_count: self.sound_sizes.len() as u32,
                        sample_delta: FRAME_SAMPLES as u32,
                    }],
                },
                sgpd: vec![Sgpd {
                    grouping_type: ROLL.into(),
                    default_length: Some(2),
                    default_group_description_index: None,
                    static_group_description: false,
                    static_mapping: false,
                    essential: false,
                    entries: vec![SgpdEntry {
                        description_length: Some(2),
                        entry: AnySampleGroupEntry::UnknownGroupingType(
                            ROLL.into(),
                            (-1i16).to_be_bytes().to_vec(),
                        ),
                    }],
                }],
                sbgp: vec![Sbgp {
                    grouping_type: ROLL.into(),
                    grouping_type_parameter: None,
                    entries: vec![SbgpEntry {
                        sample_count: self.sound_sizes.len() as u32,
                        group_description_index: 1,
                    }],
                }],
                ..self.table(&self.sound_sizes, |chunk| {
                    (chunk.frames.len(), chunk.frames_at)
                })
            },
        }
        .build();
        audible.tkhd.volume = 1.into();
        audible.mdia.minf.smhd = Some(Smhd::default());

        Moov {
            mvhd: Mvhd {
                timescale: SAMPLE_RATE,
                duration: Some(pictures_length.max(self.sound_length)),
                rate: 1.into(),
                volume: 1.into(),
                next_track_id: 3,
                ..Default::default()
            },
            trak: vec![visual, audible],
            ..Default::default()
        }
    }

    fn table(&self, sizes: &[u32], of: impl Fn(&Chunk) -> (usize, u64)) -> Stbl {
        let chunks: Vec<_> = self
            .chunks
            .iter()
            .map(of)
            .filter(|(count, _)| *count > 0)
            .collect();
        let mut first_chunk = 1;
        let mut entries = Vec::new();
        for (length, count) in runs(chunks.iter().map(|(count, _)| *count)) {
            entries.push(StscEntry {
                first_chunk,
                samples_per_chunk: count as u32,
                sample_description_index: 1,
            });
            first_chunk += length;
        }
        Stbl {
            stsc: Stsc { entries },
            stsz: Stsz {
                samples: StszSamples::Different {
                    sizes: sizes.to_vec(),
                },
            },
            co64: Some(Co64 {
                entries: chunks.iter().map(|(_, offset)| *offset).collect(),
            }),
            ..Default::default()
        }
    }
}

struct Track {
    id: u32,
    handler: &'static [u8; 4],
    /// As it is played.
    length: u64,
    /// What decoders give out before the beginning.
    skipped: u64,
    media_length: u64,
    table: Stbl,
}

impl Track {
    fn build(self) -> Trak {
        Trak {
            tkhd: Tkhd {
                track_id: self.id,
                duration: Some(self.length),
                enabled: true,
                in_movie: true,
                ..Default::default()
            },
            edts: Some(Edts {
                elst: Some(Elst {
                    entries: vec![ElstEntry {
                        segment_duration: self.length,
                        media_time: Some(self.skipped),
                        media_rate: 1.into(),
                    }],
                }),
            }),
            mdia: Mdia {
                mdhd: Mdhd {
                    timescale: SAMPLE_RATE,
                    duration: Some(self.media_length),
                    language: "und".to_owned(),
                    ..Default::default()
                },
                hdlr: Hdlr {
                    handler: self.handler.into(),
                    name: String::new(),
                },
                minf: Minf {
                    dinf: Dinf {
                        dref: Dref {
                            entries: vec![Url::default().into()],
                        },
                    },
                    stbl: self.table,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

fn aac() -> Mp4a {
    Mp4a {
        audio: Audio {
            data_reference_index: 1,
            channel_count: 1,
            sample_size: 16,
            sample_rate: (SAMPLE_RATE as u16).into(),
        },
        esds: Esds {
            es_desc: EsDescriptor {
                dec_config: DecoderConfig {
                    object_type_indication: 0x40, // MPEG-4 audio
                    stream_type: 5,               // sound
                    max_bitrate: super::sound::BITS_PER_SECOND,
                    avg_bitrate: super::sound::BITS_PER_SECOND,
                    dec_specific: Some(DecoderSpecific {
                        profile: 2,    // AAC-LC
                        freq_index: 3, // 48 kHz
                        chan_conf: 1,
                        raw: Vec::new(),
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
        },
        btrt: None,
        taic: None,
    }
}

/// How often each value comes in a row.
fn runs<T: PartialEq + Copy>(values: impl Iterator<Item = T>) -> impl Iterator<Item = (u32, T)> {
    let mut runs: Vec<(u32, T)> = Vec::new();
    for value in values {
        match runs.last_mut() {
            Some((count, last)) if *last == value => *count += 1,
            _ => runs.push((1, value)),
        }
    }
    runs.into_iter()
}
