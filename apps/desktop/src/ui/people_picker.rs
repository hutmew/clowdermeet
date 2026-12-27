//! The people of a meeting: who comes in without asking, and which of them are co-hosts.

use std::rc::Rc;

use clowdermeet_protocol::{AccountId, InvitedPerson, MAX_CO_HOSTS, MAX_INVITED, Person};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Div, FocusHandle, Role, ScrollHandle, SharedString, TestSupportExt as _,
    Window, canvas, div, px,
};

use super::button::{Button, Skin};
use super::choice::{Tick, helper};
use super::icon::{self, Icon};
use super::page::problem;
use super::parts::{avatar, tag};
use super::popup::{Choice, list};
use super::space::Space;
use super::theme::{self, Type, Typed as _};
use super::words::meeting as words;

/// The accounts that can be invited, without the own one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum People {
    Loading,
    Here(Vec<Person>),
    Failed,
}

/// What somebody does with the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Add(Person),
    CoHost(AccountId, bool),
    Remove(AccountId),
    /// Asks for the people again.
    Retry,
}

pub type OnStep = Rc<dyn Fn(Step, &mut Window, &mut App)>;

/// What the list keeps between two pictures of it.
pub struct Keep {
    scroll: ScrollHandle,
    /// Of the button that opens the list of people. The keyboard goes there from a line that is taken away.
    picker: FocusHandle,
}

impl Keep {
    pub fn new(cx: &mut App) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            picker: cx.focus_handle(),
        }
    }
}

/// The list scrolls in itself if it has more lines than this.
const MOST_AT_ONCE: usize = 7;
const HEADING: &str = "招待する人";
const PICK: &str = "追加する人を選ぶ";

/// Whoever can only read the list passes no `people`.
pub fn invited_people(
    invited: &[InvitedPerson],
    people: Option<&People>,
    step: &OnStep,
    keep: &Keep,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let may_change = people.is_some();
    let co_hosts = invited.iter().filter(|one| one.co_host).count();
    let has_room = co_hosts < MAX_CO_HOSTS;
    let count = format!("{} / {MAX_INVITED}", invited.len());
    let heading = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(4.))
                .child(div().typed(theme::PART).child(HEADING))
                .when(may_change, |heading| heading.child(quiet("任意"))),
        )
        .child(
            quiet(count.clone())
                .id("invited-count")
                .role(Role::Label)
                .aria_label(count)
                .test_support(),
        );
    let lines = invited.iter().enumerate().map(|(at, one)| {
        let is_last = at + 1 == invited.len();
        line(one, may_change.then_some(step), has_room, keep)
            .when(!is_last, |line| line.border_b_1().border_color(theme::LINE))
    });
    let lines = div()
        .id("invited")
        .role(Role::List)
        .aria_label(HEADING)
        .test_support()
        .px(px(BESIDE))
        .children(lines);
    let lines: Option<AnyElement> = match invited.len() {
        0 => None,
        1..=MOST_AT_ONCE => Some(lines.mx(px(-BESIDE)).into_any_element()),
        _ => Some(
            div()
                .relative()
                .mx(px(-BESIDE))
                .child(
                    lines
                        .max_h(px(474.))
                        .overflow_y_scroll()
                        .track_scroll(&keep.scroll),
                )
                .vertical_scrollbar(&keep.scroll)
                // Shows that the list goes on below it.
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(px(BESIDE))
                        .right(px(BESIDE))
                        .h(px(1.))
                        .bg(theme::LINE),
                )
                .into_any_element(),
        ),
    };
    let hint = match may_change {
        true => words::INVITED_HINT,
        false => words::HOST_ONLY,
    };
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .child(heading)
        .children(people.and_then(|people| picker(invited, people, step, keep, window, cx)))
        .children(lines)
        .when(may_change && !has_room, |part| {
            part.child(full("co-hosts-full", words::co_hosts_full()))
        })
        .child(helper(hint))
}

/// Room for the ring around the last button of a line.
const BESIDE: f32 = 12.;

