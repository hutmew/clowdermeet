//! Where the AI participant stands in the call, and the buttons to let it speak and to stop it.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Corners, Div, Pixels, RenderImage, Rgba, Role,
    SharedString, SvgSize, TestSupportExt as _, canvas, container_query, div, ease_in_out,
    linear_color_stop, linear_gradient, px, relative,
};

use super::{Ask, Assistant, OnAsk, Voice, orb_of};
use crate::ui::button::{Button, Skin};
use crate::ui::icon::Icon;
use crate::ui::parts::MOTION_FPS;
use crate::ui::space::Space;
use crate::ui::theme::{self, Type, Typed as _, blurred, hex};
use crate::ui::words::room::stop_speaking;

/// Where the card is, which decides how much of it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In the panel, over the notes.
    Panel,
    /// Under the grid, while the panel is closed.
    Under,
    /// Beside the stage, below the others.
    Beside {
        others: usize,
        panel: bool,
        captions: bool,
    },
    /// In a narrow window, between the pictures and the controls.
    Between { captions: bool },
}

pub fn card(assistant: &Assistant, place: Place, space: Space, ask: OnAsk, cx: &App) -> AnyElement {
    let Place::Beside {
        others,
        panel,
        captions,
    } = place
    else {
        let card = match place {
            Place::Panel => in_panel(assistant, space, ask, cx),
            Place::Between { captions } => between(assistant, captions, space, ask, cx),
            _ => under(assistant, space, ask, cx),
        };
        return named(assistant, card).into_any_element();
    };
    let assistant = assistant.clone();
    let gap = space.gap();
    // How much room there is depends on the height of all that stand beside the stage.
    div()
        .flex_1()
        .min_h(px(79.))
        .child(container_query(move |size, _, cx| {
            let height = (size.height + gap) * (others + 1) as f32 - gap;
            let row = Row {
                height: height.as_f32(),
                width: size.width.as_f32(),
                panel,
                captions,
            };
            named(&assistant, beside(&assistant, row, space, ask, cx))
        }))
        .into_any_element()
}

fn named(assistant: &Assistant, card: Div) -> impl IntoElement + use<> {
    card.id("assistant")
        .role(Role::Group)
        .aria_label(format!("音声で参加する AI {}", assistant.name))
        .test_support()
}

fn in_panel(assistant: &Assistant, space: Space, ask: OnAsk, cx: &App) -> Div {
    let low = space.height <= 850.;
    let lower = space.height <= 750.;
    let flat = space.is_low();
    let [beside, above] = match (low, lower) {
        (_, true) => [12., 10.],
        (true, _) => [12., 12.],
        _ => [15., 15.],
    };
    let [meter_top, meter_right] = match (low, lower) {
        (_, true) => [12., 12.],
        (true, _) => [17., 16.],
        _ => [23., 16.],
    };
    let orb = match (low, lower) {
        _ if flat => None,
        (_, true) => Some(29.),
        (true, _) => Some(36.),
        _ => Some(44.),
    };
    let words = match lower {
        true => Type::new(12., 400., 1.6),
        false => Type::new(13., 400., 1.6),
    };
    let text = said(assistant, words).filter(|_| !flat);
    let has_text = text.is_some();
    let about = about(assistant, orb, 14., cx, |name, state| match () {
        _ if flat => div().flex().flex_col().child(name).child(state),
        _ if lower => div()
            .flex()
            .items_center()
            .gap(px(13.))
            .child(name)
            .child(state),
        _ => div().child(name).child(state.mt(px(1.))),
    });
    let buttons = buttons(assistant, 34., 12., 12., !flat, ask);
    face(assistant, Face::Panel, px(13.))
        .px(px(beside + 1.))
        .py(px(above + 1.))
        .map(|card| match flat {
            true => card
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .child(about)
                .child(buttons),
            false => card
                .child(about)
                .children(text.map(|text| {
                    let [above, below] = if low { [8., 8.] } else { [11., 13.] };
                    text.mt(px(above)).mb(px(below))
                }))
                .child(buttons.when(!has_text, |buttons| {
                    buttons.mt(px(if low { 8. } else { 12. }))
                }))
                .child(
                    meter(assistant, 29., cx)
                        .absolute()
                        .top(px(meter_top + 1.))
                        .right(px(meter_right + 1.)),
                ),
        })
}

