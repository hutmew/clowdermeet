//! A dialog over everything else in the window.

use gpui_kit::base::{Dialog, DialogPopup};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Entity, FocusHandle, Role, ScrollHandle, SharedString, TestSupportExt as _,
    Window, div, px,
};

use super::button::{Button, Skin};
use super::icon::{self, Icon};
use super::parts::{Tone, notice};
use super::secret::{PasswordField, Secrets};
use super::space::Space;
use super::theme::{self, Type, Typed as _};
use super::words::account::own::CURRENT_PASSWORD;

/// What there is of a dialog while it is open. It takes the keyboard when it opens.
pub struct Opened {
    focus: FocusHandle,
    before: Option<FocusHandle>,
    scroll: ScrollHandle,
}

impl Opened {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let before = window.focused(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            focus,
            before,
            scroll: ScrollHandle::new(),
        }
    }

    /// Instead of what had the keyboard before, for something that will not be there any more.
    pub fn back_to(mut self, focus: &FocusHandle) -> Self {
        self.before = Some(focus.clone());
        self
    }

    /// Takes the keyboard again, after something in the dialog that had it has gone away.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }

    /// Gives the keyboard back. Call it when the dialog goes away.
    pub fn close(self, window: &mut Window, cx: &mut App) {
        if let Some(before) = self.before {
            before.focus(window, cx);
        }
    }
}

/// What stands on a dialog. Only the content scrolls if the window is too low for all of it.
pub struct Sheet {
    pub id: &'static str,
    pub title: SharedString,
    pub content: AnyElement,
    /// Its buttons.
    pub foot: Option<AnyElement>,
    /// Not after a click beside it, where a slip of the hand would lose something. The keyboard and the button in its
    /// corner close it as always.
    pub stays_open: bool,
}

impl Sheet {
    /// `close` runs after Escape, after a click beside it unless it stays open, and after the button in its corner.
    pub fn render(
        self,
        opened: &Opened,
        close: impl Fn(&mut Window, &mut App) + Clone + 'static,
        window: &Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let Self {
            id,
            title,
            content,
            foot,
            stays_open,
        } = self;
        let space = Space::of(window, cx);
        let padding = px(if space.is_small() { 18. } else { 23. });
        let by_button = close.clone();
        let heading = div()
            .flex()
            .flex_none()
            .items_start()
            .justify_between()
            .gap(px(10.))
            .px(padding)
            .pt(padding)
            .pb(px(12.))
            .child(
                div()
                    .id("dialog-title")
                    .role(Role::Heading)
                    .aria_label(title.clone())
                    .min_w_0()
                    .pt(px(4.))
                    .typed(HEADING)
                    .child(title.clone()),
            )
            .child(
                Button::new("close-dialog", "閉じる", Skin::QUIET)
                    .tip()
                    .size(px(36.))
                    .mr(px(-8.))
                    .icon(Icon::Close, icon::NORMAL)
                    .on_click(move |_, window, cx| by_button(window, cx)),
            );
        let paper = div()
            .id(id)
            .test_support()
            .flex()
            .flex_col()
            .w(px(440.).min(window.viewport_size().width - px(36.)))
            .max_h(window.viewport_size().height - px(36.))
            .rounded(theme::radius(window))
            .border_1()
            .border_color(theme::LINE)
            .bg(theme::PAPER)
            .shadow(theme::shadow())
            .text_color(theme::TEXT)
            .typed(theme::BODY)
            .child(heading)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .child(
                        div()
                            .id("dialog-scroller")
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&opened.scroll)
                            .px(padding)
                            // Room for the ring around the first and the last control.
                            .pt(px(6.))
                            .pb(if foot.is_some() { px(6.) } else { padding })
                            .child(content),
                    )
                    .vertical_scrollbar(&opened.scroll),
            )
            .children(foot.map(|foot| {
                div()
                    .flex_none()
                    .px(padding)
                    .pt(px(14.))
                    .pb(padding)
                    .child(foot)
            }));
        Dialog::new(cx)
            .open(true)
            .focus_handle(opened.focus.clone())
            .close_on_backdrop_press(!stays_open)
            .accessibility_label(title)
            .backdrop(div().absolute().inset_0().bg(theme::VEIL))
            .popup(DialogPopup::new().child(paper))
            // Enter belongs to the control that has the keyboard, and does nothing for the dialog itself.
            .on_ok(|_, _, _| false)
            .on_close(move |_, window, cx| close(window, cx))
    }
}

