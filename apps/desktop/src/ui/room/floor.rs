//! The people: all of them alike in the grid, or one large on the stage with the others beside it.

use clowdermeet_protocol::ParticipantId;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, Pixels, Role, SharedString, TestSupportExt as _, Window,
    div, linear_color_stop, linear_gradient, px, relative,
};

use super::{Layout, RoomView};
use crate::call::{Member, Voice};
use crate::ui::assistant::{Place, card};
use crate::ui::button::{Button, Skin};
use crate::ui::captions::captions;
use crate::ui::icon::{self, Icon};
use crate::ui::parts::{avatar, initial, wave};
use crate::ui::space::Space;
use crate::ui::theme::{self, Type, Typed as _};

/// Where a picture is, which decides how its name and its corners look.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Grid,
    /// Alone on the stage.
    Large,
    /// Beside the stage.
    Row,
}

/// Pictures beside the stage get no lower than this. If there are more, they scroll.
const LOWEST: Pixels = px(72.);

impl RoomView {
    /// Without the panel, which stands beside it.
    pub(super) fn render_people(
        &self,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.is_alone() {
            return waiting(&self.state.members[0].name, space).into_any_element();
        }
        match self.layout {
            Layout::Grid => self.render_grid(space, window, cx).into_any_element(),
            Layout::Stage => self.render_stage(space, window, cx).into_any_element(),
        }
    }

    fn render_grid(&self, space: Space, window: &mut Window, cx: &mut Context<Self>) -> Div {
        // Ourselves last. The others stay where they are, whoever speaks.
        let (us, others): (Vec<_>, Vec<_>) =
            self.state.members.iter().partition(|member| member.is_self);
        let people: Vec<_> = others.into_iter().chain(us).collect();
        let columns = (people.len() as f32).sqrt().ceil() as u16;
        let gap = match space.is_narrow() {
            true => px(8.),
            false => space.gap(),
        };
        let assistant = self
            .assistant
            .as_ref()
            .filter(|_| self.panel().is_none() && !space.is_narrow());
        let words = self.words();
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap(px(if space.is_narrow() { 8. } else { 12. }))
            .child(
                div()
                    .grid()
                    .flex_1()
                    .min_h_0()
                    .grid_cols(columns)
                    .grid_rows(people.len().div_ceil(columns.into()) as u16)
                    .gap(gap)
                    .children(
                        people
                            .into_iter()
                            .map(|member| self.render_tile(member, Spot::Grid, space, window, cx)),
                    ),
            )
            .children(
                assistant.map(|assistant| card(assistant, Place::Under, space, self.on_ask(), cx)),
            )
            .children(words.map(|words| {
                let above = match (space.is_narrow(), assistant.is_some()) {
                    (true, _) => 0.19,
                    (false, true) => 0.28,
                    (false, false) => 0.12,
                };
                captions(words, above, Layout::Grid, space)
            }))
    }

