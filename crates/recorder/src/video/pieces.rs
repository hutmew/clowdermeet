//! The pieces of a few seconds, in the format MPEG-TS, that Egress writes beside a video. They are all that
//! there is of it if Egress could not finish it. Each begins with a key picture, and each may be cut.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use mp4_atom::{Avc1, Avcc, Visual};
use rust_h264::nal::{parse_annex_b, parse_sps_info};

use super::h264::{PICTURE_PARAMETERS, SEQUENCE_PARAMETERS};
use super::mp4::{Picture, Pictures};
use super::{Result, SECOND, unfit};

const PACKET: usize = 188;
const TICKS_PER_SECOND: i64 = 90_000;
/// Pictures come at least this often, or something is missing between them.
const LONGEST: i64 = SECOND / 10;
const KEY_PICTURE: u8 = 5;

/// Puts the pictures of all pieces into `store`, the way in which an MP4 file has them.
pub fn join(folder: &Path, mut store: File) -> Result<Pictures> {
    let mut paths: Vec<_> = fs::read_dir(folder)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "ts"))
        .collect();
    paths.sort_unstable();

    let mut format = None;
    let mut list: Vec<Picture> = Vec::new();
    let (mut offset, mut begin) = (0, None);
    for path in paths {
        for Unit {
            decode,
            show,
            bytes,
        } in units(&fs::read(path)?)
        {
            let begin = *begin.get_or_insert(decode);
            let samples = |ticks: i64| (ticks - begin) * SECOND / TICKS_PER_SECOND;
            let parts = split(&bytes);
            let has = |kind| parts.iter().find(|part| part[0] & 31 == kind);
            if let (None, Some(sequence), Some(picture)) =
                (&format, has(SEQUENCE_PARAMETERS), has(PICTURE_PARAMETERS))
            {
                format = Some(describe(sequence, picture)?);
            }
            let mut stored = Vec::with_capacity(bytes.len() + 4);
            for part in &parts {
                stored.extend((part.len() as u32).to_be_bytes());
                stored.extend(*part);
            }
            store.write_all(&stored)?;
            list.push(Picture {
                offset,
                bytes: stored.len(),
                decode: samples(decode),
                show: samples(show),
                key: has(KEY_PICTURE).is_some(),
            });
            offset += stored.len() as u64;
        }
    }
    // The last picture before a hole may itself be cut.
    let next: Vec<i64> = list.iter().skip(1).map(|picture| picture.decode).collect();
    let mut next = next.into_iter();
    list.retain(|picture| (next.next()).is_some_and(|next| next - picture.decode < LONGEST));
    Ok(Pictures {
        file: store,
        format: format.ok_or_else(|| unfit("there are no pieces of it"))?,
        list,
    })
}

struct Unit {
    /// In ticks.
    decode: i64,
    show: i64,
    /// One picture, with 0, 0, 1 before each of its parts.
    bytes: Vec<u8>,
}

/// The pictures in a piece, which has nothing else in it, up to where it was cut.
fn units(piece: &[u8]) -> Vec<Unit> {
    let mut units: Vec<Unit> = Vec::new();
    let mut stream = None;
    for packet in piece.as_chunks::<PACKET>().0 {
        if packet[0] != 0x47 {
            break;
        }
        let (begins, id) = (packet[1] & 0x40 != 0, [packet[1] & 0x1F, packet[2]]);
        let stuffing = match packet[3] & 0x20 {
            0 => 0,
            _ => 1 + usize::from(packet[4]),
        };
        let payload = packet.get(4 + stuffing..).unwrap_or_default();
        if begins && let Some(unit) = first_part(payload) {
            stream = Some(id);
            units.push(unit);
        } else if stream == Some(id)
            && let Some(unit) = units.last_mut()
        {
            unit.bytes.extend(payload);
        }
    }
    units
}

/// None if this is one of the tables that say what is in the piece.
fn first_part(payload: &[u8]) -> Option<Unit> {
    let ([0, 0, 1, 0xE0..=0xEF, _, _, _, times, length], rest) = payload.split_first_chunk()?
    else {
        return None;
    };
    let (header, picture) = rest.split_at_checked(usize::from(*length))?;
    let time = |at: usize| {
        let bytes = header.get(at..at + 5)?;
        let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(|n| i64::from(bytes[n]));
        Some((a >> 1 & 7) << 30 | b << 22 | (c >> 1) << 15 | d << 7 | e >> 1)
    };
    let show = time(0)?;
    Some(Unit {
        // Only there if it is different.
        decode: if times & 0x40 == 0 { show } else { time(5)? },
        show,
        bytes: picture.to_vec(),
    })
}

