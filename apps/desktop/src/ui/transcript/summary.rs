//! The summary of a transcript, in every state.

use std::f32::consts::TAU;
use std::time::Duration;

use clowdermeet_protocol::{RecordingTexts, Summary, SummaryState, TextServices};
use gpui_kit::prelude::*;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Context, Div, PathBuilder, Rgba, Role as Aria,
    SharedString, TestSupportExt as _, Window, canvas, div, point, px,
};

use super::flow::{flow, room_for, width_of};
use super::line::TEXT;
use super::questions::About;
use super::{Reading, Text, heard, offer};
use crate::ui::choice::helper;
use crate::ui::dates::date_and_time;
use crate::ui::icon::Icon;
use crate::ui::page::{hint, problem};
use crate::ui::parts::{MOTION_FPS, Tone};
use crate::ui::text::spaced;
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::transcript::{
    self as words, Kind, STOP, TRY_AGAIN, WayOn, lines_untold, parts::CLOSE, summary as says,
    summary_use, way_on,
};

/// What anything in it says.
const WORDS: Type = Type::new(13., 400., 1.8);

impl Reading {
    /// None if there is nothing to see or to do for this person.
    pub(super) fn render_summary(
        &self,
        texts: &RecordingTexts,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let Text::Here(text) = &self.text else {
            return None;
        };
        let controls = self.controls();
        let state = texts.summary;
        let is_working = state == SummaryState::Working;
        let failed = match state {
            SummaryState::Failed { reason, again_at } if controls => Some((reason, again_at)),
            _ => None,
        };
        // The list says it first if somebody else has deleted it.
        let shown = text.summary.as_ref();
        let shown = shown.filter(|_| state != SummaryState::None);
        // Not while a whole new transcript comes, with which this one goes.
        let services = self.services.as_ref();
        let makes = services.filter(|services| services.summary.is_some() && !self.is_replaced());
        let missing = makes.filter(|_| controls && state == SummaryState::None);
        if shown.is_none() && !is_working && failed.is_none() && missing.is_none() {
            return None;
        }
        let button = |id, word, press| self.button(id, word, Kind::Summary, press, cx);
        let made = shown.map(|summary| says::made(&date_and_time(summary.made_at)));
        let mut about = div().child(heading(
            says::SUMMARY,
            self.level(),
            Icon::Sparkle,
            theme::ACCENT,
            made.map(SharedString::from),
        ));
        if let Some(services) = missing {
            let make = button("summary-make", says::MAKE, |this, _, cx| {
                this.make_summary(cx);
            });
            about = about
                .child(said("summary-state", says::NONE.into(), Aria::Label))
                .child(div().flex().mt(px(10.)).child(make))
                .children(sent(texts, services));
        }
        if is_working {
            let stop = controls.then(|| {
                button("summary-stop", STOP, |this, _, cx| this.stop_summary(cx)).ml_auto()
            });
            about = about.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(turning(cx))
                    .child(said("summary-state", says::WORKING.into(), Aria::Status))
                    .children(stop),
            );
        }
        if let Some((reason, again_at)) = failed {
            let why = self.why(Kind::Summary, reason, again_at);
            let way = way_on(reason).filter(|_| makes.is_some());
            let again = way.map(|way| {
                let word = match way {
                    WayOn::Again => TRY_AGAIN,
                    WayOn::Anew => says::MAKE,
                };
                button("summary-make", word, |this, _, cx| this.make_summary(cx))
            });
            let close = button("summary-close", CLOSE, |this, _, cx| this.stop_summary(cx));
            let text = format!("{}{why}", says::FAILED);
            let buttons = again.into_iter().chain([close]).collect();
            about = about
                .child(offer("summary-failed", text, Tone::Problem, buttons).my(px(10.)))
                .children(
                    makes
                        .filter(|_| way.is_some())
                        .and_then(|makes| sent(texts, makes)),
                );
        }
        let is_old = shown.is_some_and(|summary| summary.outdated);
        let again = || {
            button("summary-again", says::MAKE_AGAIN, |this, window, cx| {
                this.ask(About::SummaryAgain, None, window, cx);
            })
        };
        let can_be_made_again = controls && makes.is_some() && failed.is_none();
        if is_old && !is_working {
            let again = can_be_made_again.then(again).into_iter().collect();
            about = about.child(offer("summary-old", says::OLD, Tone::Calm, again).my(px(10.)));
        }
        let problem = self.problem_of(Kind::Summary);
        about = about
            .children(problem.map(|text| div().my(px(10.)).child(problem_of_it(text))))
            .children(shown.map(|summary| {
                let text = SharedString::from(summary.overview.clone());
                said("summary-text", text, Aria::Paragraph).mt(px(if is_working {
                    10.
                } else {
                    8.
                }))
            }));
        let mut all = div()
            .flex()
            .flex_col()
            .gap(px(23.))
            .typed(WORDS)
            .text_color(TEXT)
            .child(about);
        if let Some(summary) = shown {
            all = all.children(self.render_parts(summary, window, cx));
            if controls && !is_working {
                let again = (can_be_made_again && !is_old).then(again);
                let delete = button("summary-delete", says::DELETE, |this, window, cx| {
                    this.ask(About::SummaryDelete, None, window, cx);
                });
                all = all.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .pt(px(10.))
                        .children(again)
                        .child(delete),
                );
            }
        }
        Some(all)
    }

    /// Each only if there is something in it.
    fn render_parts(&self, summary: &Summary, window: &Window, cx: &Context<Self>) -> Vec<Div> {
        let topics: Vec<_> = summary.topics.iter().enumerate().collect();
        let topics = topics.iter().map(|(at, topic)| {
            let time = topic.start_ms.map(|ms| {
                let id = SharedString::from(format!("play-topic-{at}"));
                self.render_moment(id, ms, 11., theme::QUIET, None, cx)
                    .ml(px(-6.))
            });
            let title = div()
                .typed(Type::new(13., 700., 1.8))
                .child(topic.title.clone());
            let words = div().flex_1().min_w_0().child(title);
            let words = words.child(topic.text.clone());
            let id = SharedString::from(format!("topic-{at}"));
            let text = format!("{}　{}", topic.title, topic.text);
            div()
                .flex()
                .items_start()
                .gap(px(9.))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .w(px(32.))
                        .h(WORDS.line_height())
                        .children(time),
                )
                .child(heard(words, id, Aria::ListItem, text))
                .into_any_element()
        });
        let topics: Vec<_> = topics.collect();
        let entry = |id: String, bold: &str, text: &str, who: Option<&str>, ms: Option<u64>| {
            self.render_entry(id.into(), bold, text, who, ms, window, cx)
        };
        let mentions = summary.mentions.iter().enumerate().map(|(at, mention)| {
            let text = format!("{} {}", mention.name, mention.note);
            let id = format!("mention-{at}");
            entry(id, &mention.name, text.trim_end(), None, mention.start_ms)
        });
        let mentions: Vec<_> = mentions.collect();
        let decisions = summary.decisions.iter().enumerate().map(|(at, decision)| {
            let id = format!("decision-{at}");
            entry(id, "", &decision.text, None, decision.start_ms)
        });
        let decisions: Vec<_> = decisions.collect();
        let actions = summary.actions.iter().enumerate().map(|(at, action)| {
            let id = format!("action-{at}");
            let who = action.who.as_deref();
            entry(id, "", &action.text, who, action.start_ms)
        });
        let actions: Vec<_> = actions.collect();
        [
            (says::TOPICS, Icon::Note, theme::QUIET, 11., topics),
            (says::MENTIONS, Icon::Pin, theme::QUIET, 7., mentions),
            (says::DECISIONS, Icon::Done, theme::GOOD, 7., decisions),
            (says::ACTIONS, Icon::Tasks, theme::WARN, 7., actions),
        ]
        .into_iter()
        .filter(|(.., entries)| !entries.is_empty())
        .map(|(title, icon, color, gap, entries)| {
            let entries = div().flex().flex_col().gap(px(gap)).children(entries);
            div()
                .child(heading(title, self.level() + 1, icon, color, None))
                .child(entries)
        })
        .collect()
    }

    /// One of a list, with who it is about and when it was said at its end.
    #[expect(clippy::too_many_arguments, reason = "each entry has a few of them")]
    fn render_entry(
        &self,
        id: SharedString,
        bold: &str,
        text: &str,
        who: Option<&str>,
        ms: Option<u64>,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let between = px(4.);
        let mut width = px(0.);
        if let Some(who) = who {
            width += width_of(who, WHO, window) + between;
        }
        if let Some(ms) = ms {
            width += width_of(&words::time(ms), Type::new(11., 400., 1.6), window) + between;
        }
        let told = match who {
            Some(who) => format!("{text}　{who}"),
            None => text.to_owned(),
        };
        let has_end = width > px(0.);
        let at = text.len() + " ".len();
        let text = match has_end {
            true => format!("{text}{}", room_for(width, window)),
            false => text.to_owned(),
        };
        let end = has_end.then(|| {
            let time = ms.map(|ms| {
                let id = SharedString::from(format!("play-{id}"));
                self.render_moment(id, ms, 11., theme::QUIET, None, cx)
                    .ml(px(-6.))
            });
            let end = div()
                .flex()
                .items_center()
                .gap(between)
                .children(who.map(|who| {
                    div()
                        .whitespace_nowrap()
                        .typed(WHO)
                        .text_color(theme::QUIET)
                        .child(who.to_owned())
                }))
                .children(time);
            (at, end.into_any_element())
        });
        let dot = div()
            .flex_none()
            .size(px(5.))
            .mt(px(9.))
            .mr(px(2.))
            .ml(px(4.))
            .rounded_full()
            .bg(theme::QUIET);
        let text = flow(text.into(), bold.len(), Vec::new(), end).line_height(WORDS.line_height());
        let words = div().flex_1().min_w_0().child(text);
        div()
            .flex()
            .items_start()
            .gap(px(9.))
            .child(dot)
            .child(heard(words, id, Aria::ListItem, told))
            .into_any_element()
    }
}

