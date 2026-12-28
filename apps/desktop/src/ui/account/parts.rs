//! What the pages and dialogs about accounts share: an input for one line, and the cards below the headings of the pages.

use std::future::Future;

use clowdermeet_protocol::Account;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Pixels, Role, SharedString,
    Subscription, TestSupportExt as _, Window, div, px,
};

use crate::api::Failure;
use crate::backend::{Backend, Reply};
use crate::ui::Go;
use crate::ui::button::Button;
use crate::ui::field::{State, field, first_chars, keep_within, unlabelled};
use crate::ui::icon::Icon;
use crate::ui::page::{Page, home_button, problem, sentences};
use crate::ui::space::Space;
use crate::ui::text::spaced;
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::account::{EMAIL, NAME};

/// One line that has to be filled in.
pub struct TextField {
    id: &'static str,
    label: &'static str,
    /// The server takes no more characters than this.
    most: usize,
    input: Entity<InputState>,
    /// Somebody wanted to go on without it.
    missing: bool,
    /// False if the label is only for those who do not see the field.
    shows_label: bool,
    hints: Vec<SharedString>,
    _input: Subscription,
}

/// The server takes no longer address than this.
pub const MOST_EMAIL: usize = 254;

/// Return: the form is done.
pub struct Send;

impl EventEmitter<Send> for TextField {}

impl TextField {
    pub fn email(id: &'static str, text: &str, window: &mut Window, cx: &mut App) -> Entity<Self> {
        Self::new(id, EMAIL, MOST_EMAIL, text, window, cx)
    }

    /// Of an account.
    pub fn name(id: &'static str, text: &str, window: &mut Window, cx: &mut App) -> Entity<Self> {
        Self::new(id, NAME, 64, text, window, cx)
    }

    /// For everything else. `most` is how many characters the server takes.
    pub fn new(
        id: &'static str,
        label: &'static str,
        most: usize,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| Self::made(id, label, most, text, window, cx))
    }

    fn made(
        id: &'static str,
        label: &'static str,
        most: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = first_chars(text, most);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        let subscription = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            match event {
                InputEvent::Change => {
                    input.update(cx, |input, cx| keep_within(input, this.most, window, cx));
                    this.missing = false;
                    cx.notify();
                }
                // An Enter that the input method hands back must not send half a name.
                InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => cx.emit(Send),
                _ => {}
            }
        });
        Self {
            id,
            label,
            most,
            input,
            missing: false,
            shows_label: true,
            hints: Vec::new(),
            _input: subscription,
        }
    }

    /// What to know about it, below the field.
    pub fn hint(&mut self, hint: impl Into<SharedString>) {
        self.hints.push(hint.into());
    }

    /// It stands in the field as long as that is empty, and not above it.
    pub fn hide_label(&mut self, window: &mut Window, cx: &mut App) {
        self.shows_label = false;
        let label = self.label;
        self.input
            .update(cx, |input, cx| input.set_placeholder(label, window, cx));
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// As it is now, without the spaces around it.
    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_owned()
    }

    /// Without the spaces around it. If nothing is left, it says that it has to be filled in and takes the keyboard.
    pub fn filled_in(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        if self.input.read(cx).is_composing() {
            return None;
        }
        let text = self.text(cx);
        if text.is_empty() {
            self.missing = true;
            self.focus(window, cx);
            cx.notify();
            return None;
        }
        Some(text)
    }

    pub fn is_blank(&self, cx: &App) -> bool {
        self.text(cx).is_empty()
    }

    pub fn set(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.missing = false;
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        cx.notify();
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = State::missing(self.missing);
        let field = match self.shows_label {
            true => field(self.id, self.label, &self.input, state, window, cx),
            false => {
                let field = unlabelled(self.id, self.label, &self.input, state, window, cx);
                div().flex().flex_col().gap(px(7.)).child(field)
            }
        };
        let hints = (!self.hints.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .typed(theme::HELPER)
                .text_color(theme::QUIET)
                .children(self.hints.iter().cloned())
        });
        field.children(hints)
    }
}

/// An answer that a page needs, and with it the account as it is now. Somebody else may have changed it.
pub fn with_account<T: 'static>(
    backend: &dyn Backend,
    answer: Reply<T>,
) -> impl Future<Output = Result<(Account, T), Failure>> + use<T> {
    let account = backend.account();
    async move { Ok((account.await?, answer.await?)) }
}

/// Below the title of a page on which somebody gets a login: what it is for, and what becomes of the login that is there,
/// if there is one.
pub fn lead(text: impl IntoElement, replaced: Option<String>) -> Div {
    let replaced = replaced.map(|text| {
        let text = SharedString::from(text);
        div()
            .id("logged-in-as")
            .role(Role::Status)
            .aria_label(text.clone())
            .test_support()
            .mt(px(10.))
            .max_w_full()
            .child(sentences(&text))
    });
    div()
        .flex()
        .flex_col()
        .items_center()
        .child(text)
        .children(replaced)
}

/// The heading of a page, and the way home beside it.
pub fn top(title: &'static str, page: &Page, space: Space) -> impl IntoElement + use<> {
    let heading = Type::new(26., 700., 1.4);
    let home = match space.is_small() {
        true => home_button().px(px(10.)).text_size(px(12.)),
        false => home_button(),
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .id("title")
                .role(Role::Heading)
                .aria_label(title)
                .test_support()
                .typed(heading)
                .child(spaced(title, px(heading.size * theme::HEADING_SPACING))),
        )
        .child(page.leads(home, Go::Home))
}

/// Something with a name, to which its caller still adds.
pub trait Card: StatefulInteractiveElement + Styled + ParentElement + IntoElement {}

impl<T: StatefulInteractiveElement + Styled + ParentElement + IntoElement> Card for T {}

