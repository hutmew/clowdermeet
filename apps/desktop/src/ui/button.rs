//! The buttons of the design.

use gpui_kit::base::motion::transition;
use gpui_kit::base::{Button as Bare, Selectable};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, MouseButton, Pixels, Rgba, Role,
    SharedString, StyleRefinement, Window, div, px, relative,
};

use super::icon::Icon;
use super::theme::{self, Type, Typed as _};

/// How a button looks at rest and under the pointer.
#[derive(Clone, Copy, Debug)]
pub struct Skin {
    pub face: Rgba,
    pub face_hover: Rgba,
    pub line: Rgba,
    pub ink: Rgba,
    pub ink_hover: Rgba,
    pub radius: Pixels,
    pub words: Type,
}

impl Skin {
    /// Only its words or its icon, until the pointer is on it.
    pub const BARE: Self = Self {
        face: theme::fade(theme::OVER, 0.),
        face_hover: theme::OVER,
        line: theme::CLEAR,
        ink: theme::TEXT,
        ink_hover: theme::TEXT,
        radius: theme::SMALL_RADIUS,
        words: theme::BUTTON,
    };
    /// An icon that is not the first thing to look at.
    pub const QUIET: Self = Self {
        ink: theme::QUIET,
        ..Self::BARE
    };
    pub const NORMAL: Self = Self {
        face: theme::OVER,
        face_hover: theme::FLOAT,
        line: theme::LINE,
        ..Self::BARE
    };
    /// Below a few quiet words that stand where a list would be.
    pub const BELOW_QUIET: Self = Self {
        ink: theme::QUIET,
        ink_hover: theme::QUIET,
        ..Self::NORMAL
    };
    /// What the page is for. There is one on it.
    pub const PRIMARY: Self = Self {
        face: theme::ACTION,
        face_hover: theme::brighten(theme::ACTION, 1.08),
        ink: theme::INK,
        ink_hover: theme::brighten(theme::INK, 1.08),
        radius: px(28.),
        words: theme::BUTTON_WIDE,
        ..Self::BARE
    };
    /// Only its words, for what few people need.
    pub const PLAIN: Self = Self {
        face_hover: theme::CLEAR,
        ink: theme::ACCENT,
        ink_hover: theme::ACCENT,
        ..Self::BARE
    };
    pub const DANGER: Self = Self {
        face: theme::RED_BG,
        face_hover: theme::FLOAT,
        line: theme::LINE,
        ink: theme::RED,
        ink_hover: theme::RED,
        ..Self::BARE
    };
}

/// A button has a name for those who do not see it, even if it shows only an icon. Its size, padding
/// and place are set from outside with gpui's style methods. Its children are what it shows.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    name: SharedString,
    role: Role,
    skin: Skin,
    enabled: bool,
    busy: bool,
    on: Option<bool>,
    expanded: Option<bool>,
    tip: Option<SharedString>,
    focus: Option<FocusHandle>,
    style: StyleRefinement,
    children: Vec<Child>,
    on_click: Option<Click>,
}

enum Child {
    Any(AnyElement),
    /// Its colour changes with that of the words.
    Icon(Icon, Pixels),
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

struct Touch {
    focus: FocusHandle,
    hovered: bool,
    pressed: bool,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, skin: Skin) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            role: Role::Button,
            skin,
            enabled: true,
            busy: false,
            on: None,
            expanded: None,
            tip: None,
            focus: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
            on_click: None,
        }
    }

    pub fn name(&self) -> SharedString {
        self.name.clone()
    }

    /// For something that only looks like a button.
    pub fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }

    /// Puts an icon behind what the button already shows.
    pub fn icon(mut self, icon: Icon, size: Pixels) -> Self {
        self.children.push(Child::Icon(icon, size));
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Already doing what it was pressed for. It takes no second press and does not look disabled.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    /// For a button that switches something on and off. Its look comes from the skin.
    pub fn on(mut self, on: bool) -> Self {
        self.on = Some(on);
        self
    }

    /// For a button below which something opens and closes.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// Shows the name when the pointer rests on the button. For those that have no words.
    pub fn tip(self) -> Self {
        let name = self.name.clone();
        self.tip_of(name)
    }

    /// Shows this instead of the name.
    pub fn tip_of(mut self, tip: impl Into<SharedString>) -> Self {
        self.tip = Some(tip.into());
        self
    }

    /// For whoever has to move the keyboard to this button.
    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements.into_iter().map(Child::Any));
    }
}

