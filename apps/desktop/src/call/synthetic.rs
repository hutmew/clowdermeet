//! A test tone, pictures with a clock in them, and ways to recognise both on the other side, so that a call can be
//! tried without any device.

use super::pixels::{CameraBuffer, Fresh, PixelBuffer, Pool};
use super::{Colour, Device, DeviceId, DeviceKind};

pub const SAMPLE_RATE: u32 = 48_000;
/// WebRTC works in steps of 10 ms.
pub const STEP: usize = SAMPLE_RATE as usize / 100;

pub struct Tone {
    hertz: u32,
    position: u32,
}

impl Tone {
    pub const AMPLITUDE: f64 = 8000.0;

    pub fn new(hertz: u32) -> Self {
        Self { hertz, position: 0 }
    }

    pub fn next_step(&mut self) -> [i16; STEP] {
        std::array::from_fn(|_| {
            let turns = f64::from(self.hertz) * f64::from(self.position) / f64::from(SAMPLE_RATE);
            // A whole number of waves fits in a second, so starting over is not audible.
            self.position = (self.position + 1) % SAMPLE_RATE;
            ((turns * std::f64::consts::TAU).sin() * Self::AMPLITUDE) as i16
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub hertz: u32,
    pub amplitude: u32,
}

/// The strongest tone between 200 and 1200 Hz, looked for in steps of 20 Hz.
pub fn strongest_tone(samples: &[i16]) -> Heard {
    (200..=1200)
        .step_by(20)
        .map(|hertz| Heard {
            hertz,
            amplitude: amplitude_at(hertz, samples) as u32,
        })
        .max_by_key(|heard| heard.amplitude)
        .expect("the range is not empty")
}

/// Goertzel's algorithm: how strong one frequency is.
pub fn amplitude_at(hertz: u32, samples: &[i16]) -> f64 {
    let turn = std::f64::consts::TAU * f64::from(hertz) / f64::from(SAMPLE_RATE);
    let factor = 2.0 * turn.cos();
    let (mut last, mut before) = (0.0, 0.0);
    for sample in samples {
        (last, before) = (f64::from(*sample) + factor * last - before, last);
    }
    let power = last * last + before * before - factor * last * before;
    2.0 * power.max(0.0).sqrt() / samples.len().max(1) as f64
}

/// Two of each kind that are only made up. The first is what the system uses.
pub fn devices(kind: DeviceKind) -> [Device; 2] {
    let kind = match kind {
        DeviceKind::Microphone => "microphone",
        DeviceKind::Camera => "camera",
        DeviceKind::Speaker => "speaker",
    };
    ["1", "2"].map(|number| Device {
        id: DeviceId::Lasting(format!("synthetic-{kind}-{number}")),
        name: format!("Synthetic {kind} {number}"),
    })
}

/// Which of the two it is. None if there is no such device, as after it was unplugged.
pub fn device_number(kind: DeviceKind, id: &DeviceId) -> Option<usize> {
    match id {
        DeviceId::OfTheSystem => Some(0),
        DeviceId::Lasting(_) => devices(kind).iter().position(|device| device.id == *id),
    }
}

/// Red, green and blue.
type Rgb = [u8; 3];

/// Where something stands in a picture of 1280 by 720: left, top, width and height.
type Place = [usize; 4];

const DARK: Rgb = [0x10; 3];
const LIGHT: Rgb = [0xf0; 3];
const CORNER: Rgb = [0xe0, 0x20, 0xe0];
const CORNERS: [Place; 4] = [
    [0, 0, 60, 60],
    [1220, 0, 60, 60],
    [0, 660, 60, 60],
    [1220, 660, 60, 60],
];
/// Like the wall behind somebody.
const WALL: Rgb = [0x70; 3];
/// Like the page of a document.
const PAGE: Rgb = [0xe8; 3];

const fn frame_of(colour: Colour) -> Rgb {
    match colour {
        Colour::Red => [0xe0, 0x20, 0x20],
        Colour::Blue => [0x20, 0x40, 0xe0],
        Colour::Green => [0x10, 0xc0, 0x30],
        Colour::Yellow => [0xe8, 0xc8, 0x00],
    }
}

trait Canvas {
    fn fill(&mut self, place: Place, colour: Rgb);
}

/// The clock that `e2e/lib/signal.ts` draws and reads: a frame in the colour of the person around 20 fields, 16 for the
/// time and 4 to check them.
fn draw_clock(canvas: &mut impl Canvas, left: usize, top: usize, colour: Colour, time: u16) {
    canvas.fill([left, top, 600, 420], frame_of(colour));
    let code = u32::from(time) << 4 | u32::from(check(time));
    for field in 0..20 {
        let ink = if code >> field & 1 == 1 { LIGHT } else { DARK };
        let (column, row) = (field % 5, field / 5);
        canvas.fill(
            [left + 40 + column * 104, top + 40 + row * 85, 104, 85],
            ink,
        );
    }
}

fn check(time: u16) -> u8 {
    ((time ^ time >> 4 ^ time >> 8 ^ time >> 12) & 15) as u8 ^ 5
}

/// What a clock shows at this moment.
fn time_now() -> u16 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    (now.unwrap_or_default().as_millis() / 10) as u16
}

/// A camera that sees a clock before a wall, and four corners that show when a picture was cut.
pub struct SyntheticCamera {
    colour: Colour,
    size: (usize, usize),
    pool: Pool,
}

impl SyntheticCamera {
    /// The second camera has smaller pictures, so that one can tell them apart.
    pub fn new(colour: Colour, number: usize) -> anyhow::Result<Self> {
        let size = [(1280, 720), (960, 540)][number];
        Ok(Self {
            colour,
            size,
            pool: Pool::new(size, CameraBuffer::FORMAT)?,
        })
    }

    pub fn picture(&mut self) -> anyhow::Result<CameraBuffer> {
        self.picture_at(time_now())
    }

    fn picture_at(&mut self, time: u16) -> anyhow::Result<CameraBuffer> {
        let mut canvas = CameraCanvas {
            size: self.size,
            buffer: self.pool.take()?,
        };
        canvas.fill([0, 0, 1280, 720], WALL);
        for corner in CORNERS {
            canvas.fill(corner, CORNER);
        }
        draw_clock(&mut canvas, 340, 150, self.colour, time);
        Ok(CameraBuffer::new(canvas.buffer.finish()).expect("the pool has this format"))
    }
}

struct CameraCanvas {
    size: (usize, usize),
    buffer: Fresh,
}

impl Canvas for CameraCanvas {
    fn fill(&mut self, place: Place, colour: Rgb) {
        let scaled = |at: usize| at * self.size.0 / 1280;
        let [left, top, width, height] = place;
        let (from, to) = (scaled(left), scaled(left + width));
        let (first, last) = (scaled(top), scaled(top + height));
        let (luma, chroma) = limited_range(colour);
        for row in first..last {
            self.buffer.row_mut(0, row, to)[from..].fill(luma);
        }
        for row in first / 2..last / 2 {
            let pairs = self.buffer.row_mut(1, row, to / 2 * 2);
            pairs.as_chunks_mut::<2>().0[from / 2..].fill(chroma);
        }
    }
}

/// BT.601, as WebRTC takes it.
fn limited_range(colour: Rgb) -> (u8, [u8; 2]) {
    let [red, green, blue] = colour.map(f32::from);
    let luma = 16. + 0.257 * red + 0.504 * green + 0.098 * blue;
    let u = 128. - 0.148 * red - 0.291 * green + 0.439 * blue;
    let v = 128. + 0.439 * red - 0.368 * green - 0.071 * blue;
    (luma.round() as u8, [u.round() as u8, v.round() as u8])
}

/// A screen with a clock on a page, further to the left than the clock of a camera. As macOS gives it: blue, green, red
/// and nothing in turn.
pub struct SyntheticScreen {
    colour: Colour,
    bytes: Vec<u8>,
}

impl SyntheticScreen {
    /// Not as wide as a camera, and larger than half the size in which it is sent.
    pub const SIZE: (usize, usize) = (1600, 1000);

    pub fn new(colour: Colour) -> Self {
        let (width, height) = Self::SIZE;
        let [red, green, blue] = PAGE;
        let bytes = [blue, green, red, 0xff].repeat(width * height);
        Self { colour, bytes }
    }

    pub fn picture(&mut self) -> &[u8] {
        let colour = self.colour;
        draw_clock(self, 80, 60, colour, time_now());
        &self.bytes
    }
}

impl Canvas for SyntheticScreen {
    fn fill(&mut self, [left, top, width, height]: Place, [red, green, blue]: Rgb) {
        let pixels = self.bytes.as_chunks_mut::<4>().0;
        for row in pixels.chunks_mut(Self::SIZE.0).skip(top).take(height) {
            row[left..left + width].fill([blue, green, red, 0xff]);
        }
    }
}

/// A clock that was found in a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub colour: Colour,
    /// In steps of 10 ms. It starts over every 655 s. None if the fields cannot be read.
    pub time: Option<u16>,
    /// How much of the picture is left of it, in percent.
    pub left: usize,
}

/// Looks for the clock of somebody, as `e2e/lib/signal.ts` does.
pub fn find_clock(picture: &PixelBuffer, is_mirrored: bool) -> Option<Clock> {
    let sight = Sight::of(picture, is_mirrored)?;
    let colours = [Colour::Red, Colour::Blue, Colour::Green, Colour::Yellow];
    colours.into_iter().find_map(|colour| sight.clock(colour))
}

/// How many corners of a camera are in the corners of a picture.
pub fn count_corners(picture: &PixelBuffer) -> usize {
    let Some(sight) = Sight::of(picture, false) else {
        return 0;
    };
    let (right, bottom) = (sight.width - 4, sight.height - 4);
    let corners = [(3, 3), (right, 3), (3, bottom), (right, bottom)];
    let is_corner = |&(x, y): &(usize, usize)| {
        let [red, green, blue] = sight.at(x, y).map(i32::from);
        red.min(blue) > green + 70
    };
    corners.iter().filter(|corner| is_corner(corner)).count()
}

/// A picture at half its size.
struct Sight {
    width: usize,
    height: usize,
    pixels: Vec<Rgb>,
}

impl Sight {
    fn of(picture: &PixelBuffer, is_mirrored: bool) -> Option<Self> {
        let (width, height) = picture.size();
        let (width, height) = (width / 2, height / 2);
        let mut pixels = vec![[0; 3]; width * height];
        let see = |x, y, colour| {
            let x = if is_mirrored { width - 1 - x } else { x };
            pixels[y * width + x] = colour;
        };
        picture.look_at_half(see).ok()?;
        Some(Self {
            width,
            height,
            pixels,
        })
    }

