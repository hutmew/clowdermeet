//! The people: all of them alike in the grid, or one large on the stage with the others beside it. In both, a shared
//! screen is larger than any of them.

use clowdermeet_protocol::ParticipantId;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, KeyDownEvent, Pixels, Rgba, Role, SharedString, TestSupportExt as _,
    Window, div, linear_color_stop, linear_gradient, px, relative,
};

use super::panel::panel_width;
use super::{Layout, RoomView};
use crate::call::{Member, VideoFeed, Voice};
use crate::ui::assistant::{Assistant, Place, card};
use crate::ui::button::{Button, Skin, focus_ring};
use crate::ui::captions::captions;
use crate::ui::icon::{self, Icon};
use crate::ui::parts::{avatar, initial, wave};
use crate::ui::space::Space;
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::room as words;

/// Where a picture is, which decides how its name and its corners look.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Grid,
    /// Alone on the stage.
    Large,
    /// The same for a shared screen.
    Screen,
    /// Beside or below what is large.
    Small,
}

/// How many pictures of the same size stand along the longer side, and how many along the shorter one.
fn nearly_square(count: usize) -> (usize, usize) {
    let long = (count as f32).sqrt().ceil() as usize;
    (long, count.div_ceil(long))
}

/// How many small pictures there are beside a large one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Amount {
    /// They do not grow into the places of those that are missing.
    Few,
    Usual,
    /// They scroll, so that they do not get too small to be of use.
    Many,
}

impl Amount {
    const PLACES: usize = 3;

    fn of(count: usize) -> Self {
        match count {
            ..Self::PLACES => Self::Few,
            5.. => Self::Many,
            _ => Self::Usual,
        }
    }
}

/// Small pictures that scroll get no smaller than this.
const LEAST: Pixels = px(79.);
/// How far an arrow key moves them.
const STEP: Pixels = px(87.);

/// The small pictures, with the screens that somebody shares while another one is large.
struct Small<'a> {
    people: Vec<&'a Member>,
    screens: Vec<&'a Member>,
    /// Beside each other, and otherwise below each other.
    lies: bool,
    gap: Pixels,
    /// Stands behind them.
    assistant: Option<AnyElement>,
}

/// What is on the floor.
struct People<'a> {
    /// Ourselves last. The others stay where they are, whoever speaks.
    everybody: Vec<&'a Member>,
    /// The one whose screen is large.
    shared: Option<&'a Member>,
    screens: Vec<&'a Member>,
}

impl RoomView {
    /// Without the panel, which stands beside it or lies over it.
    pub(super) fn render_people(
        &self,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (us, others): (Vec<_>, Vec<_>) =
            self.state.members.iter().partition(|member| member.is_self);
        let everybody: Vec<&Member> = others.into_iter().chain(us).collect();
        if let [alone] = everybody[..] {
            return match (&alone.screen, &alone.camera) {
                (Some(_), _) => self.render_large_screen(alone, space).into_any_element(),
                (None, Some(_)) => self
                    .render_tile(alone, Spot::Large, space, window, cx)
                    .into_any_element(),
                (None, None) => waiting(&alone.name, space).into_any_element(),
            };
        }
        let mut screens = everybody.iter().copied().filter(|who| who.shares_screen());
        let shared = screens.next();
        let people = People {
            screens: screens.collect(),
            shared,
            everybody,
        };
        match (self.layout, shared) {
            (Layout::Grid, None) => self.render_grid(people, space, window, cx),
            (Layout::Grid, Some(shared)) => {
                self.render_screen_and_people(shared, people, space, window, cx)
            }
            (Layout::Stage, _) => self.render_stage(people, space, window, cx),
        }
        .into_any_element()
    }

    /// The panel of a narrow window lies over the pictures, so nobody can use anything there.
    fn is_covered(&self, space: Space) -> bool {
        space.is_narrow() && self.panel().is_some()
    }