const WHO: Type = Type::new(12., 400., 1.6);

fn heading(
    title: &'static str,
    level: usize,
    icon: Icon,
    color: Rgba,
    beside: Option<SharedString>,
) -> Div {
    let title = div()
        .id(SharedString::from(format!("heading-{title}")))
        .role(Aria::Heading)
        .aria_level(level)
        .aria_label(title)
        .test_support()
        .child(spaced(title, px(14. * theme::HEADING_SPACING)));
    let beside = beside.map(|text| {
        let words = div().ml_auto().typed(Type::new(11., 450., 1.4));
        let words = words.text_color(theme::QUIET).child(text.clone());
        heard(words, "summary-made", Aria::Label, text)
    });
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .mb(px(9.))
        .typed(Type::new(14., 650., 1.4))
        .text_color(theme::TEXT)
        .child(icon.view(px(18.), color))
        .child(title)
        .children(beside)
}

fn said(id: &'static str, text: SharedString, role: Aria) -> impl Styled + IntoElement {
    heard(div().min_w_0().child(text.clone()), id, role, text)
}

fn problem_of_it(text: SharedString) -> impl IntoElement {
    problem("summary-problem", text)
}

/// Below the button for a summary: what goes to whom then, and what to know before if not everybody was told.
fn sent(texts: &RecordingTexts, services: &TextServices) -> Option<Div> {
    let uses = summary_use(services)?;
    let untold = lines_untold(texts, services);
    Some(
        div()
            .child(heard(helper(uses.clone()), "summary-use", Aria::Label, uses).mt(px(8.)))
            .children(untold.map(|text| div().my(px(10.)).child(hint("summary-untold", text)))),
    )
}