fn under(assistant: &Assistant, space: Space, ask: OnAsk, cx: &App) -> Div {
    let tight = space.is_up_to(1100.);
    let [beside, above, gap, orb, padding] = match tight {
        true => [11., 11., 10., 35., 10.],
        false => [14., 10., 12., 44., 12.],
    };
    let text = said(assistant, Type::new(12., 400., 1.6))
        .filter(|_| !space.is_up_to(940.) && !space.is_low());
    face(assistant, Face::Wide, px(13.))
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(gap))
        .px(px(beside + 1.))
        .py(px(above + 1.))
        .child(about(assistant, Some(orb), 14., cx, stacked))
        .children(text.map(|text| text.flex_1().min_w_0()))
        .child(buttons(assistant, 34., 12., padding, true, ask).flex_none())
}

/// How large everything is that stands beside the stage.
struct Row {
    height: f32,
    width: f32,
    panel: bool,
    captions: bool,
}

fn beside(assistant: &Assistant, row: Row, space: Space, ask: OnAsk, cx: &App) -> Div {
    let speaks = matches!(assistant.voice, Voice::Speaking { .. });
    let small = row.height < 590. || row.width < 232.;
    let tiny = row.height < 460. || row.width < 180.;
    let text = said(assistant, Type::new(12., 400., 1.5)).filter(|_| {
        // The captions already have the words that it says.
        !small && !row.panel && !(speaks && (row.captions || row.height < 704.))
    });
    let moves = speaks && row.captions && row.height >= 670.;
    let [gap, beside, above] = match small {
        true => [6., 8., 6.],
        false if assistant.voice == Voice::Listening => [10., 10., 10.],
        false => [8., 10., 10.],
    };
    let orb = match small {
        _ if tiny => 21.,
        true => 32.,
        false => 39.,
    };
    let name = if small { 13. } else { 14. };
    let about = about(
        assistant,
        Some(orb),
        name,
        cx,
        move |name, state| match tiny {
            true => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(name)
                .child(state),
            false => stacked(name, state),
        },
    );
    let [height, words, padding] = match small {
        true => [28., 11., 7.],
        false => [31., 12., 8.],
    };
    face(assistant, Face::Corner, space.radius())
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(gap))
        .px(px(beside + 1.))
        .py(px(above + 1.))
        .child(about.when(tiny, |about| about.gap(px(6.))))
        .children(moves.then(|| meter(assistant, 19., cx).my(px(1.))))
        .children(text.map(|text| text.text_center()))
        .child(
            buttons(assistant, height, words, padding, !tiny && !row.panel, ask)
                .w(relative(0.98))
                .max_w(px(245.)),
        )
}

fn between(assistant: &Assistant, captions: bool, space: Space, ask: OnAsk, cx: &App) -> Div {
    let small = space.is_small();
    let speaks = matches!(assistant.voice, Voice::Speaking { .. });
    let moves = speaks && captions && !space.is_low();
    let line = if small { 1.5 } else { 1.6 };
    let text = said(assistant, Type::new(12., 400., line))
        .filter(|_| !space.is_low() && !(speaks && captions));
    let name = if small { 13. } else { 14. };
    let about = about(assistant, Some(36.), name, cx, stacked).gap(px(8.));
    let padding = if small { 9. } else { 12. };
    let above = if space.is_low() { 6. } else { 10. };
    let buttons = buttons(assistant, 34., 12., padding, true, ask).flex_none();
    let meter = moves.then(|| meter(assistant, 18., cx).justify_center());
    let card = face(assistant, Face::Wide, px(13.))
        .px(px(13.))
        .py(px(above + 1.));
    match small {
        true => card
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(about)
                    .child(buttons),
            )
            .children(text.map(|text| text.mt(px(2.))))
            .children(meter.map(|meter| meter.my(px(2.)))),
        false => card
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(about)
            .children(text.map(|text| text.flex_1().min_w_0()))
            .children(meter.map(|meter| meter.flex_1()))
            .child(buttons),
    }
}