    fn render_grid(
        &self,
        People { everybody, .. }: People,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = match self.panel() {
            Some(_) if !space.is_narrow() => panel_width(self.layout, space),
            _ => px(0.),
        };
        let width = space.width - (space.margin() * 2. + panel).as_f32();
        let count = everybody.len();
        let (long, short) = nearly_square(count);
        // Four are two by two in every window.
        let across = match width < space.floor() && count != 4 {
            true => short,
            false => long,
        };
        let gap = match space.is_narrow() {
            true => px(8.),
            false => space.across(10., 1., 16.),
        };
        let tiles = everybody.into_iter().enumerate().map(|(at, member)| {
            let (row, column) = (at / across, at % across);
            let missing = across - (count - row * across).min(across);
            // Each takes two columns, so that a last row with fewer of them can stand in the middle.
            let first = (1 + missing + 2 * column) as i16;
            self.render_tile(member, Spot::Grid, space, window, cx)
                .row_start(1 + row as i16)
                .col_start(first)
                .col_end(first + 2)
        });
        let tiles: Vec<_> = tiles.collect();
        self.upon_each_other(space)
            .child(
                div()
                    .grid()
                    .flex_1()
                    .min_h_0()
                    .grid_cols(2 * across as u16)
                    .grid_rows(count.div_ceil(across) as u16)
                    .gap(gap)
                    .children(tiles),
            )
            .children(self.render_assistant_below(space, cx))
            .children(self.words().map(|words| {
                let above = match (space.is_narrow(), self.assistant_below(space)) {
                    (true, _) => 0.19,
                    (false, Some(_)) => 0.28,
                    (false, None) => 0.12,
                };
                captions(words, above, Layout::Grid, space)
            }))
    }

    /// The grid while somebody shares a screen: that, and everybody in a strip below it.
    fn render_screen_and_people(
        &self,
        shared: &Member,
        people: People,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (least, percent, most) = match space {
            _ if space.is_small() => (82., 14., 0.25),
            _ if !space.is_narrow() && space.height <= 740. => (78., 15., 0.22),
            _ => (88., 17., 0.22),
        };
        let strip = Small {
            people: people.everybody,
            screens: people.screens,
            lies: true,
            gap: space.gap(),
            assistant: None,
        };
        let strip = self
            .render_small(strip, space, window, cx)
            .h(space.down(least, percent, f32::MAX))
            .min_h(px(least))
            .max_h(relative(most));
        self.upon_each_other(space)
            .child(
                large_place()
                    .child(self.render_large_screen(shared, space))
                    .children(self.render_words_on_stage(space)),
            )
            .child(strip)
            .children(self.render_assistant_below(space, cx))
    }

    fn upon_each_other(&self, space: Space) -> Div {
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap(px(if space.is_narrow() { 8. } else { 12. }))
    }

    /// The AI participant has its place in the panel while that is open.
    fn assistant_below(&self, space: Space) -> Option<&Assistant> {
        self.assistant
            .as_ref()
            .filter(|_| self.panel().is_none() && !space.is_narrow())
    }

    fn render_assistant_below(
        &self,
        space: Space,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let assistant = self.assistant_below(space)?;
        Some(card(assistant, Place::Under, space, self.on_ask(), cx))
    }

    fn render_words_on_stage(&self, space: Space) -> Option<impl IntoElement + use<>> {
        let above = if space.is_small() { 0.07 } else { 0.1 };
        Some(captions(self.words()?, above, Layout::Stage, space))
    }

    fn render_stage(
        &self,
        people: People,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let People {
            everybody,
            shared,
            screens,
        } = people;
        // Beside a shared screen nobody is large.
        let large = self.large().filter(|_| shared.is_none());
        let is_small = |who: &&Member| large.is_none_or(|large| large.id != who.id);
        let small: Vec<_> = everybody.into_iter().filter(is_small).collect();
        let panel = self.panel().is_some() && !space.is_narrow();
        let gap = match space {
            _ if space.is_narrow() => px(10.),
            _ if space.is_up_to(1100.) && panel => px(9.),
            _ => px(14.),
        };
        let stage = large_place()
            .children(shared.map(|shared| self.render_large_screen(shared, space)))
            .children(large.map(|large| self.render_tile(large, Spot::Large, space, window, cx)))
            .children(self.render_words_on_stage(space));
        let assistant = self
            .assistant
            .as_ref()
            .filter(|_| !space.is_narrow())
            .map(|assistant| {
                let place = Place::Beside {
                    others: small.len(),
                    panel,
                    captions: self.words().is_some(),
                };
                card(assistant, place, space, self.on_ask(), cx).into_any_element()
            });
        let lies = space.is_narrow();
        let film = Small {
            people: small,
            screens,
            lies,
            gap: if lies { px(8.) } else { space.gap() },
            assistant,
        };
        let film = self.render_small(film, space, window, cx);
        let film = match lies {
            true => {
                let (least, percent, most) = match space.is_small() {
                    true => (82., 14., 0.25),
                    false => (80., 17., 0.26),
                };
                film.h(space.down(least, percent, f32::MAX))
                    .min_h(px(least))
                    .max_h(relative(most))
            }
            false => film.h_full().w(match (panel, space.is_up_to(1100.)) {
                (true, true) => px(164.),
                (true, false) => space.across(176., 17., 275.),
                (false, _) => space.across(194., 21., 350.),
            }),
        };
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .when(lies, |floor| floor.flex_col())
            .gap(gap)
            .child(stage)
            .child(film)
    }

