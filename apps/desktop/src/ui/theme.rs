//! The values of the design: colours, type, corners and motion. `docs/design/palette.md` says what
//! each of them is for.
//!
//! There is one look, and it is dark. Whatever is drawn takes its values from here.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::base::motion::{Easing, Transition};
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Background, BoxShadow, Div, Font, FontFallbacks, FontWeight, Global, Pixels, Rgba, Size,
    Window, WindowId, div, linear_color_stop, linear_gradient, px,
};

use super::backdrop;

/// The colour with two digits each for red, green, blue and opacity, as the design writes it.
pub const fn hex(value: u32) -> Rgba {
    Rgba {
        r: ((value >> 24) & 0xff) as f32 / 255.,
        g: ((value >> 16) & 0xff) as f32 / 255.,
        b: ((value >> 8) & 0xff) as f32 / 255.,
        a: (value & 0xff) as f32 / 255.,
    }
}

pub const BG: Rgba = hex(0x080f18ff);
pub const PAPER: Rgba = hex(0x101d2bff);
pub const FLOAT: Rgba = hex(0x1c2c3eff);
pub const TEXT: Rgba = hex(0xf6f8feff);
pub const QUIET: Rgba = hex(0xa6b5c6ff);
pub const LINE: Rgba = hex(0xcce2ff21);
pub const TINT: Rgba = hex(0xa8d2ff0d);
pub const OVER: Rgba = hex(0xa8d2ff1c);
pub const ACCENT: Rgba = hex(0xffba82ff);
pub const ACTION: Rgba = hex(0xffbd87ff);
/// On top of `ACTION`.
pub const INK: Rgba = hex(0x321c10ff);
pub const SOFT: Rgba = hex(0xffba821c);
pub const GOOD: Rgba = hex(0x84decbff);
pub const WARN: Rgba = hex(0xffd293ff);
pub const RED: Rgba = hex(0xff9893ff);
pub const RED_BG: Rgba = hex(0xff6b5f20);
pub const WHITE: Rgba = hex(0xffffffff);
pub const CLEAR: Rgba = hex(0x00000000);

/// The face of a form. What is behind it shows through, blurred.
pub const FORM: Rgba = hex(0x111e2ede);
/// What stands under a heading.
pub const LEAD_TEXT: Rgba = hex(0xf6f8fec7);

/// The controls of the call under the pointer.
pub const CONTROL_HOVER: Rgba = hex(0x2d3c4dff);
/// Behind the choice between the two layouts.
pub const SWITCH: Rgba = hex(0x111e2cff);
pub const LEAVE: Rgba = hex(0xe64e54ff);
pub const LEAVE_HOVER: Rgba = hex(0xd64049ff);
pub const REC_DOT: Rgba = hex(0xff545dff);
pub const REC_HALO: Rgba = hex(0xff545d15);
pub const CAPTION: Rgba = hex(0x060d15cf);
/// Lies over everything behind a dialog.
pub const VEIL: Rgba = hex(0x03051088);
pub const NAMEPLATE: Rgba = hex(0x11131ac2);
pub const NAMEPLATE_LARGE: Rgba = hex(0x080f18ae);
pub const NAMEPLATE_SELF: Rgba = hex(0xffffffbc);
pub const TILE_LINE: Rgba = hex(0xffffff12);
pub const PIN: Rgba = hex(0x11131a8f);
/// The circle with the first letter of a name.
pub const INITIAL: Rgba = hex(0x555e7aff);

/// A tile without a picture.
pub fn camera_off() -> Background {
    linear_gradient(
        130.,
        linear_color_stop(hex(0x30384cff), 0.),
        linear_color_stop(hex(0x232635ff), 1.),
    )
}

/// As if light came through the colour: what `filter: brightness()` does.
pub const fn brighten(color: Rgba, by: f32) -> Rgba {
    const fn channel(value: f32) -> f32 {
        if value > 1. { 1. } else { value }
    }
    Rgba {
        r: channel(color.r * by),
        g: channel(color.g * by),
        b: channel(color.b * by),
        a: color.a,
    }
}

/// The colour with this share of its opacity.
pub const fn fade(color: Rgba, share: f32) -> Rgba {
    Rgba {
        a: color.a * share,
        ..color
    }
}

/// `over` at the given opacity on top of `under`, as one opaque colour.
pub const fn blend(over: Rgba, under: Rgba, opacity: f32) -> Rgba {
    const fn channel(over: f32, under: f32, opacity: f32) -> f32 {
        over * opacity + under * (1. - opacity)
    }
    Rgba {
        r: channel(over.r, under.r, opacity),
        g: channel(over.g, under.g, opacity),
        b: channel(over.b, under.b, opacity),
        a: 1.,
    }
}

/// Corners of cards, menus, dialogs and tiles.
pub fn radius(window: &Window) -> Pixels {
    match is_narrow(window) {
        true => px(13.),
        false => px(19.),
    }
}

/// Corners of buttons, inputs and notices.
pub const SMALL_RADIUS: Pixels = px(12.);

/// Forms, menus, dialogs and the toast float on this.
pub fn shadow() -> Vec<BoxShadow> {
    vec![blurred(0., 12., 55., hex(0x00000044))]
}

/// A shadow with the numbers that the design has. gpui takes the blur for the standard deviation, which
/// is half of what the design means by it.
pub fn blurred(x: f32, y: f32, blur: f32, color: Rgba) -> BoxShadow {
    BoxShadow::new(px(x), px(y), color.into()).blur_radius(px(blur / 2.))
}

/// Size, weight and height of a line, which belong together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    pub size: f32,
    pub weight: f32,
    /// In multiples of the size.
    pub line: f32,
}