fn stacked(name: Div, state: Div) -> Div {
    div().child(name).child(state.mt(px(1.)))
}

/// The ball, the name and what it is doing.
fn about(
    assistant: &Assistant,
    orb: Option<f32>,
    size: f32,
    cx: &App,
    arrange: impl FnOnce(Div, Div) -> Div,
) -> Div {
    let voice = &assistant.voice;
    let (icon, color) = match voice {
        Voice::Hand { .. } => (Icon::Hand, theme::ACCENT),
        Voice::Speaking { .. } => (Icon::Volume, theme::ACCENT),
        Voice::Stopped => (Icon::Silent, theme::QUIET),
        Voice::Listening => (Icon::Mic, theme::QUIET),
    };
    let tag = div()
        .flex_none()
        .ml(px(1.))
        .px(px(5.))
        .py(px(2.))
        .rounded(px(6.))
        .bg(hex(0xffbf8c20))
        .typed(Type::new(10., 600., 1.3))
        .text_color(hex(0xffc290ff))
        .child("AI");
    // The smallest ball stands beside a name that has no room for more.
    let has_tag = orb.is_none_or(|orb| orb > 21.);
    let name = div()
        .flex()
        .items_center()
        .gap(px(7.))
        .child(
            div()
                .whitespace_nowrap()
                .typed(Type::new(size, 620., 1.6))
                .child(assistant.name.clone()),
        )
        .children(has_tag.then_some(tag));
    let state = div()
        .flex()
        .items_center()
        .gap(px(5.))
        .whitespace_nowrap()
        .typed(Type::new(11., 600., 1.6))
        .text_color(color)
        .child(icon.view(px(14.), color))
        .child(voice.shown());
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(11.))
        .children(orb.map(|size| orb_of(voice, "card-orb", px(size), cx)))
        .child(arrange(name, state))
}

/// What it wants to speak about, or what it is saying.
fn said(assistant: &Assistant, words: Type) -> Option<Div> {
    let (text, weight) = match &assistant.voice {
        Voice::Hand { about } => (about, words.weight),
        Voice::Speaking { text } => (text, 500.),
        Voice::Stopped | Voice::Listening => return None,
    };
    Some(div().typed(Type { weight, ..words }).child(text.clone()))
}

