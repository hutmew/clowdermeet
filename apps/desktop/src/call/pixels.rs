//! Pictures in the one format that gpui draws on macOS: a CoreVideo buffer with a full range luma
//! plane and an interleaved chroma plane (`420f`), in memory that the GPU reads directly. And those of the own camera,
//! which are sent, in the same planes with limited range (`420v`).

use std::ptr::NonNull;
use std::slice::{from_raw_parts, from_raw_parts_mut};

use anyhow::ensure;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferGetHeight, CVPixelBufferGetHeightOfPlane, CVPixelBufferGetPixelFormatType,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferPool,
    CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, kCVReturnSuccess,
};

/// Never written to again once it is in here.
#[derive(Clone, Debug)]
pub struct PixelBuffer(CFRetained<CVPixelBuffer>);

// SAFETY: CoreVideo counts references atomically, and nobody writes to the pixels any more.
unsafe impl Send for PixelBuffer {}
// SAFETY: as above.
unsafe impl Sync for PixelBuffer {}

impl PixelBuffer {
    /// None if the buffer is in a format that gpui cannot draw.
    ///
    /// # Safety
    /// `buffer` is null or a valid `CVPixelBufferRef` that nobody writes to any more.
    pub unsafe fn from_decoder(buffer: *mut std::ffi::c_void) -> Option<Self> {
        let buffer = NonNull::new(buffer.cast::<CVPixelBuffer>())?;
        // SAFETY: the caller promises a valid buffer. We add our own reference.
        let buffer = unsafe { CFRetained::retain(buffer) };
        (CVPixelBufferGetPixelFormatType(&buffer) == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)
            .then_some(Self(buffer))
    }

    pub fn for_drawing(&self) -> CFRetained<CVPixelBuffer> {
        self.0.clone()
    }

    /// The width and the height.
    pub fn size(&self) -> (usize, usize) {
        size_of(&self.0)
    }

    /// Calls `see` with every second pixel of every second row in red, green and blue. For whoever has to know what is
    /// in a picture and has no window: our tests.
    pub fn look_at_half(&self, mut see: impl FnMut(usize, usize, [u8; 3])) -> anyhow::Result<()> {
        let (width, height) = self.size();
        let from = Reading::begin(&self.0)?;
        for y in 0..height / 2 {
            let luma = from.row(0, y * 2, width);
            let chroma = from.row(1, y, width / 2 * 2).as_chunks::<2>().0;
            for (x, [u, v]) in chroma.iter().enumerate() {
                let (u, v) = (f32::from(*u) - 128., f32::from(*v) - 128.);
                let luma = f32::from(luma[x * 2]);
                let colour = [1.402 * v, -0.344 * u - 0.714 * v, 1.772 * u];
                see(x, y, colour.map(|part| (luma + part) as u8));
            }
        }
        Ok(())
    }
}

/// A picture of the own camera, in limited range: that is what the others take it for. Never written to again once it is
/// in here.
#[derive(Clone, Debug)]
pub struct CameraBuffer(CFRetained<CVPixelBuffer>);

// SAFETY: as for `PixelBuffer`.
unsafe impl Send for CameraBuffer {}
// SAFETY: as above.
unsafe impl Sync for CameraBuffer {}

impl CameraBuffer {
    pub const FORMAT: u32 = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;

    /// None if the camera gives another format than the one that it was asked for.
    pub fn new(buffer: CFRetained<CVPixelBuffer>) -> Option<Self> {
        (CVPixelBufferGetPixelFormatType(&buffer) == Self::FORMAT).then_some(Self(buffer))
    }

    /// A reference of its own, for whoever takes one over.
    pub fn into_raw(self) -> *mut std::ffi::c_void {
        CFRetained::into_raw(self.0).as_ptr().cast()
    }
}

fn size_of(buffer: &CVPixelBuffer) -> (usize, usize) {
    (
        CVPixelBufferGetWidth(buffer),
        CVPixelBufferGetHeight(buffer),
    )
}

/// A picture in ordinary memory, as software decoders produce it: 8 bits, limited range.
pub struct Planes<'a> {
    pub width: usize,
    pub height: usize,
    pub y: Plane<'a>,
    pub u: Plane<'a>,
    pub v: Plane<'a>,
}

