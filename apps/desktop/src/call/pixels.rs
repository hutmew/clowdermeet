//! Pictures in the one format that gpui draws on macOS: a CoreVideo buffer with a full range luma
//! plane and an interleaved chroma plane (`420f`), in memory that the GPU reads directly.

use std::ptr::NonNull;
use std::slice::from_raw_parts_mut;

use anyhow::ensure;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferGetPixelFormatType, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferPool, CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, kCVReturnSuccess,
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

struct Pool {
    size: (usize, usize),
    buffers: CFRetained<CVPixelBufferPool>,
}

// SAFETY: CVPixelBufferPool may be used from any thread, and we use it from one at a time.
unsafe impl Send for Pool {}

impl Copier {
    pub fn copy(&mut self, planes: &Planes<'_>) -> anyhow::Result<PixelBuffer> {
        let size = (planes.width, planes.height);
        if self.pool.as_ref().is_none_or(|pool| pool.size != size) {
            self.pool = Some(Pool::new(size)?);
        }
        let pool = self.pool.as_ref().expect("filled just above");
        let buffer = pool.take()?;

        // SAFETY: we just got the buffer from the pool, so nobody else uses it.
        let locked =
            unsafe { CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::empty()) };
        ensure!(locked == kCVReturnSuccess, "lock pixel buffer: {locked}");
        let (width, height) = size;
        let chroma_width = width.div_ceil(2);
        for row in 0..height {
            // SAFETY: the buffer is locked, has this size and is ours alone.
            let to = unsafe { from_raw_parts_mut(row_start(&buffer, 0, row), width) };
            let from = &planes.y.bytes[row * planes.y.stride..][..width];
            for (to, from) in to.iter_mut().zip(from) {
                *to = full_range_luma(*from);
            }
        }
        for row in 0..height.div_ceil(2) {
            // SAFETY: as above.
            let to = unsafe { from_raw_parts_mut(row_start(&buffer, 1, row), chroma_width * 2) };
            let u = &planes.u.bytes[row * planes.u.stride..][..chroma_width];
            let v = &planes.v.bytes[row * planes.v.stride..][..chroma_width];
            for (to, (u, v)) in to.as_chunks_mut::<2>().0.iter_mut().zip(u.iter().zip(v)) {
                *to = [full_range_chroma(*u), full_range_chroma(*v)];
            }
        }
        // SAFETY: locked above with the same flags.
        unsafe { CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::empty()) };
        Ok(PixelBuffer(buffer))
    }
}

/// Only valid while the buffer is locked.
fn row_start(buffer: &CVPixelBuffer, plane: usize, row: usize) -> *mut u8 {
    let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, plane);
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
    fn new(size: (usize, usize)) -> anyhow::Result<Self> {
        let number = |value: usize| CFNumber::new_i64(value as i64);
        let format = CFNumber::new_i64(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange.into());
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

    fn take(&self) -> anyhow::Result<CFRetained<CVPixelBuffer>> {
        let mut buffer = std::ptr::null_mut();
        // SAFETY: the pool is valid and the out pointer too.
        let status = unsafe {
            CVPixelBufferPool::create_pixel_buffer(None, &self.buffers, NonNull::from(&mut buffer))
        };
        ensure!(status == kCVReturnSuccess, "take pixel buffer: {status}");
        let buffer = NonNull::new(buffer).expect("set on success");
        // SAFETY: the create call gave us this reference.
        Ok(unsafe { CFRetained::from_raw(buffer) })
    }
}

#[cfg(test)]
mod tests {
    use std::slice::from_raw_parts;

    use super::*;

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
        let read = CVPixelBufferLockFlags::ReadOnly;
        // SAFETY: only read, and unlocked again below.
        unsafe {
            CVPixelBufferLockBaseAddress(&picture.0, read);
            let luma = from_raw_parts(row_start(&picture.0, 0, 2), 3);
            assert_eq!(luma, [0, 128, 255]);
            let chroma = from_raw_parts(row_start(&picture.0, 1, 1), 4);
            assert_eq!(chroma, [128, 128, 255, 255]);
            CVPixelBufferUnlockBaseAddress(&picture.0, read);
        }
    }
}