/// Between the parts of a form in a dialog.
pub const BETWEEN: gpui_kit::Pixels = px(20.);

/// The word of most questions for not doing it.
pub const LEAVE: &str = "やめる";

/// Asks before something that takes something away from somebody, or lets them do much.
pub struct Question<'a> {
    pub id: &'static str,
    pub title: SharedString,
    /// The word for doing it, and the id of its button.
    pub confirm: (&'static str, &'static str),
    /// The same for leaving it as it is: `LEAVE`, unless that would mean stopping what is going on.
    pub cancel: (&'static str, &'static str),
    /// On its way.
    pub busy: bool,
    /// Why it did not work.
    pub problem: Option<SharedString>,
    /// From `present_password`. It stands below the text, and whoever asks listens to it.
    pub password: Option<Entity<PasswordField>>,
    pub opened: &'a Opened,
}

/// For a question that not everybody at this computer may answer. None if no password is typed into the app.
pub fn present_password(
    secrets: Secrets,
    window: &mut Window,
    cx: &mut App,
) -> Option<Entity<PasswordField>> {
    let id = "question-password";
    PasswordField::new(id, CURRENT_PASSWORD, secrets, theme::PAPER, window, cx)
}

impl Question<'_> {
    pub fn render(
        self,
        content: impl IntoElement,
        confirm: impl Fn(&mut Window, &mut App) + 'static,
        close: impl Fn(&mut Window, &mut App) + Clone + 'static,
        window: &Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let (word, id) = self.confirm;
        let (leave, leave_id) = self.cancel;
        let cancel = close.clone();
        let foot = div()
            .flex()
            .gap(px(10.))
            .child(
                wide(Button::new(id, word, Skin::DANGER))
                    .busy(self.busy)
                    .child(word)
                    .on_click(move |_, window, cx| confirm(window, cx)),
            )
            .child(
                wide(Button::new(leave_id, leave, Skin::NORMAL))
                    .child(leave)
                    .on_click(move |_, window, cx| cancel(window, cx)),
            );
        let content = said()
            .child(content)
            .children(self.password)
            .children(self.problem.map(problem_in));
        let sheet = Sheet {
            id: self.id,
            title: self.title,
            content: content.into_any_element(),
            foot: Some(foot.into_any_element()),
            stays_open: false,
        };
        sheet.render(self.opened, close, window, cx)
    }
}

/// What a dialog says, in paragraphs.
pub fn said() -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .typed(Type::new(13., 400., 1.85))
        .text_color(theme::fade(theme::TEXT, 0.88))
}

/// A paragraph of it. Without a role a screen reader would leave the words out.
pub fn paragraph(id: &'static str, text: impl Into<SharedString>) -> impl Styled + IntoElement {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(text.clone())
        .test_support()
        .child(text)
}

/// What a question says below its title.
pub fn asks(text: impl Into<SharedString>) -> impl IntoElement {
    paragraph("question-text", text)
}

/// Why something in a dialog did not work.
pub fn problem_in(text: SharedString) -> impl IntoElement {
    notice(text.clone(), Tone::Problem)
        .id("dialog-problem")
        .role(Role::Alert)
        .aria_label(text)
        .test_support()
}

/// A button at the foot, which shares the width with the others there.
pub fn wide(button: Button) -> Button {
    button
        .flex_1()
        .min_h(px(46.))
        .px(px(12.))
        .text_size(px(14.))
}

const HEADING: Type = Type::new(18., 700., 1.45);
