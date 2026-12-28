//! The two ways to choose something in a form: one of a few that stand beside each other, and a box to tick.

use std::rc::Rc;

use clowdermeet_protocol::{GuestEntry, RecordingAccess};
use gpui_kit::base::{Checkbox, CheckboxState, Radio, RadioGroup};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Axis, Div, FocusHandle, Role, SharedString, TestSupportExt as _, Window, div, px,
};

use super::button::focus_ring;
use super::icon::Icon;
use super::theme::{self, Type, Typed as _};
use super::words;

pub type OnChoice<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

/// One of a few. Each has the id that it is found by, and what stands on it.
pub struct Segment<T> {
    pub id: &'static str,
    pub name: SharedString,
    pub value: T,
    /// Nobody can choose the others now.
    pub enabled: bool,
}

/// How people come in who are neither the host nor invited.
pub fn guest_entry(
    chosen: GuestEntry,
    choose: OnChoice<GuestEntry>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let options = [
        ("guest-entry-open", GuestEntry::Open),
        ("guest-entry-ask", GuestEntry::Ask),
        ("guest-entry-closed", GuestEntry::Closed),
    ]
    .map(|(id, value)| Segment {
        id,
        name: words::guest_entry_name(value).into(),
        value,
        enabled: true,
    });
    part("ゲストの参加")
        .child(switch(
            "guest-entry",
            "ゲストの参加",
            options,
            chosen,
            choose,
            window,
            cx,
        ))
        .child(helper(words::guest_entry_hint(chosen)))
}

pub const RECORDING_ACCESS: &str = "録画を見たり保存したりできる人";

/// `texts` is `LoginOptions.texts`.
pub fn recording_access(
    chosen: RecordingAccess,
    texts: bool,
    choose: OnChoice<RecordingAccess>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let options = [
        ("recording-access-hosts", RecordingAccess::Hosts),
        ("recording-access-everyone", RecordingAccess::Everyone),
    ]
    .map(|(id, value)| Segment {
        id,
        name: words::access_name(value).into(),
        value,
        enabled: true,
    });
    part(RECORDING_ACCESS)
        .child(switch(
            "recording-access",
            RECORDING_ACCESS,
            options,
            chosen,
            choose,
            window,
            cx,
        ))
        .when(chosen == RecordingAccess::Everyone, |part| {
            let hint = SharedString::from(words::access_hint(texts));
            part.child(
                helper(hint.clone())
                    .id("recording-access-hint")
                    .role(Role::Label)
                    .aria_label(hint)
                    .test_support(),
            )
        })
}

/// A part of a form with its heading.
pub fn part(heading: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .child(div().typed(theme::PART).child(heading))
}

/// What the thing above it means.
pub fn helper(text: impl Into<SharedString>) -> Div {
    div()
        .typed(theme::HELPER)
        .text_color(theme::QUIET)
        .child(text.into())
}

/// A few that stand beside each other, below `name`, which this only says to those who do not see it. It looks like the
/// choice between the two layouts of a call. For the keyboard it is one stop, and the arrows choose.
pub fn switch<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    name: &'static str,
    options: [Segment<T>; N],
    chosen: T,
    choose: OnChoice<T>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<T, N> {
    let focus = window
        .use_keyed_state(id, cx, |_, cx| [(); N].map(|()| cx.focus_handle()))
        .read(cx)
        .clone();
    switch_with(focus, id, name, options, chosen, choose, window)
}

/// The same for whoever gives the keyboard to one of them. `focus` has a handle for each.
pub fn switch_with<T: Copy + PartialEq + 'static, const N: usize>(
    focus: [FocusHandle; N],
    id: &'static str,
    name: &'static str,
    options: [Segment<T>; N],
    chosen: T,
    choose: OnChoice<T>,
    window: &Window,
) -> impl IntoElement + use<T, N> {
    let shows_ring = window.last_input_was_keyboard();
    let mut group = RadioGroup::new(SharedString::from(format!("{id}-choice")))
        .axis(Axis::Horizontal)
        .aria_label(name)
        .flex()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(24.))
        .border_1()
        .border_color(theme::LINE)
        .bg(theme::SWITCH);
    for (at, (option, focus)) in options.into_iter().zip(focus).enumerate() {
        let Segment {
            id,
            name,
            value,
            enabled,
        } = option;
        let is_chosen = value == chosen;
        let choose = choose.clone();
        let (words, ink) = match is_chosen {
            true => (Type::new(12., 650., 1.4), theme::INK),
            false => (Type::new(12., 550., 1.4), theme::QUIET),
        };
        let has_ring = shows_ring && focus.is_focused(window);
        group = group.child(
            Radio::new(id)
                .checked(is_chosen)
                .disabled(!enabled)
                .set_position(at + 1, N)
                .accessibility_label(name.clone())
                .track_focus(&focus)
                .on_change(move |_, _, window, cx| choose(value, window, cx))
                .relative()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_center()
                .min_h(px(32.))
                .px(px(10.))
                .rounded(px(18.))
                .text_center()
                .typed(words)
                .text_color(ink)
                .when(is_chosen, |radio| radio.bg(theme::ACTION))
                .when(enabled, |radio| radio.cursor_pointer())
                // As faded as a button that is off.
                .when(!enabled, |radio| radio.opacity(0.52))
                .when(enabled && !is_chosen, |radio| {
                    radio.hover(|style| style.bg(theme::OVER))
                })
                .child(name)
                .when(has_ring, |radio| radio.child(focus_ring(px(18.)))),
        );
    }
    group
}

/// A box to tick. `name` is for whoever does not see what stands around it.
#[derive(IntoElement)]
pub struct Tick {
    id: SharedString,
    name: SharedString,
    words: SharedString,
    on: bool,
    enabled: bool,
    change: OnChoice<bool>,
}

impl Tick {
    pub fn new(
        id: impl Into<SharedString>,
        words: impl Into<SharedString>,
        on: bool,
        change: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        let words = words.into();
        Self {
            id: id.into(),
            name: words.clone(),
            words,
            on,
            enabled: true,
            change: Rc::new(change),
        }
    }

    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = name.into();
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

impl RenderOnce for Tick {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus: FocusHandle = window
            .use_keyed_state(
                SharedString::from(format!("{}-focus", self.id)),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let has_ring = window.last_input_was_keyboard() && focus.is_focused(window);
        let (line, face) = match self.on {
            true => (theme::ACTION, theme::ACTION),
            false => (theme::QUIET, theme::CLEAR),
        };
        let square = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(16.))
            .rounded(px(4.))
            .border(px(1.4))
            .border_color(line)
            .bg(face)
            .when(self.on, |square| {
                square.child(Icon::Ticked.view(px(13.), theme::INK))
            })
            .when(has_ring, |square| square.child(focus_ring(px(4.))));
        let change = self.change;
        Checkbox::new(self.id)
            .checked(self.on)
            .disabled(!self.enabled)
            .accessibility_label(self.name)
            .track_focus(&focus)
            .on_change(move |state, _, window, cx| {
                change(state == CheckboxState::Checked, window, cx);
            })
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .min_h(px(38.))
            .typed(Type::new(12., 550., 1.4))
            .when(self.enabled, |tick| tick.cursor_pointer())
            .when(!self.enabled, |tick| tick.opacity(0.52))
            .child(square)
            .child(div().min_w_0().child(self.words))
    }
}
