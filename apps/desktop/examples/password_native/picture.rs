//! What macOS draws for the field. The picture that gpui gives of a window has a hole there.

use objc2::rc::Retained;
use objc2_app_kit::{NSBitmapImageRep, NSColor, NSColorSpace, NSTextField, NSWindow};

/// The window with everything in it.
pub struct Picture {
    pub width: u32,
    pub pixels: Vec<[u8; 4]>,
}

impl Picture {
    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        self.pixels[(y * self.width + x) as usize]
    }
}

/// The field, on what the window has behind it.
pub struct Behind {
    field: Retained<NSBitmapImageRep>,
    window: [f64; 4],
}

impl Behind {
    pub fn new(field: &NSTextField, window: &NSWindow) -> Self {
        let whole = field.bounds();
        let picture = field
            .bitmapImageRepForCachingDisplayInRect(whole)
            .expect("the field has a size");
        field.cacheDisplayInRect_toBitmapImageRep(whole, &picture);
        Self {
            field: picture,
            window: parts(&window.backgroundColor()),
        }
    }

    /// None beside the field.
    fn at(&self, x: isize, y: isize) -> Option<[f64; 4]> {
        let is_inside = |at, length| (0..length).contains(&at);
        if !is_inside(x, self.field.pixelsWide()) || !is_inside(y, self.field.pixelsHigh()) {
            return None;
        }
        let colour = self.field.colorAtX_y(x, y)?;
        Some(over(parts(&colour), self.window))
    }

    /// Puts the field below a pixel of gpui. `x` and `y` count from the upper left corner of the field.
    pub fn below(&self, x: isize, y: isize, pixel: &mut [u8; 4]) {
        let Some(field) = self.at(x, y) else {
            return;
        };
        // gpui's colours have their opacity in them already.
        let left = 1. - f64::from(pixel[3]) / 255.;
        for (part, field) in pixel.iter_mut().zip(field) {
            *part = (f64::from(*part) + field * left * 255.).round() as u8;
        }
    }
}

fn over(above: [f64; 4], below: [f64; 4]) -> [f64; 4] {
    let mix = |part: usize| above[part] * above[3] + below[part] * (1. - above[3]);
    [mix(0), mix(1), mix(2), 1.]
}

fn parts(colour: &NSColor) -> [f64; 4] {
    let colour = colour
        .colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
        .expect("a plain colour");
    [
        colour.redComponent(),
        colour.greenComponent(),
        colour.blueComponent(),
        colour.alphaComponent(),
    ]
}