    /// Whoever places them says how high or how wide they are.
    fn render_small(
        &self,
        small: Small,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Small {
            people,
            screens,
            lies,
            gap,
            assistant,
        } = small;
        let count = people.len() + screens.len();
        let amount = Amount::of(count);
        let people = people
            .into_iter()
            .map(|member| self.render_tile(member, Spot::Small, space, window, cx));
        let mut tiles: Vec<Div> = people.collect();
        tiles.extend(
            screens
                .into_iter()
                .map(|member| self.render_small_screen(member, space)),
        );
        let missing = Amount::PLACES.saturating_sub(count);
        let scrolls = amount == Amount::Many;
        let row = div().id("others").flex_1().min_w_0().min_h_0().gap(gap);
        let row = match (lies, amount) {
            // Two columns for each, so that they can stand in the middle.
            (true, Amount::Few) => row
                .grid()
                .grid_cols(2 * Amount::PLACES as u16)
                .grid_rows(1)
                .children(tiles.into_iter().enumerate().map(|(at, tile)| {
                    let first = (1 + missing + 2 * at) as i16;
                    tile.col_start(first).col_end(first + 2)
                })),
            (true, _) => row
                .flex()
                .children(tiles.into_iter().map(|tile| match scrolls {
                    true => tile.min_w(LEAST),
                    false => tile,
                }))
                .when(scrolls, |row| row.overflow_x_scroll()),
            (false, _) => row
                .flex()
                .flex_col()
                .children(tiles.into_iter().map(|tile| match scrolls {
                    true => tile.min_h(LEAST),
                    false => tile,
                }))
                .children(assistant)
                .children((0..missing).map(|_| div().flex_1()))
                .when(scrolls || self.assistant.is_some(), |row| {
                    row.overflow_y_scroll()
                }),
        };
        // Nothing in it can take the keyboard beside a shared screen, and yet somebody may want to see all of them.
        let is_stop = scrolls
            && self.state.members.iter().any(Member::shares_screen)
            && !self.is_covered(space);
        let has_keyboard =
            is_stop && self.focus.others.is_focused(window) && window.last_input_was_keyboard();
        let row = row
            .when(scrolls, |row| row.track_scroll(&self.others_scroll))
            .test_support()
            .when(is_stop, |row| {
                row.role(Role::Group)
                    .aria_label("参加者の映像")
                    .track_focus(&self.focus.others)
                    .on_key_down(cx.listener(move |this, event, _, cx| {
                        this.scroll_others(event, lies, cx);
                    }))
            });
        let small = div()
            .relative()
            .flex()
            .flex_none()
            .child(row)
            .when(has_keyboard, |small| {
                small.child(focus_ring(space.radius()))
            });
        match (scrolls, lies) {
            (false, _) => small,
            (true, true) => small.horizontal_scrollbar(&self.others_scroll),
            (true, false) => small.vertical_scrollbar(&self.others_scroll),
        }
    }