fn buttons(
    assistant: &Assistant,
    height: f32,
    size: f32,
    padding: f32,
    icons: bool,
    ask: OnAsk,
) -> Div {
    let name = &assistant.name;
    let button = |id: &'static str, icon: Option<Icon>, words: SharedString, spoken: String| {
        let main = icon.is_some() && assistant.voice != Voice::Stopped;
        let (skin, weight) = if main { (MAIN, 650.) } else { (OTHER, 550.) };
        let skin = Skin {
            words: Type::new(size, weight, 1.4),
            ..skin
        };
        let request = match id {
            "assistant-not-now" => Ask::NotNow,
            "assistant-stop" => Ask::Stop,
            "assistant-go-on" => Ask::GoOn,
            _ => Ask::Speak,
        };
        let ask = ask.clone();
        let button = Button::new(id, spoken, skin)
            .min_h(px(height))
            // A button has its line inside, which takes no room here.
            .px(px(padding + 1.))
            .on_click(move |_, window, cx| ask(request.clone(), window, cx));
        match icon.filter(|_| icons) {
            Some(icon) => button.icon(icon, px(15.)),
            None => button,
        }
        .child(words)
    };
    let row = div().flex().items_center().gap(px(8.));
    match assistant.voice {
        Voice::Hand { .. } => row
            .child(
                button(
                    "assistant-speak",
                    Some(Icon::Volume),
                    "発言を許可".into(),
                    format!("{name}の発言を許可"),
                )
                .flex_grow_1(),
            )
            .child(button(
                "assistant-not-now",
                None,
                "見送る".into(),
                "見送る".into(),
            )),
        Voice::Speaking { .. } => row.child(
            button(
                "assistant-stop",
                Some(Icon::Stop),
                "発言を止める".into(),
                stop_speaking(name),
            )
            .flex_grow_1(),
        ),
        Voice::Stopped => row.child(
            button(
                "assistant-go-on",
                Some(Icon::Mic),
                "停止を解除".into(),
                format!("{name}の発言停止を解除"),
            )
            .flex_grow_1(),
        ),
        Voice::Listening => row.child(
            button(
                "assistant-speak",
                Some(Icon::Wave),
                format!("{name}に聞く").into(),
                format!("{name}に聞く"),
            )
            .flex_grow_1(),
        ),
    }
}

/// How loud it is. Only a sign: the lines do not follow a real voice.
fn meter(assistant: &Assistant, height: f32, cx: &App) -> Div {
    const LINES: usize = 25;
    const RISE: f32 = 0.52;
    let level = move |at: usize| {
        let place = at as f32;
        let hill = (place * 0.46).sin().powi(2) * (place * std::f32::consts::PI / 24.).sin();
        (12. + hill * 85.).round() / 100.
    };
    let line = move |share: f32, color: Rgba| {
        div()
            .flex_none()
            .w(px(2.))
            .h(px(height * share))
            .rounded(px(1.))
            .bg(color)
    };
    let row = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.))
        .h(px(height));
    let place = |row: Div, share: fn(usize) -> f32, color| {
        row.children((0..LINES).map(|at| line(share(at), color)))
    };
    match assistant.voice {
        Voice::Hand { .. } => {
            let color = theme::fade(theme::ACCENT, 0.53);
            row.children((0..LINES).map(|at| line(level(at), color)))
        }
        Voice::Speaking { .. } if cx.reduce_motion() => {
            row.children((0..LINES).map(|at| line(level(at), theme::ACCENT)))
        }
        Voice::Speaking { .. } => {
            let round = Animation::new(Duration::from_secs_f32(2. * RISE)).repeat();
            div().flex().h(px(height)).child(row.with_animation(
                "meter",
                round.with_max_fps(MOTION_FPS),
                {
                    move |row, round| {
                        row.children((0..LINES).map(|at| {
                            // Each line is a little ahead of the one before it.
                            let ahead = at as f32 * 0.15 / RISE;
                            let now = (2. * round + ahead) % 2.;
                            let now = if now > 1. { 2. - now } else { now };
                            let share = match now {
                                ..0.7 => 0.2 + 0.8 * ease_in_out(now / 0.7),
                                _ => 1. - 0.37 * ease_in_out((now - 0.7) / 0.3),
                            };
                            line(level(at) * share, theme::ACCENT)
                        }))
                    }
                },
            ))
        }
        Voice::Stopped => place(row, |_| 0.12, theme::fade(theme::QUIET, 0.18)),
        Voice::Listening => place(
            row,
            |at| if at % 3 == 2 { 0.2 } else { 0.12 },
            theme::fade(theme::ACCENT, 0.53),
        ),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Face {
    /// In the panel, where it keeps its warm colours even after somebody stopped the AI.
    Panel,
    Wide,
    /// Darker, with the light in its upper left corner.
    Corner,
}

/// Everything behind the words.
fn face(assistant: &Assistant, face: Face, radius: Pixels) -> Div {
    let layer = || div().absolute().inset_0().rounded(radius);
    let card = div().relative();
    if assistant.voice == Voice::Stopped && face != Face::Panel {
        return card.child(layer().bg(theme::TINT).border_1().border_color(theme::LINE));
    }
    let speaks = matches!(assistant.voice, Voice::Speaking { .. });
    let (ground, line) = match face {
        Face::Panel | Face::Wide => (
            linear_gradient(
                128.,
                linear_color_stop(hex(0x2e2830ff), 0.),
                linear_color_stop(hex(0x1d2330ff), 1.),
            ),
            hex(0xffb97a38),
        ),
        Face::Corner => (hex(0x1f202aff).into(), hex(0xffb67835)),
    };
    let light = canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            if let Some(light) = light(face, cx) {
                let round = Corners::all(radius);
                let _ = window.paint_image(bounds, bounds, round, light, 0, false);
            }
        },
    );
    card.child(
        layer()
            .bg(ground)
            .when(speaks, |layer| {
                layer.shadow(vec![blurred(0., 0., 24., hex(0xfbb67a0e))])
            })
            .child(light.size_full()),
    )
    .map(|card| match (speaks, face) {
        (true, Face::Panel) => card.child(layer().border_1().border_color(line)).child(
            layer()
                .inset(px(1.))
                .rounded(radius - px(1.))
                .border_1()
                .border_color(SPEAKS),
        ),
        (true, _) => card.child(layer().border_2().border_color(SPEAKS)),
        (false, _) => card.child(layer().border_1().border_color(line)),
    })
}

