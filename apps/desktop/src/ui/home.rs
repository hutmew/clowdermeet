//! The dashboard: the first page of somebody who is logged in.

use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{InviteToken, Meeting, RoomId};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, Entity, EventEmitter, Role, SharedString, Subscription, Task,
    TestSupportExt as _, Window, div, px,
};

use super::account::view::account_menu;
use super::account::{Login, Page as BrowserPage, Who};
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::dates::date_and_time;
use super::field::{self, field};
use super::icon::{self, Icon};
use super::page::{Page, column, problem};
use super::parts::{live_tag, tag};
use super::role_name;
use super::space::Space;
use super::text::spaced;
use super::theme::{self, Type, Typed as _};
use super::words::{LINK_COPIED, NO_LINK, home as words};
use crate::api::Failure;
use crate::backend::{Backend, MOST_MEETINGS};

/// How often it asks for the meetings again.
pub const ASK_AGAIN: Duration = Duration::from_secs(10);
/// So many meetings at first, and so many more each time.
const STEP: usize = 20;

pub struct Home {
    backend: Rc<dyn Backend>,
    login: Entity<Login>,
    link: Entity<InputState>,
    /// What is wrong with it, since somebody wanted to join with it.
    link_problem: Option<LinkProblem>,
    list: List,
    /// How many meetings to ask for.
    count: usize,
    asking: Task<()>,
    page: Page,
    _subscriptions: [Subscription; 3],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkProblem {
    Missing,
    NoLink,
}

enum List {
    Loading,
    /// There was no answer yet, and the last try failed.
    Away,
    Here {
        meetings: Vec<Meeting>,
        more: bool,
        /// The last try failed, so these are from before.
        stale: bool,
    },
}

pub enum HomeEvent {
    /// Somebody wants to make a meeting.
    New,
    /// Somebody wants to join with this link.
    Join(String),
    Settings(Box<Meeting>),
}

impl EventEmitter<HomeEvent> for Home {}

impl Home {
    pub fn new(
        backend: Rc<dyn Backend>,
        login: Entity<Login>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let link =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://meet.example/join/…"));
        let subscriptions = [
            cx.subscribe_in(&link, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.link_problem = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.join_by_link(window, cx),
                _ => {}
            }),
            cx.observe(&login, |_, _, cx| cx.notify()),
            // Whoever comes back to the window wants to see how it is now.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.login.update(cx, |login, cx| login.look_again(cx));
                    this.ask(cx);
                }
            }),
        ];
        let page = Page::new(Behind::Glow, cx);
        page.focus.focus(window, cx);
        let mut home = Self {
            backend,
            login,
            link,
            link_problem: None,
            list: List::Loading,
            count: STEP,
            asking: Task::ready(()),
            page,
            _subscriptions: subscriptions,
        };
        home.ask(cx);
        home
    }

    /// For what happened before somebody came here.
    pub fn say(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.page.say(text, cx);
    }

    /// Asks for the meetings now, and from then on again and again.
    fn ask(&mut self, cx: &mut Context<Self>) {
        self.asking = cx.spawn(async move |this, cx| {
            loop {
                let Ok(answer) = this.update(cx, |this, cx| {
                    // The server was away at the start. It may know now whose login this is.
                    if let Who::Named(_) = this.login.read(cx).who()
                        && !matches!(this.list, List::Loading)
                    {
                        this.login.update(cx, |login, cx| login.look_again(cx));
                    }
                    this.backend.meetings(this.count)
                }) else {
                    return;
                };
                let answer = answer.await;
                let Ok(()) = this.update(cx, |this, cx| {
                    match answer {
                        Ok(list) => {
                            this.list = List::Here {
                                meetings: list.meetings,
                                more: list.more,
                                stale: false,
                            };
                        }
                        Err(failure) => this.show_failure(&failure, cx),
                    }
                    cx.notify();
                }) else {
                    return;
                };
                cx.background_executor().timer(ASK_AGAIN).await;
            }
        });
    }

    fn show_failure(&mut self, failure: &Failure, cx: &mut Context<Self>) {
        match &mut self.list {
            List::Here { stale, .. } => *stale = true,
            list => *list = List::Away,
        }
        self.login.update(cx, |login, cx| login.heard(failure, cx));
    }

    fn join_by_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.link.read(cx).is_composing() {
            return;
        }
        let link = self.link.read(cx).value().trim().to_owned();
        self.link_problem = match () {
            () if link.is_empty() => Some(LinkProblem::Missing),
            () if !can_be_link(&link) => Some(LinkProblem::NoLink),
            () => None,
        };
        match self.link_problem {
            Some(_) => self.link.update(cx, |input, cx| input.focus(window, cx)),
            None => cx.emit(HomeEvent::Join(link)),
        }
        cx.notify();
    }

    fn copy(&self, link: String, cx: &mut Context<Self>) {
        let copy = self.login.read(cx).outside().copy.clone();
        copy(link, cx);
        self.page.say(LINK_COPIED, cx);
    }

    fn render_list(&self, space: Space, cx: &mut Context<Self>) -> Div {
        let empty = |id: &'static str, icon: Icon, text: &'static str| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .py(px(44.))
                .typed(theme::NOTICE)
                .text_color(theme::QUIET)
                .child(icon.view(px(34.), theme::QUIET))
                .child(
                    div()
                        .id(id)
                        .role(Role::Status)
                        .aria_label(text)
                        .test_support()
                        .text_center()
                        .child(text),
                )
        };
        match &self.list {
            List::Loading => empty("home-loading", Icon::Camera, words::LOADING),
            List::Away => empty("home-problem", Icon::Info, words::FAILED).child(
                Button::new("reload", "再読み込み", Skin::NORMAL)
                    .min_h(px(38.))
                    .px(px(15.))
                    .child("再読み込み")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.list = List::Loading;
                        this.ask(cx);
                        cx.notify();
                    })),
            ),
            List::Here {
                meetings,
                more,
                stale,
            } => {
                let rows = meetings.iter().enumerate().map(|(at, meeting)| {
                    self.render_meeting(meeting, space, cx)
                        .when(at > 0, |row| row.border_t_1().border_color(theme::LINE))
                });
                let rows = div()
                    .id("meetings")
                    .role(Role::List)
                    .aria_label(LIST)
                    .test_support()
                    .children(rows);
                let more = (*more && self.count < MOST_MEETINGS).then(|| {
                    Button::new("more-meetings", "さらに表示", Skin::NORMAL)
                        .w_full()
                        .min_h(px(46.))
                        .mt(px(14.))
                        .child("さらに表示")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.count = (this.count + STEP).min(MOST_MEETINGS);
                            this.ask(cx);
                        }))
                });
                div()
                    .when(*stale, |list| {
                        list.child(
                            div()
                                .mt(px(14.))
                                .mb(px(4.))
                                .child(problem("home-stale", words::STALE)),
                        )
                    })
                    .map(|list| match meetings.is_empty() {
                        true => list.child(empty("home-empty", Icon::Camera, words::NONE)),
                        false => list.child(rows),
                    })
                    .children(more)
            }
        }
    }

    fn render_meeting(&self, meeting: &Meeting, space: Space, cx: &mut Context<Self>) -> Div {
        let small = space.is_small();
        let title = SharedString::from(meeting.title.clone());
        let waiting = meeting
            .control
            .as_ref()
            .map_or(0, |control| control.waiting);
        let when = date_and_time(meeting.last_used_at);
        let host = &meeting.host.display_name;
        let about = match role_name(meeting.role) {
            host if meeting.role == clowdermeet_protocol::Role::Host => format!("{host}・{when}"),
            role => format!("ホスト：{host}・{role}・{when}"),
        };
        let in_call = (meeting.people_inside > 0).then(|| words::in_call(meeting.people_inside));
        let requests = (waiting > 0).then(|| words::requests(waiting));
        // All that the line shows, for those who do not see it.
        let spoken: Vec<&str> = [
            Some(title.as_ref()),
            in_call.as_deref(),
            requests.as_deref(),
        ]
        .into_iter()
        .flatten()
        .chain([about.as_str()])
        .collect();
        let spoken = spoken.join("　");
        let marks = [in_call.map(live_tag), requests.map(tag)]
            .into_iter()
            .flatten();
        let marks: Vec<Div> = marks.collect();
        let heading = div()
            .min_w_0()
            .truncate()
            .typed(Type::new(13., 600., 1.6))
            .child(title.clone());
        let heading = match small && !marks.is_empty() {
            true => div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(heading)
                .child(div().flex().gap(px(6.)).children(marks)),
            false => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(heading)
                .children(marks),
        };
        let quiet = |text: SharedString| {
            div()
                .typed(Type::new(11., 400., 1.65))
                .text_color(theme::QUIET)
                .child(text)
        };
        let words = div()
            .flex_1()
            .min_w_0()
            .child(heading)
            .child(quiet(about.into()))
            .when(waiting > 0, |words| {
                words.child(quiet(words::JOIN_TO_ANSWER.into()))
            });
        let symbol = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(36.))
            .rounded(px(10.))
            .bg(theme::SOFT)
            .child(Icon::Camera.view(px(18.), theme::ACCENT));
        let line = div()
            .id(SharedString::from(format!("meeting-{}", meeting.room_id)))
            .role(Role::ListItem)
            .aria_label(spoken)
            .test_support()
            .flex()
            .items_center()
            .gap(px(9.))
            .child(symbol)
            .child(words);
        let actions = self.render_actions(meeting, &title, small, cx);
        match small {
            true => div()
                .py(px(10.))
                .child(line)
                .child(actions.pt(px(6.)).pl(px(45.))),
            false => div()
                .flex()
                .items_center()
                .gap(px(9.))
                .py(px(10.))
                .child(line.flex_1().min_w_0())
                // Joining is in the same place in every line, however many of the others there are.
                .child(actions.flex_none().w(px(196.))),
        }
    }

    fn render_actions(
        &self,
        meeting: &Meeting,
        title: &str,
        small: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = |what: &str| SharedString::from(format!("{what}-{}", meeting.room_id));
        let action = |what, icon, name| {
            Button::new(id(what), name, Skin::BARE)
                .tip()
                .size(px(if small { 38. } else { 31. }))
                .icon(icon, icon::SMALL)
        };
        let join = {
            let url = meeting.url.clone();
            Button::new(id("join"), format!("{title}に参加する"), Skin::NORMAL)
                .min_h(px(38.))
                .px(px(15.))
                .child("参加する")
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::Join(url.clone()))))
        };
        // The browser is told which account it has to have, so that has to be known.
        let may_see = meeting.role.can_see_recordings(meeting.recording_access)
            && self.login.read(cx).account().is_some();
        let recordings = may_see.then(|| {
            let room: RoomId = meeting.room_id.clone();
            let name = format!("{title}の録画一覧");
            // Beside the folder is the sign for a link that leaves the app.
            Button::new(id("recordings"), name, Skin::BARE)
                .tip()
                .h(px(if small { 38. } else { 31. }))
                .w(px(if small { 46. } else { 39. }))
                .gap(px(3.))
                .icon(Icon::Folder, icon::SMALL)
                .icon(Icon::Link, px(10.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let page = BrowserPage::Recordings(room.clone());
                    let toast = this.page.toast.clone();
                    this.login
                        .update(cx, |login, cx| login.open(page, &toast, cx));
                }))
        });
        let managing = meeting.control.is_some().then(|| {
            let (url, meeting) = (meeting.url.clone(), meeting.clone());
            [
                action("copy", Icon::Copy, format!("{title}の招待リンクをコピー"))
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(url.clone(), cx))),
                action("settings", Icon::Settings, format!("{title}の設定")).on_click(cx.listener(
                    move |_, _, _, cx| cx.emit(HomeEvent::Settings(Box::new(meeting.clone()))),
                )),
            ]
        });
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(join)
            .children(recordings)
            .children(managing.into_iter().flatten())
    }
}