    fn scroll_others(&mut self, event: &KeyDownEvent, lies: bool, cx: &mut Context<Self>) {
        let step = match (event.keystroke.key.as_str(), lies) {
            ("right", true) | ("down", false) => -STEP,
            ("left", true) | ("up", false) => STEP,
            _ => return,
        };
        let (mut at, most) = (self.others_scroll.offset(), self.others_scroll.max_offset());
        match lies {
            true => at.x = (at.x + step).clamp(-most.x, px(0.)),
            false => at.y = (at.y + step).clamp(-most.y, px(0.)),
        }
        self.others_scroll.set_offset(at);
        cx.stop_propagation();
        cx.notify();
    }

    /// What somebody shows. All of it can be seen, so it does not fill its place.
    fn render_large_screen(&self, member: &Member, space: Space) -> Div {
        let radius = space.radius();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(paper(radius))
            .children(self.render_screen(member, radius))
            .child(screen_plate(member, Spot::Screen, false, space))
    }

    /// One more screen while another one is large.
    fn render_small_screen(&self, member: &Member, space: Space) -> Div {
        let radius = space.radius();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(paper(radius))
            .children(self.render_screen(member, radius))
            .child(shade(radius))
            .child(edge(radius, px(1.), theme::TILE_LINE))
            .child(screen_plate(
                member,
                Spot::Small,
                self.has_little_room(space),
                space,
            ))
    }

    fn render_screen(&self, member: &Member, radius: Pixels) -> Option<AnyElement> {
        let id = format!("screen-{}", member.id);
        let name = words::screen_of(&full_name(member));
        self.render_picture(id, name, member.screen.as_ref()?, radius, theme::BG)
    }

    /// Fills the place in which it lies. `around` is the colour of that place.
    fn render_picture(
        &self,
        id: String,
        name: String,
        feed: &VideoFeed,
        radius: Pixels,
        around: Rgba,
    ) -> Option<AnyElement> {
        let tile = self.tiles.get(&feed.track)?;
        let picture = div()
            .id(SharedString::from(id))
            .role(Role::Video)
            .aria_label(name)
            .test_support()
            .absolute()
            .inset_0()
            .child(tile.clone())
            .child(corners(radius, around));
        Some(picture.into_any_element())
    }

    /// Somebody's camera in a small circle, or the first letter of their name. `place` tells several of them apart.
    pub(super) fn render_face(
        &self,
        place: &'static str,
        member: &Member,
        size: Pixels,
        around: Rgba,
    ) -> Div {
        let picture = member.camera.as_ref().and_then(|camera| {
            let id = format!("{place}-{}", member.id);
            let name = words::camera_of(&full_name(member));
            self.render_picture(id, name, camera, size / 2., around)
        });
        div()
            .relative()
            .flex_none()
            .size(size)
            // What is painted over the corners ends at the edge.
            .overflow_hidden()
            .child(avatar(&member.name, size))
            .children(picture)
    }

