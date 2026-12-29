//! What the pages outside a call have in common: the backdrop, the bar with the name of the product, the way to the source
//! at the end, and that they scroll.

use std::rc::Rc;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Div, ElementId, Entity, EventEmitter, FocusHandle, Pixels,
    Role, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px,
};

use super::account::Who;
use super::account::view::account_menu;
use super::backdrop::{Behind, Place, backdrop, frosted};
use super::button::{Button, Skin};
use super::icon::{self, Icon};
use super::parts::{self, Tone, brand, eyebrow, notice};
use super::shared::Shared;
use super::space::Space;
use super::text::spaced;
use super::theme::{self, Type, Typed as _};
use super::toast::Toast;
use super::{Go, words};

/// Tells `AppView` where somebody wants to go.
pub type OnGo = Rc<dyn Fn(Go, &mut App)>;

/// What a page keeps between two pictures of it.
pub struct Page {
    shared: Shared,
    pub go: OnGo,
    behind: Behind,
    place: Place,
    scroll: ScrollHandle,
    pub toast: Entity<Toast>,
    /// For a page that begins with no input. Without it the keyboard would stay in something of the page before,
    /// from where Tab leads nowhere.
    pub focus: FocusHandle,
}

impl Page {
    /// `cx` is that of the screen that has the page. `AppView` hears from the screen where to go.
    pub fn new<Screen: EventEmitter<Go>>(
        behind: Behind,
        shared: &Shared,
        cx: &mut Context<Screen>,
    ) -> Self {
        let screen = cx.weak_entity();
        Self {
            shared: shared.clone(),
            go: Rc::new(move |go, cx| {
                // Nobody presses anything on a screen that is gone.
                let _ = screen.update(cx, |_, cx| cx.emit(go));
            }),
            behind,
            place: Place::default(),
            scroll: ScrollHandle::new(),
            toast: shared.toast.clone(),
            focus: cx.focus_handle(),
        }
    }

    pub fn say(&self, text: impl Into<SharedString>, cx: &mut App) {
        self.toast.update(cx, |toast, cx| toast.say(text, cx));
    }

    /// For whoever has to know where the page stands, or moves it.
    pub fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Scrolls no further than it takes to see this part of the last picture. Tab does so by itself, and an input that
    /// gets the keyboard in another way does not.
    pub fn bring_into_view(&self, part: Bounds<Pixels>) {
        bring_into_view(&self.scroll, part);
    }

    /// Who is logged in, for the right end of the bar on a page that needs a login.
    pub fn account(&self, space: Space, cx: &App) -> AnyElement {
        account_menu(&self.shared, &self.go, space, cx)
    }

    /// For the right end of the bar on every other page. The app has no button of its own to go back. Leave it out where
    /// the page itself has the same button.
    pub fn way_back(&self, cx: &App) -> AnyElement {
        let login = self.shared.login.read(cx);
        let button = match login.is_logged_in() {
            true => home_button(),
            false if login.is_offered() && *login.who() != Who::Unread => {
                Button::new("to-login", words::account::LOG_IN, Skin::NORMAL)
                    .min_h(px(38.))
                    .px(px(15.))
                    .child(words::account::LOG_IN)
            }
            false => return div().into_any_element(),
        };
        self.leads(button, Go::Home).into_any_element()
    }

    /// For the right end of the bar on the pages where somebody gets a login by proving their address. It leads back to what
    /// they wanted, or to the form for as long as nobody is logged in.
    pub fn way_to_login(&self, cx: &App) -> Button {
        if self.shared.login.read(cx).is_logged_in() {
            return self.leads(beside("home", words::GO_HOME, Icon::Left), Go::Home);
        }
        let button = beside("to-login", words::account::LOG_IN, Icon::People);
        self.leads(button, Go::LogIn)
    }