    fn render_stage(&self, space: Space, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(large) = self.large() else {
            return div();
        };
        let (us, others): (Vec<_>, Vec<_>) = self
            .state
            .members
            .iter()
            .filter(|member| member.id != large.id)
            .partition(|member| member.is_self);
        let people: Vec<_> = others.into_iter().chain(us).collect();
        let panel = self.panel().is_some() && !space.is_narrow();
        let gap = match space {
            _ if space.is_narrow() => px(10.),
            _ if space.is_up_to(1100.) && panel => px(9.),
            _ => px(14.),
        };
        let words = self.words();
        let has_words = words.is_some();
        let stage = div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.render_tile(large, Spot::Large, space, window, cx))
            .children(words.map(|words| {
                let above = if space.is_small() { 0.07 } else { 0.1 };
                captions(words, above, Layout::Stage, space)
            }));
        let assistant = self
            .assistant
            .as_ref()
            .filter(|_| !space.is_narrow())
            .map(|assistant| {
                let place = Place::Beside {
                    others: people.len(),
                    panel,
                    captions: has_words,
                };
                card(assistant, place, space, self.on_ask(), cx)
            });
        let row = div()
            .id("others")
            .flex()
            .flex_none()
            .map(|row| match space.is_narrow() {
                true => {
                    let (least, percent, most) = match space.is_small() {
                        true => (82., 14., 0.25),
                        false => (80., 17., 0.26),
                    };
                    row.h(space.down(least, percent, f32::MAX))
                        .min_h(px(least))
                        .max_h(relative(most))
                        .gap(px(8.))
                        .overflow_x_scroll()
                }
                false => row
                    .flex_col()
                    .h_full()
                    .w(match (panel, space.is_up_to(1100.)) {
                        (true, true) => px(164.),
                        (true, false) => space.across(176., 17., 275.),
                        (false, _) => space.across(194., 21., 350.),
                    })
                    .gap(space.gap())
                    .overflow_y_scroll(),
            })
            .children(people.into_iter().map(|member| {
                self.render_tile(member, Spot::Row, space, window, cx)
                    .flex_1()
                    .map(|tile| match space.is_narrow() {
                        true => tile.min_w(LOWEST),
                        false => tile.min_h(LOWEST),
                    })
            }))
            .children(assistant)
            .test_support();
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .when(space.is_narrow(), |floor| floor.flex_col())
            .gap(gap)
            .child(stage)
            .child(row)
    }

    fn render_tile(
        &self,
        member: &Member,
        spot: Spot,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let radius = space.radius();
        let speaks = member.voice == Voice::Speaking;
        let group = SharedString::from(format!("tile-{}", member.id.0));
        let (letter, circle) = match spot {
            Spot::Row => (px(18.), px(44.)),
            _ => (space.across(20., 2., 38.), space.across(62., 7., 110.)),
        };
        let (line, color) = match (speaks, spot) {
            (true, Spot::Large) => (px(1.), theme::hex(0xffffff22)),
            (true, _) => (px(3.), theme::ACCENT),
            (false, _) => (px(1.), theme::TILE_LINE),
        };
        let pin = self.render_pin(member, &group, spot, space, window, cx);
        let tight = space.floor() < 460. || space.is_up_to(1100.) && self.panel().is_some();
        div()
            .group(group)
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius)
                    .bg(theme::camera_off())
                    .child(initial(&member.name, circle, letter)),
            )
            .children(self.tiles.get(&member.id).map(|(_, tile)| {
                div()
                    .absolute()
                    .inset_0()
                    .child(tile.clone())
                    .child(corners(radius))
            }))
            // It would make what somebody shows hard to read.
            .when(!member.shares_screen(), |tile| {
                tile.child(
                    div()
                        .absolute()
                        .top(relative(0.62))
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .rounded_b(radius)
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(theme::hex(0x00000000), 0.),
                            linear_color_stop(theme::hex(0x00000055), 1.),
                        )),
                )
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(radius)
                    .border(line)
                    .border_color(color),
            )
            .child(nameplate(member, spot, tight, space, cx))
            .child(pin)
    }

    /// Seen when the pointer is on the picture or the keyboard on the button, and for as long as the
    /// person is pinned.
    fn render_pin(
        &self,
        member: &Member,
        group: &SharedString,
        spot: Spot,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let pinned = spot == Spot::Large && self.pinned.as_ref() == Some(&member.id);
        let id = ElementId::from(SharedString::from(format!("pin-{}", member.id.0)));
        let focus = window
            .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let has_keyboard = focus.is_focused(window) && window.last_input_was_keyboard();
        let (size, distance) = match spot {
            _ if space.is_small() => (26., 7.),
            Spot::Row => (30., 7.),
            _ => (36., 13.),
        };
        let name = match pinned {
            true => "固定を解除".into(),
            false => format!("{}を大きく表示", member.name),
        };
        let person: ParticipantId = member.id.clone();
        div()
            .absolute()
            .top(px(distance))
            .right(px(distance))
            .when(!pinned && !has_keyboard, |place| {
                place
                    .opacity(0.)
                    .group_hover(group.clone(), |place| place.opacity(1.))
            })
            .child(
                Button::new(id, name, if pinned { PINNED } else { PIN })
                    .on(pinned)
                    .tip()
                    .track_focus(&focus)
                    .size(px(size))
                    .icon(Icon::Pin, icon::SMALL)
                    .on_click(cx.listener(move |this, _, _, cx| this.pin(&person, cx))),
            )
    }
}

/// gpui cannot cut a video at its corners. So the page is painted over them: a frame around the
/// picture, with round corners on its inner side.
fn corners(radius: Pixels) -> Div {
    // The page shows for this much between the corner of the square and the arc.
    let width = (radius * 0.42).ceil();
    div()
        .absolute()
        .inset(-width)
        .rounded(radius + width)
        .border(width)
        .border_color(theme::BG)
}