/// Something is on its way.
fn turning(cx: &App) -> AnyElement {
    const SIZE: f32 = 16.;
    const LINE: f32 = 2.;
    let ring = div()
        .relative()
        .flex_none()
        .size(px(SIZE))
        .rounded_full()
        .border(px(LINE))
        .border_color(theme::OVER);
    // A quarter of it, which begins at this share of a round.
    let quarter = |begin: f32| {
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let radius = (SIZE - LINE) / 2.;
                let middle = bounds.center();
                let at = |share: f32| {
                    let (sin, cos) = (share * TAU).sin_cos();
                    point(middle.x + px(radius * cos), middle.y + px(radius * sin))
                };
                let mut arc = PathBuilder::stroke(px(LINE));
                arc.move_to(at(begin));
                let radii = point(px(radius), px(radius));
                arc.arc_to(radii, px(0.), false, true, at(begin + 0.25));
                if let Ok(arc) = arc.build() {
                    window.paint_path(arc, theme::ACCENT);
                }
            },
        )
        .absolute()
        .top(px(-LINE))
        .left(px(-LINE))
        .size(px(SIZE))
    };
    // From where the upper quarter of a ring begins.
    const UP: f32 = 0.625;
    if cx.reduce_motion() {
        return ring.child(quarter(UP)).into_any_element();
    }
    let round = Animation::new(Duration::from_secs(1)).repeat();
    ring.with_animation(
        "turning",
        round.with_max_fps(MOTION_FPS),
        move |ring, round| ring.child(quarter(UP + round)),
    )
    .into_any_element()
}