    /// The button leads there.
    pub fn leads(&self, button: Button, go: Go) -> Button {
        let leave = self.go.clone();
        button.on_click(move |_, _, cx| leave(go.clone(), cx))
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
            .child(self.leads(parts::home(brand(px(mark), words)), Go::Home))
            .child(beside);
        let outside = self.shared.outside.clone();
        let source = Button::new("source", words::SOURCE, SOURCE)
            .child(words::SOURCE)
            .on_click(move |_, _, cx| outside.show_source(cx));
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
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_center()
                                    .h(theme::fluid(24., share(page.height, 0.07), 85.))
                                    .child(source),
                            ),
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
                    .gap(form_gap(window))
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

/// Between the parts of a form on a page.
pub fn form_gap(window: &Window) -> Pixels {
    match window.viewport_size().width <= px(1100.) {
        true => px(18.),
        false => px(22.),
    }
}

/// For the right end of the bar on a page where somebody gets a login. The form is the first thing to look at there.
pub fn beside(id: &'static str, word: &'static str, icon: Icon) -> Button {
    const BESIDE: Skin = Skin {
        words: Type::new(13., 400., 1.6),
        ..Skin::QUIET
    };
    Button::new(id, word, BESIDE)
        .min_h(px(38.))
        .px(px(12.))
        // Its words end where the page does, as the name of an account does there.
        .mr(px(-12.))
        .icon(icon, icon::SMALL)
        .child(word)
}

const SOURCE: Skin = Skin {
    face_hover: theme::CLEAR,
    ink: theme::QUIET,
    words: Type::new(12., 400., 1.6),
    ..Skin::BARE
};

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
    text: Option<impl IntoElement>,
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
        .children(text.map(|text| {
            div()
                // A line less than the page is wide would leave two letters alone on the next one.
                .max_w(px(words.size * 31.5))
                .typed(words)
                .text_center()
                .text_color(theme::LEAD_TEXT)
                .child(text)
        }));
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

/// A short text in the middle of a page. If it does not fit on one line, it breaks after a sentence or a comma rather
/// than inside a word.
pub fn sentences(text: &str) -> Div {
    // The last mark of a text is drawn without its right half, also where the next clause follows in the same line. It
    // keeps that before the thinnest of all spaces.
    const THIN_SPACE: char = '\u{200a}';
    let clauses = |sentence: &str| {
        let clauses = sentence.split_inclusive('、');
        let clauses = clauses.map(|clause| {
            let end = clause.ends_with(['、', '。']).then_some(THIN_SPACE);
            let clause: String = clause.chars().chain(end).collect();
            // An address can be longer than a line, and breaks anywhere then.
            div().max_w_full().child(SharedString::from(clause))
        });
        div()
            .flex()
            .flex_wrap()
            .justify_center()
            .max_w_full()
            .children(clauses)
    };
    div()
        .flex()
        .flex_wrap()
        .justify_center()
        .children(text.split_inclusive('。').map(clauses))
}

pub fn problem(id: impl Into<ElementId>, text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    notice(text.clone(), Tone::Problem)
        .id(id)
        .role(Role::Alert)
        .aria_label(text)
        .test_support()
}

/// Good to know, and no reason to interrupt anybody.
pub fn hint(id: impl Into<ElementId>, text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    notice(text.clone(), Tone::Calm)
        .id(id)
        .role(Role::Status)
        .aria_label(text)
        .test_support()
}

/// `part` is of the last picture of what `scroll` moves.
pub fn bring_into_view(scroll: &ScrollHandle, part: Bounds<Pixels>) {
    const BESIDE: Pixels = px(12.);
    let (seen, mut offset) = (scroll.bounds(), scroll.offset());
    let below = (part.bottom() + BESIDE - seen.bottom()).max(px(0.));
    let above = (seen.top() - (part.top() - BESIDE - below)).max(px(0.));
    offset.y += above - below;
    scroll.set_offset(offset);
}

/// The way back to the dashboard.
pub fn home_button() -> Button {
    Button::new("home", words::GO_HOME, Skin::NORMAL)
        .min_h(px(38.))
        .px(px(15.))
        .icon(Icon::Left, icon::SMALL)
        .child(words::GO_HOME)
}