pub struct Plane<'a> {
    pub bytes: &'a [u8],
    pub stride: usize,
}

/// Copies pictures into drawable buffers and reuses those that the window has finished with.
#[derive(Default)]
pub struct Copier {
    pool: Option<Pool>,
}

/// Buffers of one size and format, which are used again once nobody holds them any more.
pub(super) struct Pool {
    size: (usize, usize),
    buffers: CFRetained<CVPixelBufferPool>,
}

// SAFETY: CVPixelBufferPool may be used from any thread, and we use it from one at a time.
unsafe impl Send for Pool {}

impl Copier {
    pub fn copy(&mut self, planes: &Planes<'_>) -> anyhow::Result<PixelBuffer> {
        let (width, height) = (planes.width, planes.height);
        let chroma_width = width.div_ceil(2);
        let mut to = self.fresh((width, height))?;
        for row in 0..height {
            let from = &planes.y.bytes[row * planes.y.stride..][..width];
            for (to, from) in to.row_mut(0, row, width).iter_mut().zip(from) {
                *to = full_range_luma(*from);
            }
        }
        for row in 0..height.div_ceil(2) {
            let to = to.row_mut(1, row, chroma_width * 2).as_chunks_mut::<2>().0;
            let u = &planes.u.bytes[row * planes.u.stride..][..chroma_width];
            let v = &planes.v.bytes[row * planes.v.stride..][..chroma_width];
            for (to, (u, v)) in to.iter_mut().zip(u.iter().zip(v)) {
                *to = [full_range_chroma(*u), full_range_chroma(*v)];
            }
        }
        Ok(PixelBuffer(to.finish()))
    }

    /// The other way round, as people know themselves from a mirror. gpui cannot turn a picture itself.
    pub fn mirror(&mut self, picture: &CameraBuffer) -> anyhow::Result<PixelBuffer> {
        let (width, height) = size_of(&picture.0);
        let chroma_width = width.div_ceil(2) * 2;
        let from = Reading::begin(&picture.0)?;
        let mut to = self.fresh((width, height))?;
        for row in 0..height {
            let from = from.row(0, row, width).iter().rev();
            for (to, from) in to.row_mut(0, row, width).iter_mut().zip(from) {
                *to = full_range_luma(*from);
            }
        }
        for row in 0..height.div_ceil(2) {
            // The two values of a colour stay in their order.
            let from = from.row(1, row, chroma_width).as_chunks::<2>().0;
            let to = to.row_mut(1, row, chroma_width).as_chunks_mut::<2>().0;
            for (to, from) in to.iter_mut().zip(from.iter().rev()) {
                *to = from.map(full_range_chroma);
            }
        }
        Ok(PixelBuffer(to.finish()))
    }

    fn fresh(&mut self, size: (usize, usize)) -> anyhow::Result<Fresh> {
        if self.pool.as_ref().is_none_or(|pool| pool.size != size) {
            let drawable = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
            self.pool = Some(Pool::new(size, drawable)?);
        }
        self.pool.as_ref().expect("filled just above").take()
    }
}

/// The pixels of a buffer that nobody writes to any more.
struct Reading<'a>(&'a CVPixelBuffer);

impl<'a> Reading<'a> {
    fn begin(buffer: &'a CVPixelBuffer) -> anyhow::Result<Self> {
        // SAFETY: the buffer is valid, and is unlocked when this is dropped.
        let locked =
            unsafe { CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) };
        ensure!(locked == kCVReturnSuccess, "lock pixel buffer: {locked}");
        Ok(Self(buffer))
    }

    fn row(&self, plane: usize, row: usize, length: usize) -> &[u8] {
        let start = row_start(self.0, plane, row, length);
        // SAFETY: the buffer is locked as long as this lives, and has this row.
        unsafe { from_raw_parts(start, length) }
    }
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        // SAFETY: locked with the same flags in `begin`.
        unsafe { CVPixelBufferUnlockBaseAddress(self.0, CVPixelBufferLockFlags::ReadOnly) };
    }
}

/// A buffer that nobody else knows yet, to be written to.
pub(super) struct Fresh(CFRetained<CVPixelBuffer>);