    fn at(&self, x: usize, y: usize) -> Rgb {
        self.pixels[y * self.width + x]
    }

    fn clock(&self, colour: Colour) -> Option<Clock> {
        let (mut columns, mut rows) = (vec![0; self.width], vec![0; self.height]);
        for (n, pixel) in self.pixels.iter().enumerate() {
            if colour_of(*pixel) == Some(colour) {
                columns[n % self.width] += 1;
                rows[n / self.width] += 1;
            }
        }
        let ((left, right), (top, bottom)) = (ends(&columns)?, ends(&rows)?);
        let (width, height) = ((right - left) as f32 / 600., (bottom - top) as f32 / 420.);
        if width * 600. < 30. || height * 420. < 20. {
            return None;
        }
        let mut code = 0;
        for field in 0..20 {
            // The middle of the field.
            let x = left as f32 + (40. + (field % 5) as f32 * 104. + 52.) * width;
            let y = top as f32 + (40. + (field / 5) as f32 * 85. + 42.) * height;
            let [_, green, _] = self.at(x as usize, y as usize);
            code |= u32::from(green > 128) << field;
        }
        let time = (code >> 4) as u16;
        Some(Clock {
            colour,
            time: (code as u8 & 15 == check(time)).then_some(time),
            left: left * 100 / self.width,
        })
    }
}

fn colour_of(pixel: Rgb) -> Option<Colour> {
    let [red, green, blue] = pixel.map(i32::from);
    if red > green + 70 && red > blue + 70 && green < 110 {
        Some(Colour::Red)
    } else if blue > red + 70 && blue > green + 70 {
        Some(Colour::Blue)
    } else if green > red + 70 && green > blue + 60 {
        Some(Colour::Green)
    } else if red > blue + 90 && green > blue + 70 {
        Some(Colour::Yellow)
    } else {
        None
    }
}

/// Where the frame begins and ends. A line of it is as long as its side, and single pixels are no frame.
fn ends(counts: &[usize]) -> Option<(usize, usize)> {
    let least = (counts.iter().max()? / 8).max(2);
    let first = counts.iter().position(|count| *count >= least)?;
    let last = counts.iter().rposition(|count| *count >= least)?;
    Some((first, last + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::pixels::Copier;

    #[test]
    fn a_tone_is_recognised_by_pitch_and_strength() {
        let mut tone = Tone::new(440);
        let second: Vec<i16> = (0..100).flat_map(|_| tone.next_step()).collect();
        let heard = strongest_tone(&second);
        assert_eq!(heard.hertz, 440);
        assert!(heard.amplitude.abs_diff(Tone::AMPLITUDE as u32) < 50);
        assert!(amplitude_at(1000, &second) < 50.0);
    }

    #[test]
    fn silence_has_no_strength() {
        assert_eq!(strongest_tone(&[0; 4800]).amplitude, 0);
        assert_eq!(strongest_tone(&[]).amplitude, 0);
    }

    #[test]
    fn the_clock_of_a_camera_is_read_the_right_way_round() {
        for (number, colour) in [(0, Colour::Red), (1, Colour::Green)] {
            let mut camera = SyntheticCamera::new(colour, number).unwrap();
            for time in [0, 1, 0x1234, 0xffff] {
                let picture = camera.picture_at(time).unwrap();
                // This is how we see ourselves.
                let mirrored = Copier::default().mirror(&picture).unwrap();
                assert_eq!(mirrored.size(), [(1280, 720), (960, 540)][number]);
                assert_eq!(count_corners(&mirrored), 4);
                let clock = find_clock(&mirrored, true).unwrap();
                assert_eq!((clock.colour, clock.time), (colour, Some(time)));
                assert_eq!(clock.left, 340 * 100 / 1280);
            }
        }
    }

    #[test]
    fn there_are_two_devices_of_each_kind_and_the_first_is_the_one_of_the_system() {
        let kinds = [
            DeviceKind::Microphone,
            DeviceKind::Camera,
            DeviceKind::Speaker,
        ];
        for kind in kinds {
            let numbers = devices(kind).map(|device| device_number(kind, &device.id));
            assert_eq!(numbers, [Some(0), Some(1)]);
            assert_eq!(device_number(kind, &DeviceId::OfTheSystem), Some(0));
            let unplugged = DeviceId::Lasting("unplugged".into());
            assert_eq!(device_number(kind, &unplugged), None);
        }
    }
}