impl Type {
    pub const fn new(size: f32, weight: f32, line: f32) -> Self {
        Self { size, weight, line }
    }

    pub const fn line_height(self) -> Pixels {
        px(self.size * self.line)
    }
}

pub const BODY: Type = Type::new(14., 400., 1.6);
pub const BODY_STRONG: Type = Type::new(14., 700., 1.6);
pub const SMALL: Type = Type::new(12., 400., 1.6);
pub const LABEL: Type = Type::new(13., 550., 1.6);
/// Above a part of a form that is not an input.
pub const PART: Type = Type::new(13., 600., 1.6);
/// Below one: what it means.
pub const HELPER: Type = Type::new(12., 400., 1.75);
pub const BUTTON: Type = Type::new(13., 550., 1.4);
/// A button as wide as its form.
pub const BUTTON_WIDE: Type = Type::new(14., 650., 1.4);
pub const MENU: Type = Type::new(13., 500., 1.4);
pub const TAG: Type = Type::new(11., 600., 1.45);
pub const NOTICE: Type = Type::new(13., 400., 1.7);
pub const TOAST: Type = Type::new(13., 400., 1.6);
/// Goes with `EYEBROW_SPACING`.
pub const EYEBROW: Type = Type::new(11., 650., 1.6);
pub const EYEBROW_SPACING: Pixels = px(11. * 0.13);

/// Between the letters of a heading, in multiples of its size.
pub const HEADING_SPACING: f32 = 0.01;

pub trait Typed: Styled + Sized {
    fn typed(self, words: Type) -> Self {
        self.font(font(words.weight))
            .text_size(px(words.size))
            .line_height(words.line_height())
    }
}

impl<T: Styled> Typed for T {}

/// The fonts of this Mac: its own for Latin letters, Hiragino Sans for Japanese.
///
/// Left to itself, macOS sets Japanese a step lighter than the browser does for the same weight. So
/// the face is named here, by the name that CoreText gives to a family of a single weight.
pub fn font(weight: f32) -> Font {
    static FACES: LazyLock<[FontFallbacks; 5]> = LazyLock::new(|| {
        [4, 5, 6, 7, 8]
            .map(|face| FontFallbacks::from_fonts(vec![format!("Hiragino Sans W{face}")]))
    });
    let face = match weight {
        ..=400. => 0,
        ..=500. => 1,
        ..=600. => 2,
        ..=700. => 3,
        _ => 4,
    };
    Font {
        fallbacks: Some(FACES[face].clone()),
        weight: FontWeight(weight),
        ..Font::default()
    }
}

/// What every screen stands on.
pub fn page() -> Div {
    div().size_full().bg(BG).text_color(TEXT).typed(BODY)
}

/// How long a colour takes to change under the pointer.
pub fn quick() -> Transition {
    /// The curve that CSS calls `ease`.
    const EASE: (f32, f32, f32, f32) = (0.25, 0.1, 0.25, 1.);
    let (x1, y1, x2, y2) = EASE;
    let ease = Easing::cubic_bezier(x1, y1, x2, y2).expect("both x are between 0 and 1");
    Transition::new(Duration::from_millis(160)).easing(ease)
}

/// How long the toast stays.
pub const TOAST_TIME: Duration = Duration::from_millis(2400);

/// How high the strip is that the buttons of a window stand on. It is not part of the page. A window that fills the screen
/// has none.
#[derive(Default)]
pub struct TitleStrips(pub HashMap<WindowId, Pixels>);

impl Global for TitleStrips {}

/// What the breakpoints and shares of the design refer to.
pub fn page_size(window: &Window, cx: &App) -> Size<Pixels> {
    let strips = cx.try_global::<TitleStrips>();
    let strip = strips.and_then(|strips| strips.0.get(&window.window_handle().window_id()));
    let mut size = window.viewport_size();
    size.height -= strip.copied().unwrap_or_default();
    size
}

/// From this width down, everything stands in one column.
pub fn is_narrow(window: &Window) -> bool {
    window.viewport_size().width <= px(800.)
}

/// A share of the page that stays between two sizes: `clamp(min, share, max)`.
pub fn fluid(min: f32, share: Pixels, max: f32) -> Pixels {
    share.max(px(min)).min(px(max))
}

/// Gives the parts that come from gpui-component the colours of the design. Call it before the window
/// is opened.
pub fn apply(cx: &mut App) {
    backdrop::prepare(cx);
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.radius = SMALL_RADIUS;
        theme.radius_lg = px(19.);
        // Nothing else says that a page goes on below the edge of the window.
        theme.scrollbar_mode = ScrollbarMode::Always;
        let colors = &mut theme.colors;
        colors.background = BG.into();
        colors.foreground = TEXT.into();
        colors.muted = PAPER.into();
        colors.muted_foreground = QUIET.into();
        colors.border = LINE.into();
        colors.input = LINE.into();
        colors.ring = ACCENT.into();
        colors.caret = TEXT.into();
        colors.selection = hex(0xffba8259).into();
        colors.accent = OVER.into();
        colors.accent_foreground = TEXT.into();
        colors.popover = PAPER.into();
        colors.popover_foreground = TEXT.into();
        colors.primary = ACTION.into();
        colors.primary_foreground = INK.into();
        colors.danger = RED.into();
        colors.warning = WARN.into();
        colors.success = GOOD.into();
        colors.overlay = VEIL.into();
        colors.scrollbar = CLEAR.into();
        colors.scrollbar_thumb = LINE.into();
        colors.scrollbar_thumb_hover = OVER.into();
    });
}
