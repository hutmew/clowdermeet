//! The AI participant. The product has none yet: nothing here is on a screen unless somebody passes
//! an `Assistant` in, and only the rendered samples do.

mod card;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{
    Animation, AnimationExt as _, App, BoxShadow, Corners, DevicePixels, Div, Pixels, RenderImage,
    SharedString, SvgSize, Window, canvas, div, ease_in_out, px, size as rectangle,
};

use super::captions::Words;
use super::notes::{Notes, Turn};
use super::parts::{MOTION_FPS, tag, wave};
use super::theme::{self, Typed as _, blurred, hex};
pub use card::{Place, card};

/// The lights on the ball reach a little over its edge.
const MARGIN: f32 = 4.;

/// All that the screens know of it, and of what it writes down.
#[derive(Clone)]
pub struct Assistant {
    pub name: SharedString,
    /// What it will do in the call.
    pub plan: SharedString,
    pub voice: Voice,
    pub notes: Notes,
    pub transcript: Vec<Turn>,
    /// The newest words of somebody else in the call.
    pub words: Option<Words>,
    pub on_ask: OnAsk,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Voice {
    /// It wants to speak and waits until somebody lets it.
    Hand {
        about: SharedString,
    },
    /// The newest of its words.
    Speaking {
        text: SharedString,
    },
    /// Somebody stopped it, and it does not speak again before somebody allows that.
    Stopped,
    Listening,
}

/// What somebody wants from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// To say what it raised its hand for.
    Speak,
    /// To keep that to itself.
    NotNow,
    Stop,
    /// To listen again after it was stopped.
    GoOn,
    Answer(SharedString),
    /// The task at this place is done, or is not done after all.
    Tick(usize),
}

pub type OnAsk = Rc<dyn Fn(Ask, &mut Window, &mut App)>;

impl Assistant {
    /// What the captions show, if they are on.
    pub fn captions(&self) -> Option<Words> {
        match &self.voice {
            Voice::Speaking { text } => Some(Words {
                name: self.name.clone(),
                text: text.clone(),
                is_assistant: true,
            }),
            _ => self.words.clone(),
        }
    }
}

impl Voice {
    pub fn shown(&self) -> &'static str {
        match self {
            Self::Hand { .. } => "挙手中",
            Self::Speaking { .. } => "発言中",
            Self::Stopped => "発言を停止中",
            Self::Listening => "聞いています",
        }
    }
}

/// Says before joining that the AI will be there.
pub fn joining_card(assistant: &Assistant) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(15.))
        .py(px(12.))
        .rounded(theme::SMALL_RADIUS)
        .border_1()
        .border_color(theme::LINE)
        .bg(theme::TINT)
        .child(orb(px(33.)))
        .child(
            div()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .typed(theme::Type::new(13., 700., 1.6))
                                .child(assistant.name.clone()),
                        )
                        .child(tag("AI")),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .typed(theme::Type::new(12., 400., 1.5))
                        .text_color(theme::QUIET)
                        .child(assistant.plan.clone()),
                ),
        )
}

/// The glowing ball that stands for the AI.
pub fn orb(size: Pixels) -> Div {
    sphere(size, false).shadow(vec![blurred(0., 0., 28., hex(0xff97573b))])
}

/// The ball while it speaks, or after somebody stopped it. `id` tells apart those that move.
pub fn orb_of(voice: &Voice, id: &'static str, size: Pixels, cx: &App) -> Div {
    match voice {
        Voice::Stopped => sphere(size, true).opacity(0.68),
        Voice::Speaking { .. } => div()
            .relative()
            .flex_none()
            .size(size)
            .child(breath(id, cx).absolute().inset_0())
            .child(orb(size))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(wave(id, theme::WHITE, cx)),
            ),
        Voice::Hand { .. } | Voice::Listening => orb(size),
    }
}

/// Three rings of light that grow and shrink behind the ball.
fn breath(id: &'static str, cx: &App) -> Div {
    const RISE: f32 = 1.2;
    let light =
        |blur: f32, spread: f32, color| blurred(0., 0., blur, color).spread_radius(px(spread));
    let lights = move |share: f32| -> Vec<BoxShadow> {
        let mix = |from: f32, to: f32| from + (to - from) * share;
        let alpha = |color: u32, from: u32, to: u32| {
            theme::fade(hex(color | 0xff), mix(from as f32, to as f32) / 255.)
        };
        vec![
            light(0., mix(2., 5.), alpha(0xffa96300, 0x32, 0x12)),
            light(mix(14., 0.), mix(0., 10.), alpha(0xffa75a00, 0x44, 0x09)),
            light(mix(0., 30.), 0., alpha(0xffb87000, 0x00, 0x88)),
        ]
    };
    if cx.reduce_motion() {
        return div();
    }
    let round = Animation::new(Duration::from_secs_f32(2. * RISE)).repeat();
    div().child(div().size_full().rounded_full().with_animation(
        SharedString::from(format!("{id}-light")),
        round.with_max_fps(MOTION_FPS),
        move |ball, round| {
            let share = if round > 0.5 {
                2. - 2. * round
            } else {
                2. * round
            };
            ball.shadow(lights(ease_in_out(share)))
        },
    ))
}

