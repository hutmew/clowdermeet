//! What the pages outside a call have in common: the backdrop, the bar with the name of the product, and that they
//! scroll.

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Div, Entity, FocusHandle, Pixels, Role, ScrollHandle, SharedString,
    TestSupportExt as _, Window, div, px,
};

use super::backdrop::{Behind, Place, backdrop, frosted};
use super::button::{Button, Skin};
use super::icon::{self, Icon};
use super::parts::{Tone, brand, eyebrow, notice};
use super::text::spaced;
use super::theme::{self, Type, Typed as _};
use super::toast::Toast;
use super::words;

/// What a page keeps between two pictures of it.
pub struct Page {
    behind: Behind,
    place: Place,
    scroll: ScrollHandle,
    pub toast: Entity<Toast>,
    /// For a page that begins with no input. Without it the keyboard would stay in something of the page before,
    /// from where Tab leads nowhere.
    pub focus: FocusHandle,
}

impl Page {
    pub fn new(behind: Behind, cx: &mut App) -> Self {
        Self {
            behind,
            place: Place::default(),
            scroll: ScrollHandle::new(),
            toast: cx.new(|_| Toast::new()),
            focus: cx.focus_handle(),
        }
    }

    pub fn say(&self, text: impl Into<SharedString>, cx: &mut App) {
        self.toast.update(cx, |toast, cx| toast.say(text, cx));
    }

    /// `beside` stands at the right end of the bar, and `content` in the middle of what is left.
    pub fn render(
        &self,
        id: &'static str,
        beside: impl IntoElement,
        content: impl IntoElement,
        window: &Window,
        cx: &App,
    ) -> Div {
        let page = theme::page_size(window, cx);
        let narrow = theme::is_narrow(window);
        let share = |of: Pixels, share: f32| of * share;
        let small_brand = page.width <= px(655.);
        let (mark, words) = if small_brand { (27., 21.) } else { (32., 24.) };
        let mast = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .h(px(if narrow { 68. } else { 86. }))
            .when(narrow, |mast| mast.mb(px(12.)))
            .px(theme::fluid(22., share(page.width, 0.04), 76.))
            .child(brand(px(mark), words))
            .child(beside);
        theme::page()
            .relative()
            .child(
                div()
                    .id(id)
                    .role(Role::Main)
                    .test_support()
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .relative()
                            .min_h_full()
                            .flex()
                            .flex_col()
                            .child(backdrop(&self.place, self.behind).absolute().inset_0())
                            .child(mast)
                            .child(content)
                            .child(div().flex_none().h(theme::fluid(
                                24.,
                                share(page.height, 0.07),
                                85.,
                            ))),
                    ),
            )
            // Also moves what Tab leads to into view.
            .vertical_scrollbar(&self.scroll)
            .child(self.toast.clone())
    }

    /// The pane that a form stands on.
    pub fn form(&self, window: &Window, parts: impl IntoIterator<Item = AnyElement>) -> Div {
        let width = window.viewport_size().width;
        let (padding_y, padding_x) = match width {
            width if width <= px(655.) => (20., 20.),
            width if width <= px(940.) => (24., 24.),
            _ => (30., 34.),
        };
        let radius = theme::radius(window);
        div()
            .relative()
            .rounded(radius)
            .shadow(theme::shadow())
            .when(self.behind == Behind::Lines, |form| {
                form.child(frosted(&self.place, radius).absolute().inset_0())
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(if width <= px(1100.) { 18. } else { 22. }))
                    .px(px(padding_x))
                    .py(px(padding_y))
                    .rounded(radius)
                    .border_1()
                    .border_color(theme::LINE)
                    .bg(theme::FORM)
                    .children(parts),
            )
    }
}

/// A title over one form, in the middle of the page.
pub fn landing(intro: impl IntoElement, form: impl IntoElement, window: &Window) -> Div {
    let (margins, widest) = match theme::is_narrow(window) {
        true => (36., 530.),
        false => (44., 540.),
    };
    column(margins, widest, window).child(intro).child(form)
}

/// The column of a page that has more than one form. Its parts have a distance of their own.
pub fn column(margins: f32, widest: f32, window: &Window) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w((window.viewport_size().width - px(margins)).min(px(widest)))
        .m_auto()
}

/// What a page is and what to do on it.
pub fn intro(
    icon: Icon,
    above: &'static str,
    title: impl Into<SharedString>,
    text: impl IntoElement,
    window: &Window,
) -> Div {
    let narrow = theme::is_narrow(window);
    let title = title.into();
    let (heading, words) = match narrow {
        true => (Type::new(24., 700., 1.4), Type::new(13., 400., 1.7)),
        false => (Type::new(30., 700., 1.4), Type::new(14., 400., 1.9)),
    };
    let (above_title, below_title) = if narrow { (10., 8.) } else { (14., 9.) };
    let text = div()
        .max_w(px(words.size * 32.))
        .flex()
        .flex_col()
        .items_center()
        .child(eyebrow(icon, above))
        .child(
            div()
                // The letters are drawn one by one, which says nothing to a screen reader.
                .id("title")
                .role(Role::Heading)
                .aria_label(title.clone())
                .test_support()
                .mt(px(above_title))
                .mb(px(below_title))
                .typed(heading)
                .child(spaced(title, px(heading.size * theme::HEADING_SPACING))),
        )
        .child(
            div()
                // A line less than the page is wide would leave two letters alone on the next one.
                .max_w(px(words.size * 31.5))
                .typed(words)
                .text_center()
                .text_color(theme::LEAD_TEXT)
                .child(text),
        );
    div()
        .flex()
        .flex_col()
        .items_center()
        .map(|intro| match narrow {
            true => intro.px(px(4.)).pt(px(4.)).pb(px(22.)),
            false => intro.pt(px(8.)).pb(px(26.)),
        })
        .child(text)
}

/// Text that is one sentence per line, as long as each fits.
pub fn sentences(text: &str) -> Div {
    div().flex().flex_col().items_center().children(
        text.split_inclusive('。')
            .map(|sentence| div().child(SharedString::from(sentence.to_owned()))),
    )
}

pub fn problem(id: &'static str, text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    notice(text.clone(), Tone::Problem)
        .id(id)
        .role(Role::Alert)
        .aria_label(text)
        .test_support()
}

/// Good to know, and no reason to interrupt anybody.
pub fn hint(id: &'static str, text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    notice(text.clone(), Tone::Calm)
        .id(id)
        .role(Role::Status)
        .aria_label(text)
        .test_support()
}

/// The way back to the dashboard.
pub fn home_button() -> Button {
    Button::new("home", words::GO_HOME, Skin::NORMAL)
        .min_h(px(38.))
        .px(px(15.))
        .icon(Icon::Left, icon::SMALL)
        .child(words::GO_HOME)
}