/// The heading of a card.
pub fn card_heading(id: &'static str, title: &'static str) -> impl Card {
    let heading = Type::new(17., 700., 1.4);
    div()
        .id(id)
        .role(Role::Heading)
        .aria_level(2)
        .aria_label(title)
        .test_support()
        .typed(heading)
        .child(spaced(title, px(heading.size * theme::HEADING_SPACING)))
}

/// A card with a list. `keyboard` is the place in its heading for the keyboard when the line that had it is gone.
pub fn list_card(
    id: &'static str,
    title: &'static str,
    keyboard: &FocusHandle,
    why_not: Option<SharedString>,
    rows: Vec<AnyElement>,
    space: Space,
    window: &Window,
) -> impl Card + use<> {
    let (padding_y, padding_x) = match space {
        _ if space.is_small() => (20., 20.),
        _ if space.is_up_to(940.) => (24., 24.),
        _ => (30., 34.),
    };
    div()
        .id(id)
        .role(Role::Region)
        .aria_label(title)
        .test_support()
        .min_w_0()
        .px(px(padding_x))
        .py(px(padding_y))
        .rounded(theme::radius(window))
        .border_1()
        .border_color(theme::LINE)
        .bg(theme::PAPER)
        .child(
            card_heading("list-title", title)
                .track_focus(keyboard)
                .pb(px(18.))
                .border_b_1()
                .border_color(theme::LINE),
        )
        .children(why_not.map(|text| {
            div()
                .mt(px(14.))
                .mb(px(4.))
                .child(problem("list-problem", text))
        }))
        .child(div().flex().flex_col().children(rows))
}

/// One line of such a list. The heading has the line above the first one.
pub fn row(id: SharedString, is_first: bool, space: Space) -> impl Card {
    let small = space.is_small();
    div()
        .id(id)
        .role(Role::ListItem)
        .test_support()
        .flex()
        .items_center()
        .gap(px(if small { 6. } else { 9. }))
        .py(px(10.))
        .when(!is_first, |row| row.border_t_1().border_color(theme::LINE))
        .typed(Type::new(if small { 12. } else { 13. }, 400., 1.6))
}

/// The smaller line in it.
pub const BELOW: Type = Type::new(11., 400., 1.6);

/// One line about something that somebody can end: what it is, and smaller lines below that. Its caller adds what stands
/// at the end, for instance `end_button`.
pub fn entry(
    id: SharedString,
    is_first: bool,
    icon: Icon,
    title: SharedString,
    below: Vec<String>,
    space: Space,
) -> impl Card {
    let symbol = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(symbol_size(space))
        .rounded(px(10.))
        .bg(theme::SOFT)
        .child(icon.view(px(18.), theme::ACCENT));
    let said = [title.as_ref()].into_iter();
    let said = said.chain(below.iter().map(String::as_str));
    let said = said.collect::<Vec<_>>().join(" ");
    let about = div()
        .flex_1()
        .min_w_0()
        .child(div().truncate().typed(theme::PART).child(title))
        .child(
            div()
                .typed(BELOW)
                .text_color(theme::QUIET)
                .children(below.into_iter().map(|line| div().child(line))),
        );
    row(id, is_first, space)
        .aria_label(said)
        .child(symbol)
        .child(about)
}

/// The button at the end of such a line. In a small window it stands below the words, and as far from the left as they
/// are.
pub fn end_button(line: impl Card, button: Button, space: Space) -> AnyElement {
    let button = button.min_h(px(38.)).px(px(15.));
    match space.is_small() {
        true => {
            let below = div().flex().w_full().pl(symbol_size(space) + px(6.));
            line.flex_wrap()
                .child(below.child(button))
                .into_any_element()
        }
        false => line.child(button).into_any_element(),
    }
}

fn symbol_size(space: Space) -> Pixels {
    px(if space.is_small() { 30. } else { 36. })
}

/// The places for the keyboard at the buttons that end something, for a list from which a line goes away by that. `Id`
/// tells the lines apart.
pub struct Enders<Id>(Vec<(Id, Option<FocusHandle>)>);

impl<Id> Default for Enders<Id> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<Id: PartialEq> Enders<Id> {
    /// `lines` stand there from now on, each with whether it has such a button. If the line with the keyboard is gone, the
    /// one that has come into its place gets it, or else the one before, or else `otherwise`.
    pub fn show(
        &mut self,
        lines: impl IntoIterator<Item = (Id, bool)>,
        otherwise: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let before = std::mem::take(&mut self.0);
        let has_keyboard = |(_, ender): &(Id, Option<FocusHandle>)| {
            ender.as_ref().is_some_and(|ender| ender.is_focused(window))
        };
        let place = before.iter().position(has_keyboard);
        let lines = lines.into_iter().map(|(id, has_button)| {
            let known = before.iter().find(|(known, _)| *known == id);
            let known = known.and_then(|(_, ender)| ender.clone());
            let ender = has_button.then(|| known.unwrap_or_else(|| cx.focus_handle()));
            (id, ender)
        });
        self.0 = lines.collect();
        let Some(place) = place.filter(|place| self.get(&before[*place].0).is_none()) else {
            return;
        };
        let place = place.min(self.0.len());
        let mut near = self.0[place..].iter().chain(self.0[..place].iter().rev());
        let next = near.find_map(|(_, ender)| ender.as_ref());
        next.unwrap_or(otherwise).focus(window, cx);
    }

    /// None for a line without such a button.
    pub fn get(&self, id: &Id) -> Option<&FocusHandle> {
        let line = self.0.iter().find(|(known, _)| known == id);
        line.and_then(|(_, ender)| ender.as_ref())
    }

    /// No line has one.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|(_, ender)| ender.is_none())
    }
}