/// Around the card while the AI speaks.
const SPEAKS: Rgba = hex(0xffb478ff);

/// gpui has no radial gradients. This one stretches with the card, so a single small picture does for
/// every size.
fn light(face: Face, cx: &App) -> Option<Arc<RenderImage>> {
    type Lights = [Option<Option<Arc<RenderImage>>>; 3];
    thread_local! {
        static LIGHTS: RefCell<Lights> = RefCell::default();
    }
    // Where it is and how far it reaches, as shares of the card.
    let (x, y, reach, color, strength) = match face {
        Face::Panel | Face::Wide => (0.07, 0., 0.76, "#ff9965", 0x1c as f32 / 255.),
        Face::Corner => (0.25, 0.2, 0.7, "#48312b", 1.),
    };
    let draw = || {
        // An ellipse through the farthest corner is √2 times as large as one that touches the sides.
        let far = |at: f32| at.max(1. - at) * std::f32::consts::SQRT_2;
        let source = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="128" viewBox="0 0 1 1" preserveAspectRatio="none"><defs>
<radialGradient id="light" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="translate({x} {y}) scale({} {})">
<stop stop-color="{color}" stop-opacity="{strength}"/><stop offset="{reach}" stop-color="{color}" stop-opacity="0"/>
</radialGradient></defs><rect width="1" height="1" fill="url(#light)"/></svg>"##,
            far(x),
            far(y),
        );
        let renderer = cx.svg_renderer();
        let drawing = renderer.parse_svg(source.as_bytes())?;
        renderer.render_parsed(&drawing, SvgSize::ScaleFactor(1.))
    };
    LIGHTS.with_borrow_mut(|lights| {
        lights[face as usize]
            .get_or_insert_with(|| {
                draw()
                    .inspect_err(
                        |error| tracing::warn!(%error, "the AI's light could not be drawn"),
                    )
                    .ok()
            })
            .clone()
    })
}

const MAIN: Skin = Skin {
    face: theme::ACTION,
    face_hover: theme::brighten(theme::ACTION, 1.13),
    ink: theme::INK,
    ink_hover: theme::brighten(theme::INK, 1.13),
    radius: px(40.),
    ..Skin::BARE
};
const OTHER: Skin = Skin {
    face: theme::OVER,
    face_hover: theme::brighten(theme::OVER, 1.13),
    line: theme::LINE,
    ink: theme::TEXT,
    ink_hover: theme::TEXT,
    ..MAIN
};