impl Fresh {
    /// What is in it is whatever was there before.
    pub fn row_mut(&mut self, plane: usize, row: usize, length: usize) -> &mut [u8] {
        let start = row_start(&self.0, plane, row, length);
        // SAFETY: the buffer is locked, has this row and is ours alone.
        unsafe { from_raw_parts_mut(start, length) }
    }

    pub fn finish(self) -> CFRetained<CVPixelBuffer> {
        self.0.clone()
    }
}

impl Drop for Fresh {
    fn drop(&mut self) {
        // SAFETY: locked with the same flags in `Pool::take`.
        unsafe { CVPixelBufferUnlockBaseAddress(&self.0, CVPixelBufferLockFlags::empty()) };
    }
}

/// Only valid while the buffer is locked.
fn row_start(buffer: &CVPixelBuffer, plane: usize, row: usize, length: usize) -> *mut u8 {
    let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, plane);
    let rows = CVPixelBufferGetHeightOfPlane(buffer, plane);
    assert!(row < rows && length <= stride, "outside of the picture");
    let base = CVPixelBufferGetBaseAddressOfPlane(buffer, plane).cast::<u8>();
    base.wrapping_add(row * stride)
}

/// Limited range luma runs from 16 to 235.
fn full_range_luma(value: u8) -> u8 {
    ((i32::from(value) - 16) * 255 / 219).clamp(0, 255) as u8
}

/// Limited range chroma runs from 16 to 240 around 128.
fn full_range_chroma(value: u8) -> u8 {
    ((i32::from(value) - 128) * 255 / 224 + 128).clamp(0, 255) as u8
}

impl Pool {
    pub fn new(size: (usize, usize), format: u32) -> anyhow::Result<Self> {
        let number = |value: usize| CFNumber::new_i64(value as i64);
        let format = CFNumber::new_i64(format.into());
        let (width, height) = (number(size.0), number(size.1));
        let surface = CFDictionary::<CFType, CFType>::empty();
        // SAFETY: these are constants of the CoreVideo framework.
        let keys: [&CFString; 5] = unsafe {
            [
                kCVPixelBufferPixelFormatTypeKey,
                kCVPixelBufferWidthKey,
                kCVPixelBufferHeightKey,
                kCVPixelBufferIOSurfacePropertiesKey,
                kCVPixelBufferMetalCompatibilityKey,
            ]
        };
        let values: [&CFType; 5] = [&format, &width, &height, &surface, CFBoolean::new(true)];
        let attributes = CFDictionary::from_slices(&keys, &values);
        let mut buffers = std::ptr::null_mut();
        // SAFETY: the attributes have the documented types and the out pointer is valid.
        let status = unsafe {
            CVPixelBufferPool::create(
                None,
                None,
                Some(attributes.as_opaque()),
                NonNull::from(&mut buffers),
            )
        };
        ensure!(status == kCVReturnSuccess, "create pixel buffers: {status}");
        let buffers = NonNull::new(buffers).expect("set on success");
        Ok(Self {
            size,
            // SAFETY: the create call gave us this reference.
            buffers: unsafe { CFRetained::from_raw(buffers) },
        })
    }