/// `tight` is for pictures beside the stage that have little room.
fn nameplate(
    member: &Member,
    spot: Spot,
    tight: bool,
    space: Space,
    cx: &Context<RoomView>,
) -> Div {
    let shown = match spot {
        Spot::Row if space.is_small() => 10.,
        Spot::Row if space.is_up_to(940.) => 10.,
        Spot::Row => 11.,
        _ if space.is_small() => 11.,
        _ if space.is_up_to(1100.) => 12.,
        _ => 13.,
    };
    let [beside, above, gap] = match spot {
        Spot::Row if space.is_up_to(940.) => [6., 4., 4.],
        Spot::Row if tight => [6., 3., 7.],
        Spot::Row => [8., 5., 7.],
        Spot::Large if space.is_small() => [9., 6., 5.],
        Spot::Large if space.is_narrow() => [9., 6., 7.],
        Spot::Large => [15., 8., 7.],
        Spot::Grid if space.is_small() => [7., 5., 5.],
        Spot::Grid => [10., 7., 7.],
    };
    let (face, radius) = match spot {
        Spot::Large => (theme::NAMEPLATE_LARGE, 30.),
        Spot::Row => (theme::NAMEPLATE, 6.),
        Spot::Grid => (theme::NAMEPLATE, 9.),
    };
    let sign = match member.voice {
        Voice::Speaking => {
            let id = SharedString::from(format!("speaks-{}", member.id.0));
            Some(wave(id, theme::ACCENT, cx))
        }
        _ if spot == Spot::Row && space.is_small() => None,
        voice => {
            let size = if space.is_small() { 14. } else { 15. };
            Some(
                voice_icon(voice)
                    .view(px(size), theme::WHITE)
                    .into_any_element(),
            )
        }
    };
    // A long name gives way to these words.
    let what = member.shares_screen().then_some(" の画面");
    let ourselves = member.is_self && !(spot == Spot::Row && space.is_up_to(940.));
    let place = match spot {
        Spot::Large => {
            let from = px(if space.is_narrow() { 10. } else { 18. });
            div().top(from).left(from).right(px(24.) - from)
        }
        Spot::Row => {
            let [bottom, left] = match space.is_up_to(940.) {
                true => [5., 5.],
                false if tight => [5., 7.],
                false => [8., 8.],
            };
            div().bottom(px(bottom)).left(px(left)).right(px(5.))
        }
        Spot::Grid if space.is_small() => div().bottom(px(9.)).left(px(8.)).right(px(7.)),
        Spot::Grid => {
            let from = px(if space.is_up_to(1100.) { 10. } else { 14. });
            div().bottom(from).left(from).right(px(24.) - from)
        }
    };
    place.absolute().flex().child(
        div()
            .id(SharedString::from(format!("name-{}", member.id.0)))
            .role(Role::Figure)
            .aria_label(format!(
                "{}{}　{}",
                member.name,
                what.unwrap_or_default(),
                voice_name(member.voice)
            ))
            .test_support()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(gap))
            .px(px(beside))
            .py(px(above))
            .rounded(px(radius))
            .bg(face)
            .typed(Type::new(shown, 550., 1.4))
            .text_color(theme::WHITE)
            .children(sign)
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .child(div().min_w_0().truncate().child(member.name.clone()))
                    .children(what.map(|what| div().flex_none().child(what))),
            )
            .when(ourselves, |plate| {
                plate.child(
                    div()
                        .flex_none()
                        .text_size(px(shown * 0.9))
                        .text_color(theme::NAMEPLATE_SELF)
                        .child("あなた"),
                )
            }),
    )
}

pub(super) fn voice_icon(voice: Voice) -> Icon {
    match voice {
        Voice::Absent | Voice::Muted => Icon::Muted,
        Voice::Quiet | Voice::Speaking => Icon::Mic,
    }
}

pub(super) fn voice_name(voice: Voice) -> &'static str {
    match voice {
        Voice::Absent => "音声なし",
        Voice::Muted => "ミュート中",
        Voice::Quiet => "マイクオン",
        Voice::Speaking => "発言中",
    }
}

/// Nobody else is here yet.
fn waiting(name: &str, space: Space) -> Div {
    const HEADING: &str = "ほかの参加者を待っています";
    div()
        .flex()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(14.))
        .p(px(16.))
        .min_w_0()
        .min_h_0()
        .rounded(space.radius())
        .bg(theme::PAPER)
        .text_center()
        .child(avatar(name, px(88.)))
        .child(
            div()
                .id("waiting")
                .role(Role::Status)
                .aria_label(HEADING)
                .test_support()
                .typed(Type::new(17., 700., 1.4))
                .child(HEADING),
        )
        .child(
            div()
                .text_color(theme::QUIET)
                .child("参加者が入ると、ここに表示されます。"),
        )
}

const PIN: Skin = Skin {
    face: theme::PIN,
    face_hover: theme::PIN,
    ink: theme::WHITE,
    ink_hover: theme::TEXT,
    ..Skin::BARE
};
const PINNED: Skin = Skin {
    face: theme::ACTION,
    face_hover: theme::ACTION,
    ink: theme::INK,
    ink_hover: theme::INK,
    ..Skin::BARE
};