    /// For the names of the pictures beside the stage.
    fn has_little_room(&self, space: Space) -> bool {
        self.layout == Layout::Stage
            && (space.floor() < 460. || space.is_up_to(1100.) && self.panel().is_some())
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
        let group = SharedString::from(format!("tile-{}", member.id));
        let (letter, circle) = match spot {
            Spot::Small => (px(18.), px(44.)),
            _ => (space.across(20., 2., 38.), space.across(62., 7., 110.)),
        };
        let (line, color) = match (speaks, spot) {
            (true, Spot::Large) => (px(1.), theme::hex(0xffffff22)),
            (true, _) => (px(3.), theme::ACCENT),
            (false, _) => (px(1.), theme::TILE_LINE),
        };
        let picture = member.camera.as_ref().and_then(|camera| {
            let id = format!("camera-{}", member.id);
            let name = words::camera_of(&full_name(member));
            self.render_picture(id, name, camera, radius, theme::BG)
        });
        // Beside a shared screen nobody can be large.
        let can_be_large = !self.is_alone()
            && !self.state.members.iter().any(Member::shares_screen)
            && !self.is_covered(space);
        let pin = can_be_large.then(|| self.render_pin(member, &group, spot, space, window, cx));
        let plate = self.render_nameplate(member, spot, pin.is_some(), space, cx);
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
            .children(picture)
            .child(shade(radius))
            .child(edge(radius, line, color))
            .child(plate)
            .children(pin)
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
        let is_large = spot == Spot::Large;
        let pinned = is_large && self.pinned.as_ref() == Some(&member.id);
        let id = SharedString::from(format!("pin-{}", member.id));
        let focus = self.pins.get(&member.id).cloned();
        let has_keyboard = focus.as_ref().is_some_and(|focus| focus.is_focused(window))
            && window.last_input_was_keyboard();
        let (size, distance) = match spot {
            _ if space.is_small() => (26., 7.),
            Spot::Small => (30., 7.),
            _ => (36., 13.),
        };
        let name = match pinned {
            true => "固定を解除".into(),
            false => words::make_large(&member.name),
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
                    .when_some(focus, |button, focus| button.track_focus(&focus))
                    .size(px(size))
                    .icon(Icon::Pin, icon::SMALL)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pin(&person, window, cx);
                    })),
            )
    }

    fn render_nameplate(
        &self,
        member: &Member,
        spot: Spot,
        has_pin: bool,
        space: Space,
        cx: &mut Context<Self>,
    ) -> Div {
        let plate = Plate::of(spot, self.has_little_room(space), has_pin, space);
        let sign = match member.voice {
            Voice::Speaking => {
                let id = SharedString::from(format!("speaks-{}", member.id));
                Some(wave(id, theme::ACCENT, cx))
            }
            voice => plate.sign(voice_icon(voice)),
        };
        // In small pictures there is no room for this.
        let small = spot == Spot::Small;
        let scrolls = Amount::of(self.state.members.len()) == Amount::Many;
        let has_room = !(small && (space.is_up_to(940.) || self.layout == Layout::Grid && scrolls));
        let size = plate.words;
        let ourselves = (member.is_self && has_room).then(|| {
            div()
                .flex_none()
                .text_size(px(size * 0.9))
                .text_color(theme::NAMEPLATE_SELF)
                .child("あなた")
                .into_any_element()
        });
        let said = format!("{}　{}", member.name, words::voice(member.voice));
        plate.around(
            format!("name-{}", member.id),
            said,
            sign,
            div().min_w_0().truncate().child(member.name.clone()),
            ourselves,
        )
    }
}

/// The place of what is large.
fn large_place() -> Div {
    div().relative().flex().flex_1().min_w_0().min_h_0()
}

fn paper(radius: Pixels) -> Div {
    div().absolute().inset_0().rounded(radius).bg(theme::PAPER)
}

/// Darkens the lower part of a picture, where the name stands.
fn shade(radius: Pixels) -> Div {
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
        ))
}

fn edge(radius: Pixels, width: Pixels, color: Rgba) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .border(width)
        .border_color(color)
}

/// gpui cannot cut a video at its corners. So what is around it is painted over them: a frame around the
/// picture, with round corners on its inner side.
fn corners(radius: Pixels, around: Rgba) -> Div {
    // It shows for this much between the corner of the square and the arc.
    let width = (radius * 0.42).ceil();
    div()
        .absolute()
        .inset(-width)
        .rounded(radius + width)
        .border(width)
        .border_color(around)
}

/// What a name on a picture stands on.
struct Plate {
    /// Where it is.
    place: Div,
    /// The size of its words.
    words: f32,
    /// None if there is no room for it.
    icon: Option<f32>,
    beside: f32,
    above: f32,
    gap: f32,
    face: Rgba,
    radius: f32,
}