/// So that a menu can open from it.
impl Selectable for Button {
    fn selected(self, _: bool) -> Self {
        self
    }

    fn is_selected(&self) -> bool {
        false
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { skin, id, name, .. } = self;
        let part = |part: &'static str| ElementId::NamedChild(id.clone().into(), part.into());
        let touch = window.use_keyed_state(part("touch"), cx, |_, cx| Touch {
            focus: cx.focus_handle(),
            hovered: false,
            pressed: false,
        });
        let Touch {
            focus,
            hovered,
            pressed,
        } = touch.read(cx);
        let focus = self.focus.unwrap_or_else(|| focus.clone());
        let (hovered, pressed) = (*hovered, *pressed);
        let live = self.enabled && !self.busy;
        let hovered = hovered && live;
        let mut ease = |channel, from: Rgba, to: Rgba| {
            let target = if hovered { 1. } else { 0. };
            let share = transition(part(channel), target, theme::quick(), window, cx);
            mix(from, to, share)
        };
        let face = ease("face", skin.face, skin.face_hover);
        let ink = ease("ink", skin.ink, skin.ink_hover);
        // A pressed button shrinks to 97.5% around its middle.
        let shrink = if pressed && live { 0.0125 } else { 0. };
        let shrink = transition(part("press"), shrink, theme::quick(), window, cx);
        let (face, ink) = match self.enabled {
            true => (face, ink),
            // The whole button fades, so its words fade into the page and not into its face.
            false if face.a == 1. => (
                theme::fade(face, FADED),
                theme::blend(ink, theme::PAPER, FADED),
            ),
            false => (theme::fade(face, FADED), theme::fade(ink, FADED)),
        };
        let focused = focus.is_focused(window) && window.last_input_was_keyboard();
        let press = |down: bool| {
            let touch = touch.clone();
            move |cx: &mut App| {
                touch.update(cx, |touch, cx| {
                    touch.pressed = down;
                    cx.notify();
                });
            }
        };
        let (down, up, up_outside) = (press(true), press(false), press(false));
        let mut button = Bare::new(id.clone())
            .accessibility_label(name)
            .role(self.role)
            .track_focus(&focus)
            .disabled(!live)
            .relative()
            .flex_none()
            .gap(px(7.))
            .whitespace_nowrap()
            .typed(skin.words)
            .text_color(ink)
            .on_hover(move |hovered, _, cx| {
                touch.update(cx, |touch, cx| {
                    touch.hovered = *hovered;
                    cx.notify();
                });
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| down(cx))
            .on_mouse_up(MouseButton::Left, move |_, _, cx| up(cx))
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| up_outside(cx))
            .when(live, |button| button.cursor_pointer())
            .when_some(self.on_click, |button, on_click| button.on_click(on_click))
            .when_some(self.on, |button, on| button.aria_toggled(on.into()))
            .when_some(self.expanded, |button, expanded| {
                button.aria_expanded(expanded)
            })
            .when_some(self.tip, |button, tip| {
                button.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(
                div()
                    .absolute()
                    .inset(relative(shrink))
                    .rounded(skin.radius)
                    .border_1()
                    .border_color(skin.line)
                    .bg(face),
            )
            .when(focused, |button| button.child(focus_ring(skin.radius)))
            .children(self.children.into_iter().map(|child| match child {
                Child::Any(child) => child,
                Child::Icon(icon, size) => icon.view(size, ink).into_any_element(),
            }));
        button.style().refine(&self.style);
        button
    }
}

/// What is left of something disabled.
const FADED: f32 = 0.52;

fn mix(from: Rgba, to: Rgba, share: f32) -> Rgba {
    let mix = |from: f32, to: f32| from + (to - from) * share;
    Rgba {
        r: mix(from.r, to.r),
        g: mix(from.g, to.g),
        b: mix(from.b, to.b),
        a: mix(from.a, to.a),
    }
}

/// A line of 3 at a distance of 3 around whatever has the keyboard. Lay it into that element, whose
/// corners have the given radius. Nothing around the element may clip it.
pub fn focus_ring(radius: Pixels) -> Div {
    ring(px(3.), px(3.), radius, theme::ACCENT)
}

pub fn ring(distance: Pixels, width: Pixels, radius: Pixels, color: Rgba) -> Div {
    div()
        .absolute()
        .inset(-(distance + width))
        .rounded(radius + distance + width)
        .border(width)
        .border_color(color)
}
