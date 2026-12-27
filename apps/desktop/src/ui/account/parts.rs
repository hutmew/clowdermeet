//! What the pages and dialogs about accounts share: an input for an address or a name, and the cards below the
//! headings of the pages.

use std::future::Future;

use clowdermeet_protocol::Account;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Role, SharedString, Subscription,
    TestSupportExt as _, Window, div, px,
};

use crate::api::Failure;
use crate::backend::{Backend, Reply};
use crate::ui::Go;
use crate::ui::field::{State, field, first_chars, keep_within};
use crate::ui::page::{Page, home_button, problem};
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
    _input: Subscription,
}

/// Return: the form is done.
pub struct Send;

impl EventEmitter<Send> for TextField {}

impl TextField {
    pub fn email(id: &'static str, text: &str, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self::new(id, EMAIL, 254, text, window, cx))
    }

    /// Of an account.
    pub fn name(id: &'static str, text: &str, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self::new(id, NAME, 64, text, window, cx))
    }

    fn new(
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
            _input: subscription,
        }
    }

    /// Without the spaces around it. If nothing is left, it says that it has to be filled in and takes the keyboard.
    pub fn filled_in(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let input = self.input.read(cx);
        let text = input.value().trim().to_owned();
        if input.is_composing() {
            return None;
        }
        if text.is_empty() {
            self.missing = true;
            self.input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return None;
        }
        Some(text)
    }

    pub fn is_blank(&self, cx: &App) -> bool {
        self.input.read(cx).value().trim().is_empty()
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
        field(self.id, self.label, &self.input, state, window, cx)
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