    pub fn take(&self) -> anyhow::Result<Fresh> {
        let mut buffer = std::ptr::null_mut();
        // SAFETY: the pool is valid and the out pointer too.
        let status = unsafe {
            CVPixelBufferPool::create_pixel_buffer(None, &self.buffers, NonNull::from(&mut buffer))
        };
        ensure!(status == kCVReturnSuccess, "take pixel buffer: {status}");
        let buffer = NonNull::new(buffer).expect("set on success");
        // SAFETY: the create call gave us this reference.
        let buffer = unsafe { CFRetained::from_raw(buffer) };
        // SAFETY: the buffer is valid, and is unlocked when `Fresh` is dropped.
        let locked =
            unsafe { CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::empty()) };
        ensure!(locked == kCVReturnSuccess, "lock pixel buffer: {locked}");
        Ok(Fresh(buffer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(picture: &PixelBuffer, plane: usize, length: usize) -> Vec<Vec<u8>> {
        let pixels = Reading::begin(&picture.0).unwrap();
        let rows = CVPixelBufferGetHeightOfPlane(&picture.0, plane);
        (0..rows)
            .map(|row| pixels.row(plane, row, length).to_vec())
            .collect()
    }

    #[test]
    fn limited_range_is_stretched_to_the_full_range() {
        assert_eq!([0, 16, 235, 255].map(full_range_luma), [0, 0, 255, 255]);
        assert_eq!([16, 128, 240].map(full_range_chroma), [1, 128, 255]);
    }

    #[test]
    fn a_picture_with_odd_size_and_padding_is_copied() {
        // 3x3 pixels with one byte of padding in each row.
        let y = [16, 126, 235, 99].repeat(3);
        let chroma = [128, 240, 99].repeat(2);
        let plane = |bytes, stride| Plane { bytes, stride };
        let picture = Copier::default()
            .copy(&Planes {
                width: 3,
                height: 3,
                y: plane(&y, 4),
                u: plane(&chroma, 3),
                v: plane(&chroma, 3),
            })
            .unwrap();
        assert_eq!(rows(&picture, 0, 3)[2], [0, 128, 255]);
        assert_eq!(rows(&picture, 1, 4)[1], [128, 128, 255, 255]);
    }

    /// A picture of a camera in which each row counts up from another number.
    fn camera(width: usize, height: usize) -> CameraBuffer {
        let pool = Pool::new((width, height), CameraBuffer::FORMAT).unwrap();
        let mut picture = pool.take().unwrap();
        for row in 0..height {
            for (x, luma) in picture.row_mut(0, row, width).iter_mut().enumerate() {
                *luma = 16_u8.wrapping_add((row * 10 + x) as u8);
            }
        }
        for row in 0..height / 2 {
            let pairs = picture.row_mut(1, row, width).as_chunks_mut::<2>().0;
            for (x, pair) in pairs.iter_mut().enumerate() {
                *pair = [128, 100_u8.wrapping_add((row * 10) as u8)]
                    .map(|first: u8| first.wrapping_add(x as u8));
            }
        }
        CameraBuffer::new(picture.finish()).unwrap()
    }

    #[test]
    fn in_the_mirror_each_line_runs_backwards_and_colours_stay_what_they_are() {
        let picture = Copier::default().mirror(&camera(4, 4)).unwrap();
        assert_eq!(picture.size(), (4, 4));
        let luma = rows(&picture, 0, 4);
        assert_eq!(luma[0], [19, 18, 17, 16].map(full_range_luma));
        assert_eq!(luma[3], [49, 48, 47, 46].map(full_range_luma));
        let chroma = rows(&picture, 1, 4);
        assert_eq!(chroma[0], [129, 101, 128, 100].map(full_range_chroma));
        assert_eq!(chroma[1], [129, 111, 128, 110].map(full_range_chroma));
    }

    #[test]
    fn only_pictures_in_the_format_that_we_asked_for_are_taken_from_a_camera() {
        let drawable = Copier::default().mirror(&camera(4, 4)).unwrap();
        assert!(CameraBuffer::new(drawable.for_drawing()).is_none());
    }

    #[test]
    fn a_colour_is_read_as_people_see_it() {
        // Red in limited range.
        let plane = |value| Plane {
            bytes: Box::leak(vec![value; 16].into_boxed_slice()),
            stride: 4,
        };
        let picture = Copier::default().copy(&Planes {
            width: 4,
            height: 4,
            y: plane(81),
            u: plane(90),
            v: plane(240),
        });
        let mut seen = Vec::new();
        let see = |x, y, colour| seen.push((x, y, colour));
        picture.unwrap().look_at_half(see).unwrap();
        assert_eq!(seen.len(), 4);
        let (_, _, [red, green, blue]) = seen[3];
        assert!(red > 250 && green < 5 && blue < 5, "{seen:?}");
    }

    /// Prints how long our own picture takes, and is no test: `cargo test --release -- --ignored --nocapture`.
    #[test]
    #[ignore = "only measures"]
    fn time_for_the_mirror() {
        let picture = camera(1280, 720);
        let mut copier = Copier::default();
        let mut times: Vec<_> = (0..300)
            .map(|_| {
                let start = std::time::Instant::now();
                copier.mirror(&picture).unwrap();
                start.elapsed()
            })
            .collect();
        times.sort();
        println!(
            "half take {:?}, 99 of 100 take {:?}",
            times[150], times[297]
        );
    }
}