impl Plate {
    /// `tight` is for pictures beside the stage that have little room.
    fn of(spot: Spot, tight: bool, has_pin: bool, space: Space) -> Self {
        let words = match spot {
            Spot::Small if space.is_up_to(940.) => 10.,
            Spot::Small | Spot::Screen => 11.,
            _ if space.is_small() => 11.,
            _ if space.is_up_to(1100.) => 12.,
            _ => 13.,
        };
        let [beside, above, gap] = match spot {
            Spot::Small if space.is_up_to(940.) => [6., 4., 4.],
            Spot::Small if tight => [6., 3., 7.],
            Spot::Small => [8., 5., 7.],
            Spot::Large if space.is_small() => [9., 6., 5.],
            Spot::Large if space.is_narrow() => [9., 6., 7.],
            Spot::Large => [15., 8., 7.],
            Spot::Grid | Spot::Screen if space.is_small() => [7., 5., 5.],
            Spot::Grid | Spot::Screen => [10., 7., 7.],
        };
        let (face, radius) = match spot {
            Spot::Large => (theme::NAMEPLATE_LARGE, 30.),
            Spot::Small => (theme::NAMEPLATE, 6.),
            Spot::Grid | Spot::Screen => (theme::NAMEPLATE, 9.),
        };
        let place = match spot {
            Spot::Large => {
                let from = px(if space.is_narrow() { 10. } else { 18. });
                // The button stands beside the name.
                let free = px(if has_pin { 68. } else { 24. });
                div().top(from).left(from).right(free - from)
            }
            Spot::Small => {
                let [bottom, left] = match space.is_up_to(940.) {
                    true => [5., 5.],
                    false if tight => [5., 7.],
                    false => [8., 8.],
                };
                div().bottom(px(bottom)).left(px(left)).right(px(5.))
            }
            Spot::Grid | Spot::Screen if space.is_small() => {
                div().bottom(px(9.)).left(px(8.)).right(px(7.))
            }
            Spot::Grid | Spot::Screen => {
                let from = px(if space.is_up_to(1100.) { 10. } else { 14. });
                div().bottom(from).left(from).right(px(24.) - from)
            }
        };
        let icon = match space.is_small() {
            true if spot == Spot::Small => None,
            true => Some(14.),
            false => Some(15.),
        };
        Self {
            place,
            words,
            icon,
            beside,
            above,
            gap,
            face,
            radius,
        }
    }

    fn sign(&self, icon: Icon) -> Option<AnyElement> {
        let size = px(self.icon?);
        Some(icon.view(size, theme::WHITE).into_any_element())
    }

    /// `said` is for those who do not see it.
    fn around(
        self,
        id: String,
        said: String,
        sign: Option<AnyElement>,
        name: Div,
        behind: Option<AnyElement>,
    ) -> Div {
        self.place.absolute().flex().child(
            div()
                .id(SharedString::from(id))
                .role(Role::Figure)
                .aria_label(said)
                .test_support()
                .flex()
                .items_center()
                .min_w_0()
                .gap(px(self.gap))
                .px(px(self.beside))
                .py(px(self.above))
                .rounded(px(self.radius))
                .bg(self.face)
                .typed(Type::new(self.words, 550., 1.4))
                .text_color(theme::WHITE)
                .children(sign)
                .child(name)
                .children(behind),
        )
    }
}

fn screen_plate(member: &Member, spot: Spot, tight: bool, space: Space) -> Div {
    let plate = Plate::of(spot, tight, false, space);
    let sign = plate.sign(Icon::Share);
    let said = words::screen_plate(&member.name);
    // A long name gives way to the words behind it.
    let behind = said[member.name.len()..].to_owned();
    let name = div()
        .flex()
        .min_w_0()
        .child(div().min_w_0().truncate().child(member.name.clone()))
        .child(div().flex_none().child(behind));
    plate.around(format!("screen-name-{}", member.id), said, sign, name, None)
}

pub(super) fn voice_icon(voice: Voice) -> Icon {
    match voice {
        Voice::Absent | Voice::Muted => Icon::Muted,
        Voice::Quiet | Voice::Speaking => Icon::Mic,
    }
}

/// For places without a mark of its own for ourselves.
pub(super) fn full_name(member: &Member) -> String {
    match member.is_self {
        true => words::ourselves(&member.name),
        false => member.name.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The same numbers as in the web client.
    #[test]
    fn any_number_of_people_fills_the_floor() {
        for (count, sides) in [
            (2, (2, 1)),
            (3, (2, 2)),
            (4, (2, 2)),
            (5, (3, 2)),
            (6, (3, 2)),
            (7, (3, 3)),
            (10, (4, 3)),
            (16, (4, 4)),
            (17, (5, 4)),
        ] {
            assert_eq!(nearly_square(count), sides, "{count}");
        }
    }

    #[test]
    fn one_or_two_small_pictures_do_not_grow() {
        let amounts = [1, 2, 3, 4, 5, 20].map(Amount::of);
        use Amount::*;
        assert_eq!(amounts, [Few, Few, Usual, Usual, Many, Many]);
    }
}