fn picker(
    invited: &[InvitedPerson],
    people: &People,
    step: &OnStep,
    keep: &Keep,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let people = match people {
        People::Failed => {
            let step = step.clone();
            let failed = div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(9.))
                .child(
                    div()
                        .w_full()
                        .child(problem("people-problem", words::PEOPLE_FAILED)),
                )
                .child(
                    Button::new("people-again", "もう一度試す", Skin::NORMAL)
                        .min_h(px(38.))
                        .px(px(15.))
                        .child("もう一度試す")
                        .on_click(move |_, window, cx| step(Step::Retry, window, cx)),
                );
            return Some(failed.into_any_element());
        }
        People::Here(people) if people.is_empty() => {
            return Some(full("nobody-to-invite", words::NOBODY_TO_INVITE).into_any_element());
        }
        _ if invited.len() >= MAX_INVITED => {
            return Some(full("invited-full", words::invited_full()).into_any_element());
        }
        People::Loading => None,
        People::Here(people) => {
            let is_invited = |person: &Person| invited.iter().any(|one| one.person.id == person.id);
            let others: Vec<_> = people.iter().filter(|one| !is_invited(one)).collect();
            // All of them are on the list.
            if others.is_empty() {
                return None;
            }
            Some(others)
        }
    };
    let face = match people {
        None => words::PEOPLE_LOADING,
        Some(_) => PICK,
    };
    let button = Button::new("add-person", PICK, SELECT)
        .track_focus(&keep.picker)
        .w_full()
        .min_h(px(44.))
        .px(px(13.))
        .justify_between()
        .child(face)
        .icon(Icon::Down, px(18.));
    let Some(others) = people else {
        return Some(button.enabled(false).into_any_element());
    };
    let choices = others
        .into_iter()
        .map(|person| {
            let (person, step) = (person.clone(), step.clone());
            Choice::new(
                format!("add-{}", person.id),
                None,
                person.display_name.clone(),
                move |window, cx| step(Step::Add(person.clone()), window, cx),
            )
        })
        .collect();
    // The list is as wide as its button, which has been drawn before it opens.
    let width = window.use_keyed_state("picker-width", cx, |_, _| px(208.));
    let known = *width.read(cx);
    let measure = canvas(
        move |bounds, _, cx| width.update(cx, |width, _| *width = bounds.size.width),
        |_, _, _, _| {},
    );
    let space = Space::of(window, cx);
    Some(
        div()
            .relative()
            .child(measure.absolute().size_full())
            .child(list("people-menu", button, choices, known, space).w_full())
            .into_any_element(),
    )
}

fn line(
    InvitedPerson { person, co_host }: &InvitedPerson,
    step: Option<&OnStep>,
    has_room: bool,
    keep: &Keep,
) -> impl Styled + ParentElement + IntoElement {
    let co_host = *co_host;
    let Person { id, display_name } = person;
    let mark = co_host.then_some("共同ホスト");
    let what: Vec<&str> = [display_name.as_str()].into_iter().chain(mark).collect();
    let line = div()
        .id(SharedString::from(format!("invited-{id}")))
        .role(Role::ListItem)
        .aria_label(what.join("　"))
        .test_support()
        .flex()
        .items_center()
        .gap(px(11.))
        .py(px(12.))
        .child(avatar(display_name, px(38.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .typed(Type::new(13., 600., 1.6))
                .child(display_name.clone()),
        );
    let Some(step) = step else {
        return line.when(co_host, |line| line.child(tag("共同ホスト")));
    };
    let mark = {
        let (step, id) = (step.clone(), id.clone());
        Tick::new(
            format!("co-host-{id}"),
            "共同ホスト",
            co_host,
            move |on, window, cx| {
                step(Step::CoHost(id.clone(), on), window, cx);
            },
        )
        .name(words::co_host_mark(display_name))
        .enabled(co_host || has_room)
    };
    let remove = {
        let (step, person, picker) = (step.clone(), id.clone(), keep.picker.clone());
        Button::new(
            SharedString::from(format!("uninvite-{id}")),
            words::take_off_the_list(display_name),
            Skin::QUIET,
        )
        .tip()
        .size(px(36.))
        .mr(px(-6.))
        .icon(Icon::Close, icon::NORMAL)
        .on_click(move |_, window, cx| {
            picker.focus(window, cx);
            step(Step::Remove(person.clone()), window, cx);
        })
    };
    line.child(mark).child(remove)
}

fn quiet(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .typed(theme::SMALL)
        .text_color(theme::QUIET)
        .child(text.into())
}

fn full(id: &'static str, text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Status)
        .aria_label(text.clone())
        .test_support()
        .typed(theme::SMALL)
        .text_color(theme::QUIET)
        .child(text)
}

/// It looks like an input, because it takes something in.
pub const SELECT: Skin = Skin {
    face: theme::TINT,
    face_hover: theme::OVER,
    line: theme::LINE,
    words: Type::new(14., 400., 1.6),
    ..Skin::BARE
};