fn sphere(size: Pixels, is_grey: bool) -> Div {
    let edge = blurred(-1., -2., 4., hex(0xffefe288)).inset();
    div()
        .relative()
        .flex_none()
        .size(size)
        .rounded_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let size = bounds.size.width.as_f32();
                    if let Some(ball) = ball(size, window.scale_factor(), cx) {
                        let bounds = bounds.dilate(px(MARGIN));
                        let square = Corners::default();
                        let _ = window.paint_image(bounds, bounds, square, ball, 0, is_grey);
                    }
                },
            )
            .size_full(),
        )
        .when(!is_grey, |ball| {
            ball.child(div().absolute().inset_0().rounded_full().shadow(vec![edge]))
        })
}

/// gpui has no radial gradients, so the ball is a picture. There is one for each size on the screen.
fn ball(size: f32, scale: f32, cx: &App) -> Option<Arc<RenderImage>> {
    type Balls = HashMap<(u32, u32), Option<Arc<RenderImage>>>;
    thread_local! {
        static BALLS: RefCell<Balls> = RefCell::default();
    }
    let key = (size.to_bits(), scale.to_bits());
    let draw = || {
        let renderer = cx.svg_renderer();
        let ball = renderer.parse_svg(source(size).as_bytes())?;
        let side = DevicePixels(((size + 2. * MARGIN) * scale).round() as i32);
        renderer.render_parsed(&ball, SvgSize::ExactSize(rectangle(side, side)))
    };
    BALLS.with_borrow_mut(|balls| {
        let ball = balls.entry(key).or_insert_with(|| {
            draw()
                .inspect_err(|error| tracing::warn!(%error, "the AI's sign could not be drawn"))
                .ok()
        });
        ball.clone()
    })
}

fn source(size: f32) -> String {
    let full = size + 2. * MARGIN;
    let radius = size / 2.;
    // Two lights: each is an ellipse that is lit on one side and has a bright line there.
    let (upper_w, upper_h) = (size * 0.48, size * 0.36);
    let (lower_w, lower_h) = (size * 0.46, size * 0.265);
    let (upper_y, lower_y) = (size * 0.44, size * 0.665);
    let upper_line = upper_h - 2.;
    let lower_line = lower_h - 1.;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{full}" height="{full}" viewBox="-{MARGIN} -{MARGIN} {full} {full}">
<defs>
<radialGradient id="body" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="translate({bx} {by}) scale({brx} {bry})">
<stop stop-color="#f38095"/><stop offset=".4" stop-color="#cf6659"/><stop offset="1" stop-color="#903d6d"/>
</radialGradient>
<radialGradient id="sun" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="translate({sx} {sy}) scale({srx} {sry})">
<stop stop-color="#fff3cb"/><stop offset=".38" stop-color="#ffb275"/><stop offset=".61" stop-color="#ffb275" stop-opacity="0"/>
</radialGradient>
<linearGradient id="upper" x2="0" y2="1">
<stop offset=".5" stop-color="#fff" stop-opacity="0"/><stop offset="1" stop-color="#fff" stop-opacity=".22"/>
</linearGradient>
<linearGradient id="lower" x2="0" y2="1">
<stop stop-color="#fff" stop-opacity=".376"/><stop offset=".7" stop-color="#fff" stop-opacity="0"/>
</linearGradient>
<filter id="soft" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="1"/></filter>
</defs>
<circle cx="{radius}" cy="{radius}" r="{radius}" fill="url(#body)"/>
<circle cx="{radius}" cy="{radius}" r="{radius}" fill="url(#sun)"/>
<g transform="translate({radius} {upper_y}) rotate(-40)"><g filter="url(#soft)">
<path fill="url(#upper)" d="M-{upper_w} 0A{upper_w} {upper_h} 0 0 1 {upper_w} 0A{upper_w} {upper_line} 0 0 1 -{upper_w} 0Z"/>
<path fill="#fff" fill-opacity=".533" d="M-{upper_w} 0A{upper_w} {upper_h} 0 0 0 {upper_w} 0A{upper_w} {upper_line} 0 0 1 -{upper_w} 0Z"/>
</g></g>
<g transform="translate({radius} {lower_y}) rotate(35)"><g filter="url(#soft)">
<path fill="url(#lower)" d="M-{lower_w} 0A{lower_w} {lower_line} 0 0 1 {lower_w} 0A{lower_w} {lower_h} 0 0 1 -{lower_w} 0Z"/>
<path fill="#fff" fill-opacity=".6" d="M-{lower_w} 0A{lower_w} {lower_h} 0 0 1 {lower_w} 0A{lower_w} {lower_line} 0 0 0 -{lower_w} 0Z"/>
</g></g>
</svg>"##,
        // An ellipse through the farthest corner is √2 times as large as one that touches the sides.
        bx = size * 0.8,
        by = size * 0.9,
        brx = size * 0.8 * std::f32::consts::SQRT_2,
        bry = size * 0.9 * std::f32::consts::SQRT_2,
        sx = size * 0.33,
        sy = size * 0.15,
        srx = size * 0.67 * std::f32::consts::SQRT_2,
        sry = size * 0.85 * std::f32::consts::SQRT_2,
    )
}