/// Only the server knows whether there is a meeting behind it. That is for the lobby to find out.
fn can_be_link(text: &str) -> bool {
    InviteToken::from_link(text).is_some()
}

const LIST: &str = "ミーティング";
const NEW: &str = "新しいミーティング";

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let radius = theme::radius(window);
        let heading = Type::new(26., 700., 1.4);
        let top = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(
                div()
                    .id("home-heading")
                    .role(Role::Heading)
                    .aria_label("ホーム")
                    .test_support()
                    .typed(heading)
                    .child(spaced("ホーム", px(heading.size * theme::HEADING_SPACING))),
            )
            .child(
                Button::new("new-meeting", NEW, PRIMARY)
                    .min_h(px(38.))
                    .px(px(17.))
                    .icon(Icon::Plus, px(18.))
                    .child(NEW)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::New))),
            );
        let state = field::State::missing(self.link_problem == Some(LinkProblem::Missing));
        let join = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(10.))
                    .child(
                        field("link", "招待リンク", &self.link, state, window, cx)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        Button::new("join-by-link", "参加する", Skin::NORMAL)
                            .min_h(px(if space.is_small() { 50. } else { field::HEIGHT }))
                            .px(px(15.))
                            .child("参加する")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.join_by_link(window, cx);
                            })),
                    ),
            )
            .when(self.link_problem == Some(LinkProblem::NoLink), |join| {
                join.child(problem("link-problem", NO_LINK))
            });
        let padding = theme::fluid(18., window.viewport_size().width * 0.02, 32.);
        let list: AnyElement = div()
            .rounded(radius)
            .border_1()
            .border_color(theme::LINE)
            .bg(theme::PAPER)
            .p(padding)
            .child(
                div()
                    .id("list-heading")
                    .role(Role::Heading)
                    .aria_label(LIST)
                    .pb(px(18.))
                    .border_b_1()
                    .border_color(theme::LINE)
                    .typed(Type::new(16., 700., 1.4))
                    .child(spaced(LIST, px(16. * theme::HEADING_SPACING))),
            )
            .child(self.render_list(space, cx))
            .into_any_element();
        let content = column(44., 760., window)
            .gap(px(22.))
            .child(top)
            .child(join)
            .child(list);
        let account = account_menu(&self.login, &self.page.toast, space, cx);
        self.page
            .render("home-page", account, content, window, cx)
            .track_focus(&self.page.focus)
    }
}

/// Its words are no larger than those of the other buttons.
const PRIMARY: Skin = Skin {
    words: Type::new(13., 650., 1.4),
    ..Skin::PRIMARY
};