/// The parts between the marks 0, 0, 1. No part ends with a zero.
fn split(picture: &[u8]) -> Vec<&[u8]> {
    let mut parts = Vec::new();
    let mut rest = picture;
    while let Some(mark) = rest.windows(3).position(|bytes| bytes == [0, 0, 1]) {
        parts.push(&rest[..mark]);
        rest = &rest[mark + 3..];
    }
    parts.push(rest);
    let trimmed = parts.into_iter().map(|part| {
        let end = part
            .iter()
            .rposition(|byte| *byte != 0)
            .map_or(0, |n| n + 1);
        &part[..end]
    });
    trimmed.filter(|part| !part.is_empty()).collect()
}

fn describe(sequence: &[u8], picture: &[u8]) -> Result<Avc1> {
    let stream = [&[0, 0, 1], sequence].concat();
    let info = parse_annex_b(&stream).first().map(parse_sps_info);
    let info = info.and_then(|info| info.ok());
    let info = info.ok_or_else(|| unfit("the description of the pictures is broken"))?;
    Ok(Avc1 {
        visual: Visual {
            data_reference_index: 1,
            width: info.width as u16,
            height: info.height as u16,
            ..Default::default()
        },
        avcc: Avcc::new(sequence, picture).map_err(unfit)?,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All from one recording: the video and its pieces of 4 s.
    const WHOLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/pieces/whole.mp4");
    const PIECES: [&[u8]; 2] = [
        include_bytes!("../../tests/data/pieces/piece_00000.ts"),
        include_bytes!("../../tests/data/pieces/piece_00001.ts"),
    ];
    /// Between two pictures.
    const STEP: i64 = SECOND / 30;

    fn joined(pieces: &[&[u8]]) -> Result<Pictures> {
        let folder = tempfile::tempdir().unwrap();
        for (n, piece) in pieces.iter().enumerate() {
            fs::write(folder.path().join(format!("piece_{n:05}.ts")), piece).unwrap();
        }
        fs::write(folder.path().join("piece.m3u8"), "#EXTM3U").unwrap();
        join(folder.path(), tempfile::tempfile().unwrap())
    }

    /// What is decoded, without the marks between the pictures that only pieces have.
    fn content(video: &Pictures, picture: &Picture) -> Vec<Vec<u8>> {
        let bytes = video.read(picture).unwrap();
        let mut rest = &bytes[..];
        let mut parts = Vec::new();
        while let Some((length, after)) = rest.split_first_chunk() {
            let (part, after) = after.split_at(u32::from_be_bytes(*length) as usize);
            parts.push(part.to_vec());
            rest = after;
        }
        parts.retain(|part| part[0] & 31 != 9);
        parts
    }

    #[test]
    fn the_pieces_have_the_same_pictures_as_the_whole() {
        let whole = Pictures::open(Path::new(WHOLE)).unwrap();
        let pieces = joined(&PIECES).unwrap();
        assert_eq!(pieces.list.len(), whole.list.len() - 1, "but the last");
        assert_eq!(
            pieces.format.avcc.sequence_parameter_sets,
            whole.format.avcc.sequence_parameter_sets
        );
        assert_eq!(
            pieces.format.avcc.picture_parameter_sets,
            whole.format.avcc.picture_parameter_sets
        );
        let size = |video: &Pictures| (video.format.visual.width, video.format.visual.height);
        assert_eq!(size(&pieces), size(&whole));
        let first = whole.list[0].decode;
        for (piece, picture) in pieces.list.iter().zip(&whole.list) {
            assert_eq!(piece.key, picture.key);
            assert!((piece.decode - (picture.decode - first)).abs() < STEP / 10);
            assert!((piece.show - (picture.show - first)).abs() < STEP / 10);
            assert!(content(&pieces, piece) == content(&whole, picture));
        }
    }

    #[test]
    fn a_piece_that_was_cut_costs_only_what_was_cut() {
        let [first, second] = PIECES;
        let contents = |pieces: &[&[u8]]| -> Vec<_> {
            let video = joined(pieces).unwrap();
            assert!(video.list[0].key);
            let content = |picture| content(&video, picture);
            video.list.iter().map(content).collect()
        };
        let all = contents(&PIECES);
        let after = contents(&[second]).len();
        for (cut, most_is_left) in [
            (0, false),
            (100, false),
            (PACKET, false),
            (first.len() - PACKET, true),
        ] {
            // Cut off, or with zeros in the place of what was not written.
            let mut zeros = first.to_vec();
            zeros[cut..].fill(0);
            for first in [&first[..cut], &zeros] {
                let left = contents(&[first, second]);
                let before = left.len() - after;
                assert_eq!(before > 100, most_is_left, "{cut}: {before}");
                assert!(left[..before] == all[..before], "{cut}");
                assert!(left[before..] == all[all.len() - after..], "{cut}");
            }
        }
        let left = contents(&[first, &second[..second.len() / 2]]);
        assert!(left.len() > all.len() - after && left[..] == all[..left.len()]);
        assert!(joined(&[]).is_err());
        assert!(joined(&[&first[..PACKET]]).is_err());
    }
}
