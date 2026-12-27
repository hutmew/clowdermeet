//! Joining by a link that somebody has been sent.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, EventEmitter, SharedString, Subscription, Task, Window, div, px};

use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::field::{State, field, keep_within};
use super::icon::{self, Icon};
use super::page::{Page, hint, intro, landing, problem, sentences};
use super::shared::Shared;
use super::theme::{self, Typed as _};
use super::words::NO_LINK;
use super::words::entry::{BY_LINK, JOIN, JOIN_TEXT, JOIN_TITLE, PASTE};
use super::{Go, Prefill, pasted};
use crate::api::Failure;

/// Longer than any link of ours, and short enough for one line.
const LONGEST_LINK: usize = 500;

pub struct LinkPage {
    shared: Shared,
    link: Entity<InputState>,
    /// What is wrong with it, although it looks like one.
    problem: Option<SharedString>,
    joining: Task<()>,
    page: Page,
    _typing: Subscription,
}

impl EventEmitter<Go> for LinkPage {}

impl LinkPage {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let link =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://meet.example/join/…"));
        link.update(cx, |link, cx| link.focus(window, cx));
        let typing = cx.subscribe_in(&link, window, |this, link, event, window, cx| match event {
            InputEvent::Change => {
                link.update(cx, |link, cx| keep_within(link, LONGEST_LINK, window, cx));
                (this.problem, this.joining) = (None, Task::ready(()));
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.go_on(cx),
            _ => {}
        });
        Self {
            page: Page::new(Behind::Lines, &shared, cx),
            shared,
            link,
            problem: None,
            joining: Task::ready(()),
            _typing: typing,
        }
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        let input = self.link.read(cx);
        let link = input.value().trim().to_owned();
        // An Enter that the input method hands back must not send half a link.
        if input.is_composing() || pasted::read(&link).is_none() {
            return;
        }
        let checked = pasted::check(&link, &*self.shared.backend);
        self.joining = cx.spawn(async move |this, cx| {
            let checked = checked.await;
            let _ = this.update(cx, |this, cx| {
                this.problem = checked.err();
                if this.problem.is_none() {
                    cx.emit(Go::prejoin(Prefill {
                        link,
                        ..Prefill::default()
                    }));
                }
                cx.notify();
            });
        });
    }
}

impl Render for LinkPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let typed = self.link.read(cx).value();
        let is_link = pasted::read(&typed).is_some();
        let wrong = match is_link {
            true => self.problem.clone(),
            false => Some(NO_LINK.into()),
        };
        let no_login = !self.shared.login.read(cx).is_offered();
        let no_login = no_login
            .then(|| hint("no-login", Failure::NotEncrypted.to_string()).into_any_element());
        let about = match typed.trim() {
            "" => Some(
                div()
                    .typed(theme::SMALL)
                    .text_color(theme::QUIET)
                    .child(PASTE)
                    .into_any_element(),
            ),
            _ => wrong.map(|why| problem("link-problem", why).into_any_element()),
        };
        let field = field("link", "招待リンク", &self.link, State::Open, window, cx);
        let button = Button::new("join-by-link", JOIN, Skin::PRIMARY)
            .w_full()
            .h(px(46.))
            .enabled(is_link)
            .child(JOIN)
            .icon(Icon::Right, icon::SMALL)
            .on_click(cx.listener(|this, _, _, cx| this.go_on(cx)));
        let parts = no_login
            .into_iter()
            .chain([field.into_any_element()])
            .chain(about)
            .chain([button.into_any_element()]);
        let form = self.page.form(window, parts);
        let text = Some(sentences(JOIN_TEXT));
        let intro = intro(Icon::Link, BY_LINK, JOIN_TITLE, text, window);
        let way_back = self.page.way_back(cx);
        self.page.render(
            "link-page",
            way_back,
            landing(intro, form, window),
            window,
            cx,
        )
    }
}
