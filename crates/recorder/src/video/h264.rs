//! The little that has to be known about H.264 to cut the strip off without encoding again.

use mp4_atom::Avc1;

use super::{Result, strip, unfit};

/// Says how large the picture is and what of it is shown.
pub const SEQUENCE_PARAMETERS: u8 = 7;
pub const PICTURE_PARAMETERS: u8 = 8;

/// The description of the pictures, changed so that players do not show the strip.
pub fn without_strip(format: &Avc1) -> Result<Avc1> {
    let mut format = format.clone();
    for parameters in &mut format.avcc.sequence_parameter_sets {
        *parameters = cut_bottom(parameters, strip::HEIGHT)
            .ok_or_else(|| unfit("the description of the pictures is unusual"))?;
    }
    format.visual.height -= strip::HEIGHT as u16;
    Ok(format)
}

/// Egress repeats the parameters in every key picture. Those would show the strip again.
pub fn without_parameters(picture: &[u8]) -> Vec<u8> {
    let mut kept = Vec::with_capacity(picture.len());
    let mut rest = picture;
    while let Some((length, after)) = rest.split_first_chunk::<4>() {
        let unit = (u32::from_be_bytes(*length) as usize).min(after.len());
        let kind = after.first().map_or(0, |byte| byte & 31);
        if kind != SEQUENCE_PARAMETERS && kind != PICTURE_PARAMETERS {
            kept.extend(&rest[..4 + unit]);
        }
        rest = &after[unit..];
    }
    kept
}

/// Takes `rows` from the bottom of what is shown. Knows only the kind of parameters that x264 writes
/// for the main profile, and nothing that is cut already.
fn cut_bottom(parameters: &[u8], rows: usize) -> Option<Vec<u8>> {
    let mut from = Bits::new(unescape(parameters));
    let mut to = Bits::new(Vec::new());
    to.put(from.take(8)?, 8);
    let profile = from.take(8)?;
    if profile >= 100 {
        return None; // Has more fields.
    }
    to.put(profile, 8);
    to.put(from.take(16)?, 16);
    let copy = |from: &mut Bits, to: &mut Bits| {
        let value = from.take_number()?;
        to.put_number(value);
        Some(value)
    };
    copy(&mut from, &mut to)?; // id
    copy(&mut from, &mut to)?; // frame numbers
    // How the order of the pictures is written.
    match copy(&mut from, &mut to)? {
        0 => {
            copy(&mut from, &mut to)?;
        }
        1 => return None,
        _ => {}
    }
    copy(&mut from, &mut to)?; // reference frames
    to.put(from.take(1)?, 1);
    copy(&mut from, &mut to)?; // width
    copy(&mut from, &mut to)?; // height
    let progressive = from.take(1)?;
    to.put(progressive, 1);
    if progressive == 0 {
        return None;
    }
    to.put(from.take(1)?, 1);
    if from.take(1)? == 1 {
        return None;
    }
    to.put(1, 1);
    for cut in [0, 0, 0, rows as u32 / 2] {
        to.put_number(cut); // left, right, top, bottom
    }
    // The rest without the closing bit, which has to be at the end of the last byte again.
    let end = from.bytes.len() * 8 - from.bytes.last()?.trailing_zeros() as usize - 1;
    while from.at < end {
        to.put(from.take(1)?, 1);
    }
    to.put(1, 1);
    Some(escape(&to.bytes))
}

struct Bits {
    bytes: Vec<u8>,
    at: usize,
}

impl Bits {
    fn new(bytes: Vec<u8>) -> Self {
        Self { bytes, at: 0 }
    }

    fn take(&mut self, count: usize) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.bytes.get(self.at / 8)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }

    /// Exp-Golomb code.
    fn take_number(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.take(1)? == 0 {
            zeros += 1;
        }
        Some((1 << zeros) - 1 + self.take(zeros)?)
    }

    fn put(&mut self, value: u32, count: usize) {
        for n in (0..count).rev() {
            if self.at.is_multiple_of(8) {
                self.bytes.push(0);
            }
            self.bytes[self.at / 8] |= ((value >> n & 1) as u8) << (7 - self.at % 8);
            self.at += 1;
        }
    }

    fn put_number(&mut self, value: u32) {
        let bits = (value + 1).ilog2() as usize;
        self.put(0, bits);
        self.put(value + 1, bits + 1);
    }
}

/// Three bytes that look like the beginning of something else have a 3 before the last one.
fn unescape(bytes: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(bytes.len());
    let mut zeros = 0;
    for &byte in bytes {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        plain.push(byte);
    }
    plain
}

fn escape(bytes: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(bytes.len() + 4);
    let mut zeros = 0;
    for &byte in bytes {
        if zeros >= 2 && byte <= 3 {
            escaped.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        escaped.push(byte);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use rust_h264::nal::{parse_annex_b, parse_sps_info};

    use super::*;

    /// Written by Egress for 1280x736.
    const PARAMETERS: &[u8] = &[
        0x67, 0x4d, 0x40, 0x20, 0xec, 0xa0, 0x28, 0x02, 0xed, 0x80, 0xb5, 0x01, 0x01, 0x01, 0x40,
        0x00, 0x00, 0x03, 0x00, 0x40, 0x00, 0x00, 0x0f, 0x23, 0xc6, 0x0c, 0x65, 0x80,
    ];

    fn size(parameters: &[u8]) -> (u32, u32) {
        let stream = [&[0, 0, 1], parameters].concat();
        let info = parse_sps_info(&parse_annex_b(&stream)[0]).unwrap();
        assert_eq!((info.coded_width, info.coded_height), (1280, 736));
        (info.width, info.height)
    }

    #[test]
    fn the_strip_is_cut_off_and_everything_else_stays() {
        assert_eq!(size(PARAMETERS), (1280, 736));
        let cut = cut_bottom(PARAMETERS, 16).unwrap();
        assert_eq!(size(&cut), (1280, 720));
        assert_eq!(cut_bottom(&cut, 16), None);
        // The colours and the timing come after what was changed.
        let info = |parameters: &[u8]| {
            let stream = [&[0, 0, 1], parameters].concat();
            let info = parse_sps_info(&parse_annex_b(&stream)[0]).unwrap();
            (
                info.primaries,
                info.transfer,
                info.matrix,
                info.max_reorder_frames,
            )
        };
        assert_eq!(info(&cut), info(PARAMETERS));
    }

    #[test]
    fn only_the_parameters_are_taken_out_of_a_picture() {
        let units: [&[u8]; 5] = [&[9, 16], &[0x67, 1], &[0x68], &[6, 5, 5], &[0x65, 1, 2]];
        let join = |units: &[&[u8]]| -> Vec<u8> {
            let with_length = |unit: &&[u8]| [&(unit.len() as u32).to_be_bytes(), *unit].concat();
            units.iter().flat_map(with_length).collect()
        };
        let kept = join(&[units[0], units[3], units[4]]);
        assert_eq!(without_parameters(&join(&units)), kept);
    }

    #[test]
    fn escaping_is_undone() {
        let plain = [0, 0, 1, 0, 0, 0, 0, 3, 7, 0, 0];
        let escaped = escape(&plain);
        assert_eq!(escaped, [0, 0, 3, 1, 0, 0, 3, 0, 0, 3, 3, 7, 0, 0]);
        assert_eq!(unescape(&escaped), plain);
    }
}
