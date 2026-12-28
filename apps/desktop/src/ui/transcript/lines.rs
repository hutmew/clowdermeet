//! The lines: looking for something in them, correcting one, and one word for another in all of them. There can be
//! thousands, so `Rows` makes only those in sight.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use clowdermeet_protocol::{
    Corrected, Correction, CorrectionRequest, LineId, MAX_LINE_LENGTH, ParticipantId, Transcript,
};
use gpui_kit::component::input::{Escape, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FocusHandle, Focusable as _, IndentAdjustment,
    LineFragment, Pixels, Rgba, Role as Aria, SharedString, Subscription, TestSupportExt as _,
    Window, div, px,
};

use super::flow::{flow, room_for, width_of};
use super::line::{BELOW_NAME, BESIDE_FACE, FACE, NAME, WORDS, line, moment};
use super::playing::BLEEDS;
use super::rows::{Heights, To, Was, rows};
use super::{Reading, ReadingEvent, Text, small};
use crate::ui::button::{Button, Skin};
use crate::ui::choice::helper;
use crate::ui::field::{
    LineEvent, LongLine, State, field, give_up_word, keep_within, search_field,
};
use crate::ui::icon::{self, Icon};
use crate::ui::page::problem;
use crate::ui::parts::{avatar, wave};
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::transcript::{self as words, lines as says};

/// The letters of the word that takes the place of another one.
const MOST_IN_A_WORD: usize = 50;

pub(super) struct Lines {
    pub(super) search: Entity<InputState>,
    /// What stood in that field when it was looked at last.
    typed: SharedString,
    /// The same without the spaces around it.
    sought: String,
    correcting: Option<Correcting>,
    replacing: Option<Replacing>,
    /// Those that are shown.
    rows: Rc<Vec<Row>>,
    /// How many have what somebody looks for. None while nobody does.
    found: Option<usize>,
    /// The times are longer than a picture is wide.
    has_hours: bool,
    heights: Heights,
    focus: HashMap<LineId, Focus>,
    /// The one that had the keyboard in the last picture.
    used: Option<LineId>,
    /// Behind a line that somebody has corrected, for the words that say so.
    room: SharedString,
    _search: [Subscription; 2],
}

/// Of a line.
#[derive(Clone)]
struct Focus {
    /// All of it.
    row: FocusHandle,
    pen: FocusHandle,
}

/// A line that is shown.
struct Row {
    id: LineId,
    start_ms: u64,
    /// With the room for the words that say that it was corrected.
    text: SharedString,
    corrected: bool,
    name: SharedString,
    /// Name and picture stand at it.
    is_named: bool,
    /// Where it has what somebody is looking for.
    places: Vec<Range<usize>>,
}

/// A line that somebody is correcting.
struct Correcting {
    id: LineId,
    start_ms: u64,
    participant: ParticipantId,
    /// What stood there when it was opened. If something else stands there now, somebody else was quicker.
    was: String,
    field: Entity<LongLine>,
    busy: bool,
    problem: Option<SharedString>,
    _events: Subscription,
}

/// One word for another in all lines that were found.
struct Replacing {
    by: Entity<InputState>,
    busy: bool,
    problem: Option<SharedString>,
    _events: Subscription,
}

impl Lines {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Reading>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(says::SEARCH));
        let subscriptions = [
            // An unfinished word is looked for too, as in the browser, and the field has no event for that.
            cx.observe(&search, |this, _, cx| this.look_for_it(cx)),
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
        ];
        let corrected = width_of(says::CORRECTED, SMALL_WORDS, window);
        Self {
            search,
            typed: SharedString::default(),
            sought: String::new(),
            correcting: None,
            replacing: None,
            rows: Rc::default(),
            found: None,
            has_hours: false,
            heights: Heights::default(),
            focus: HashMap::new(),
            used: None,
            room: room_for(corrected, window).into(),
            _search: subscriptions,
        }
    }

    fn row_of(&self, line: LineId) -> Option<usize> {
        self.rows.iter().position(|row| row.id == line)
    }

    /// Whether the keyboard is in one of the fields.
    pub(super) fn types(&self, window: &Window, cx: &App) -> bool {
        let replacing = self.replacing.as_ref().map(|replacing| &replacing.by);
        let correcting = self.correcting.as_ref().map(|correcting| &correcting.field);
        self.search.focus_handle(cx).is_focused(window)
            || replacing.is_some_and(|by| by.focus_handle(cx).is_focused(window))
            || correcting.is_some_and(|field| {
                let input = field.read(cx).input();
                input.focus_handle(cx).is_focused(window)
            })
    }
}

/// The same line. Another transcript in place of this one can have a line of the same number.
fn line_of(text: &Transcript, correcting: &Correcting) -> Option<usize> {
    text.lines.iter().position(|line| {
        line.id == correcting.id
            && line.start_ms == correcting.start_ms
            && line.participant_id == correcting.participant
    })
}

impl Reading {
    /// Whether this person may correct lines, and it is worth it.
    fn can_correct(&self) -> bool {
        self.controls() && !self.is_replaced()
    }

    /// The lines are other ones than before, or what is looked for in them.
    pub(super) fn show_lines(&mut self) {
        let lines = &mut self.lines;
        let Text::Here(text) = &self.text else {
            lines.rows = Rc::default();
            lines.heights = Heights::default();
            lines.found = None;
            lines.correcting = None;
            lines.replacing = None;
            return;
        };
        let open = lines.correcting.as_ref();
        let open = open.and_then(|correcting| line_of(text, correcting));
        if open.is_none() {
            lines.correcting = None;
        }
        let names: HashMap<_, SharedString> = text
            .speakers
            .iter()
            .map(|speaker| (&speaker.participant_id, speaker.display_name.clone().into()))
            .collect();
        let begins = words::begins_turn(&text.lines);
        let shown = text.lines.iter().zip(begins).enumerate();
        let shown = shown.filter_map(|(at, (line, begins))| {
            let places = words::matches(&line.text, &lines.sought);
            let is_shown = lines.sought.is_empty() || !places.is_empty() || open == Some(at);
            is_shown.then(|| Row {
                id: line.id,
                start_ms: line.start_ms,
                text: match line.corrected {
                    true => format!("{}{}", line.text, lines.room).into(),
                    false => line.text.clone().into(),
                },
                corrected: line.corrected,
                name: names.get(&line.participant_id).cloned().unwrap_or_default(),
                is_named: begins || !places.is_empty(),
                places,
            })
        });
        let shown: Vec<_> = shown.collect();
        let before: HashMap<_, _> = (lines.rows.iter().enumerate())
            .map(|(at, row)| ((row.id, row.start_ms), at))
            .collect();
        let was = shown.iter().map(|row| {
            let at = *before.get(&(row.id, row.start_ms))?;
            let old = &lines.rows[at];
            let same = old.text == row.text && old.is_named == row.is_named;
            Some(Was { row: at, same })
        });
        lines.heights.change(was.collect());
        lines.rows = Rc::new(shown);
        let found = lines.rows.iter().filter(|row| !row.places.is_empty());
        lines.found = (!lines.sought.is_empty()).then(|| found.count());
        lines.has_hours = text
            .lines
            .last()
            .is_some_and(|line| line.start_ms >= 3_600_000);
    }

    /// Something else may stand in the field for that.
    fn look_for_it(&mut self, cx: &mut Context<Self>) {
        let typed = self.lines.search.read(cx).value();
        if typed == self.lines.typed {
            return;
        }
        if typed.is_empty() {
            self.lines.replacing = None;
        }
        self.lines.sought = typed.trim().to_owned();
        self.lines.typed = typed;
        self.show_lines();
        cx.notify();
    }

    fn empty_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.lines.search.clone();
        search.update(cx, |search, cx| search.set_value("", window, cx));
        self.look_for_it(cx);
    }

    /// Shows a line that was found among the others.
    fn show_around(&mut self, line: LineId, window: &mut Window, cx: &mut Context<Self>) {
        self.empty_search(window, cx);
        if let Some(row) = self.lines.row_of(line) {
            self.lines.heights.bring(row, To::Middle);
            // It shows which one it is, and Tab goes on from there.
            self.focus_of(line, cx).row.focus(window, cx);
        }
    }

    fn focus_of(&mut self, line: LineId, cx: &mut Context<Self>) -> Focus {
        let focus = self.lines.focus.entry(line).or_insert_with(|| Focus {
            row: cx.focus_handle(),
            pen: cx.focus_handle(),
        });
        focus.clone()
    }

    /// What was typed into another line is not lost by a press beside it. The keyboard goes back there.
    fn has_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(correcting) = &self.lines.correcting else {
            return false;
        };
        let field = correcting.field.clone();
        if field.read(cx).text(cx) == correcting.was {
            return false;
        }
        if let Some(row) = self.lines.row_of(correcting.id) {
            self.lines.heights.bring(row, To::Edge);
        }
        field.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
        true
    }

    fn correct(&mut self, line: LineId, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_unsaved(window, cx) {
            return;
        }
        let Text::Here(text) = &self.text else {
            return;
        };
        let Some(line) = text.lines.iter().find(|one| one.id == line).cloned() else {
            return;
        };
        let field = LongLine::new(
            "correction",
            says::CORRECT,
            says::EMPTY_HINT,
            MAX_LINE_LENGTH,
            &line.text,
            window,
            cx,
        );
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            LineEvent::Changed => cx.notify(),
            LineEvent::Send => this.save_line(window, cx),
            LineEvent::GiveUp => this.close_line(window, cx),
        });
        field.update(cx, |field, cx| field.focus(window, cx));
        self.lines.replacing = None;
        self.lines.correcting = Some(Correcting {
            id: line.id,
            start_ms: line.start_ms,
            participant: line.participant_id,
            was: line.text,
            field,
            busy: false,
            problem: None,
            _events: events,
        });
        self.show_lines();
        if let Some(row) = self.lines.row_of(line.id) {
            self.lines.heights.bring(row, To::Edge);
        }
        cx.notify();
    }

    /// The line stands there again as it is by now.
    fn close_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(correcting) = self.lines.correcting.take() else {
            return;
        };
        let place = self.lines.row_of(correcting.id).unwrap_or_default();
        let focus = self.lines.focus.get(&correcting.id);
        let was_here = focus.is_some_and(|focus| focus.row.contains_focused(window, cx));
        self.show_lines();
        if was_here {
            self.go_to_pen(place, window, cx);
        }
        cx.notify();
    }

    /// The keyboard goes to the pen of this row, or of the last one if there are fewer by now.
    fn go_to_pen(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let row = row.min(self.lines.rows.len().saturating_sub(1));
        let line = self.lines.rows.get(row).map(|row| row.id);
        match line {
            Some(line) if self.can_correct() => {
                self.lines.heights.bring(row, To::Edge);
                self.focus_of(line, cx).pen.focus(window, cx);
            }
            Some(_) => self.focus.focus(window, cx),
            None => {
                let search = self.lines.search.clone();
                search.update(cx, |search, cx| search.focus(window, cx));
            }
        }
    }

    fn save_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Text::Here(text) = &self.text else {
            return;
        };
        let Some(correcting) = &mut self.lines.correcting else {
            return;
        };
        let Some(line) = line_of(text, correcting).map(|line| &text.lines[line]) else {
            return;
        };
        if correcting.busy {
            return;
        }
        let typed = correcting.field.read(cx).text(cx).trim().to_owned();
        if typed == line.text {
            return self.close_line(window, cx);
        }
        correcting.busy = true;
        correcting.problem = None;
        let id = line.id;
        let field = correcting.field.entity_id();
        let request = CorrectionRequest {
            lines: vec![Correction {
                id,
                text: typed,
                // Whoever saves once more has read what stands there by now.
                was: line.text.clone(),
            }],
        };
        let backend = &self.shared.backend;
        let answer = backend.correct_lines(self.of.clone(), request);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Another line may be open by now.
                let is_open = |this: &Self| {
                    let correcting = this.lines.correcting.as_ref();
                    correcting.is_some_and(|open| open.field.entity_id() == field)
                };
                match answer {
                    Ok(corrected) if corrected.late.is_empty() => {
                        // While the line is still there, or nobody knows where the keyboard goes.
                        let closes = is_open(this);
                        this.put(&[id], &corrected);
                        if closes {
                            this.close_line(window, cx);
                        }
                        this.show_lines();
                    }
                    Ok(corrected) => {
                        this.put(&[id], &corrected);
                        this.answer_line(is_open(this), None);
                        this.show_lines();
                    }
                    Err(failure) => {
                        this.hear(&failure, cx);
                        let problem = words::refused(&failure).into();
                        this.answer_line(is_open(this), Some(problem));
                    }
                }
                cx.emit(ReadingEvent::Changed);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn answer_line(&mut self, is_open: bool, problem: Option<SharedString>) {
        let correcting = self.lines.correcting.as_mut().filter(|_| is_open);
        if let Some(correcting) = correcting {
            correcting.busy = false;
            correcting.problem = problem;
        }
    }

    /// The lines that somebody has sent are now as the server says. One that is not in the answer is gone.
    fn put(&mut self, asked: &[LineId], corrected: &Corrected) {
        // An answer to an earlier question would bring back what was there before.
        self.loading = None;
        let Text::Here(text) = &mut self.text else {
            return;
        };
        let asked: HashSet<_> = asked.iter().collect();
        let mut now: HashMap<_, _> = corrected.lines.iter().map(|line| (line.id, line)).collect();
        text.lines.retain_mut(|line| {
            if !asked.contains(&line.id) {
                return true;
            }
            let answer = now.remove(&line.id);
            if let Some(answer) = answer {
                *line = answer.clone();
            }
            answer.is_some()
        });
    }

    fn open_replacing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_unsaved(window, cx) {
            return;
        }
        let by = cx.new(|cx| InputState::new(window, cx));
        let events = cx.subscribe_in(&by, window, |this, by, event, window, cx| {
            match event {
                InputEvent::Change => by.update(cx, |by, cx| {
                    keep_within(by, MOST_IN_A_WORD, window, cx);
                }),
                // Such a Return only ends a word.
                InputEvent::PressEnter { .. } if !by.read(cx).is_composing() => {
                    this.replace_all(window, cx);
                }
                _ => {}
            }
            cx.notify();
        });
        by.update(cx, |by, cx| by.focus(window, cx));
        self.lines.correcting = None;
        self.lines.replacing = Some(Replacing {
            by,
            busy: false,
            problem: None,
            _events: events,
        });
        self.show_lines();
        cx.notify();
    }

    fn close_replacing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lines.replacing.take().is_some() {
            let search = self.lines.search.clone();
            search.update(cx, |search, cx| search.focus(window, cx));
            cx.notify();
        }
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Text::Here(text) = &self.text else {
            return;
        };
        let Some(replacing) = self.lines.replacing.as_mut().filter(|one| !one.busy) else {
            return;
        };
        let by = replacing.by.read(cx).value();
        if by.trim().is_empty() {
            return;
        }
        replacing.busy = true;
        replacing.problem = None;
        let words::Replacements { parts, too_long } =
            words::replacements(&text.lines, &self.lines.sought, by.trim());
        let (backend, of) = (self.shared.backend.clone(), self.of.clone());
        let toast = self.shared.toast.clone();
        // One part after the other, and all of them also if somebody leaves meanwhile.
        cx.spawn_in(window, async move |this, cx| {
            let (mut done, mut left) = (0, too_long);
            for lines in parts {
                let asked: Vec<_> = lines.iter().map(|line| line.id).collect();
                let answer = backend.correct_lines(of.clone(), CorrectionRequest { lines });
                match answer.await {
                    Ok(corrected) => {
                        done += asked.len() - corrected.late.len();
                        left += corrected.late.len();
                        let _ = this.update(cx, |this, cx| {
                            this.put(&asked, &corrected);
                            this.show_lines();
                            cx.notify();
                        });
                    }
                    Err(failure) => {
                        // Those before it are not found any more, and the rest can be tried again.
                        let _ = this.update(cx, |this, cx| {
                            this.hear(&failure, cx);
                            if let Some(replacing) = &mut this.lines.replacing {
                                replacing.busy = false;
                                replacing.problem = Some(words::refused(&failure).into());
                            }
                            cx.emit(ReadingEvent::Changed);
                            cx.notify();
                        });
                        return;
                    }
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.close_replacing(window, cx);
                cx.emit(ReadingEvent::Changed);
            });
            let done = (done > 0).then(|| says::replaced(done));
            let left = (left > 0).then(|| says::not_replaced(left));
            let said = done.into_iter().chain(left).collect::<String>();
            if !said.is_empty() {
                let _ = cx.update(|_, cx| toast.update(cx, |toast, cx| toast.say(said, cx)));
            }
        })
        .detach();
        cx.notify();
    }

    /// The one thing that Escape does about the lines. False if there is nothing for it to do.
    pub(super) fn escape_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.lines.correcting.is_some() {
            self.close_line(window, cx);
        } else if self.lines.replacing.is_some() {
            self.close_replacing(window, cx);
        } else if !self.lines.search.read(cx).value().is_empty() {
            self.empty_search(window, cx);
        } else {
            return false;
        }
        true
    }

    /// In a field of one line. While a word is being composed the key belongs to that.
    fn escape_from(
        &mut self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if give_up_word(input, window, cx) || self.escape_lines(window, cx) {
            cx.stop_propagation();
        }
    }

    pub(super) fn render_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let search = self.lines.search.clone();
        let field = search_field("search-lines", says::SEARCH, &search, window, cx)
            .mt(px(12.))
            .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                this.escape_from(&search, window, cx);
            }));
        let found = self.lines.found;
        let said = SharedString::from(match found {
            None => String::new(),
            Some(0) => says::NOTHING_FOUND.to_owned(),
            Some(found) => says::found(found),
        });
        let found = found.filter(|found| *found > 0);
        let opens = found.is_some() && self.can_correct() && self.lines.replacing.is_none();
        let opens = opens.then(|| {
            Button::new("replace-open", says::REPLACE, Skin::NORMAL)
                .min_h(px(38.))
                .px(px(15.))
                .icon(Icon::Pen, icon::SMALL)
                .child(says::REPLACE)
                .on_click(cx.listener(|this, _, window, cx| this.open_replacing(window, cx)))
        });
        let line = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .map(|line| match said.is_empty() {
                true => line.h(px(14.)).overflow_hidden(),
                false => line.min_h(px(54.)),
            })
            .typed(Type::new(13., 400., 1.6))
            .child(
                div()
                    .id("lines-found")
                    .role(Aria::Status)
                    .aria_label(said.clone())
                    .test_support()
                    .child(said),
            )
            .children(opens);
        let replacing = found.and_then(|found| self.render_replacing(found, window, cx));
        div()
            .child(field)
            .child(line)
            .children(replacing)
            .child(self.render_rows(window, cx))
    }

    fn render_replacing(
        &self,
        found: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let replacing = self.lines.replacing.as_ref()?;
        let word = SharedString::from(says::replace(found));
        let by = replacing.by.clone();
        let is_empty = by.read(cx).value().trim().is_empty();
        let field = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(field(
                "replace-word",
                says::NEW_WORD,
                &by,
                State::Open,
                window,
                cx,
            ))
            .child(helper(says::REPLACE_HINT))
            .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                this.escape_from(&by, window, cx);
            }));
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                small(Button::new("replace-confirm", word.clone(), PRIMARY))
                    .enabled(!is_empty)
                    .busy(replacing.busy)
                    .child(word)
                    .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
            )
            .child(
                small(Button::new("replace-cancel", words::CANCEL, Skin::NORMAL))
                    .child(words::CANCEL)
                    .on_click(cx.listener(|this, _, window, cx| this.close_replacing(window, cx))),
            );
        let failed = replacing.problem.clone();
        let form = div()
            .id("replace")
            .role(Aria::Group)
            .aria_label(says::REPLACE)
            .test_support()
            .flex()
            .flex_col()
            .gap(px(14.))
            .mb(px(16.))
            .p(px(14.))
            .rounded(theme::SMALL_RADIUS)
            .bg(theme::TINT)
            .child(field)
            .children(failed.map(|text| problem("replace-problem", text)))
            .child(buttons);
        Some(form)
    }

    fn render_rows(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let shown = self.lines.rows.clone();
        // Whoever has the keyboard, or types, keeps that also when the line is out of sight.
        let mut used = None;
        for row in self.lines.heights.made() {
            let Some(line) = shown.get(row).map(|row| row.id) else {
                continue;
            };
            let focus = self.lines.focus.get(&line);
            if focus.is_some_and(|focus| focus.row.contains_focused(window, cx)) {
                used = Some((row, line));
            }
        }
        let line = used.map(|(_, line)| line);
        // What Tab leads to can be below the player.
        if let Some((row, _)) = used
            && line != self.lines.used
            && window.last_input_was_keyboard()
        {
            self.lines.heights.bring(row, To::Edge);
        }
        self.lines.used = line;
        let open = self.lines.correcting.as_ref();
        let open = open.and_then(|correcting| self.lines.row_of(correcting.id));
        let kept = used
            .into_iter()
            .flat_map(|(row, _)| [row.saturating_sub(1), row, row + 1])
            .chain(open);

        let reading = cx.entity();
        let make = move |row: usize, window: &mut Window, cx: &mut App| {
            reading.update(cx, |this, cx| this.render_row(row, window, cx))
        };
        let count = shown.len();
        let look = Look {
            face: self.face(),
            has_pens: self.can_correct(),
        };
        let expect = move |width: Pixels, cx: &App| look.expect(&shown, open, width, cx);
        let covered = self.stuck.covers();
        let heights = &self.lines.heights;
        div().mx(-BLEEDS).child(
            rows(heights, count, &self.scroll, expect, make)
                .also(kept)
                .covered(covered),
        )
    }

    /// How wide the picture is and the space beside it. The times of a long recording need more.
    fn face(&self) -> (Pixels, Pixels) {
        match self.lines.has_hours {
            true => (px(38.), px(8.)),
            false => (FACE, BESIDE_FACE),
        }
    }

    fn render_row(
        &mut self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = self.lines.rows.clone();
        let Some(row) = rows.get(row) else {
            return div().into_any_element();
        };
        let Row {
            id,
            start_ms,
            text,
            corrected,
            name,
            is_named,
            places,
        } = row;
        let id = *id;
        let named = |part: &str| SharedString::from(format!("{part}-{}", id.0));
        let focus = self.focus_of(id, cx);
        let correcting = self.lines.correcting.as_ref();
        let correcting = correcting.filter(|correcting| correcting.id == id);
        let played = self.played.filter(|played| played.line == Some(id));
        let live = played.filter(|played| played.runs);
        let live = live.map(|_| {
            let wave = wave(named("wave"), theme::ACCENT, cx);
            let heard = div().id(named("heard")).test_support().flex_none();
            heard.child(wave).into_any_element()
        });
        let size = match self.lines.has_hours && !is_named {
            true => 10.,
            false => 11.,
        };
        let ink = match played {
            Some(_) => theme::ACCENT,
            None => theme::QUIET,
        };
        let time = self.render_moment(named("play"), *start_ms, size, ink, Some(id), cx);
        let is_open = correcting.is_some();
        let said = match correcting {
            Some(_) => self.render_correction(window, cx).into_any_element(),
            None => {
                let end = corrected.then(|| {
                    let small = div()
                        .whitespace_nowrap()
                        .typed(SMALL_WORDS)
                        .text_color(theme::QUIET)
                        .child(says::CORRECTED);
                    let at = text.len() - self.lines.room.len() + " ".len();
                    (at, small.into_any_element())
                });
                flow(text.clone(), 0, places.clone(), end).into_any_element()
            }
        };
        let around = (!places.is_empty()).then(|| {
            Button::new(named("around"), says::SHOW_AROUND, AROUND)
                .flex_none()
                .min_h(px(28.))
                .my(px(-4.))
                .mr(px(-6.))
                .ml_auto()
                .px(px(6.))
                .child(says::SHOW_AROUND)
                .on_click(cx.listener(move |this, _, window, cx| this.show_around(id, window, cx)))
                .into_any_element()
        });
        let pen = (self.can_correct() && !is_open).then(|| {
            Button::new(named("pen"), says::CORRECT, Skin::QUIET)
                .tip()
                .track_focus(&focus.pen)
                .flex_none()
                .size(px(28.))
                .mt(px(-3.))
                .mb(px(-3.))
                .mr(px(-4.))
                .ml(px(2.))
                .icon(Icon::Pen, icon::SMALL)
                .on_click(cx.listener(move |this, _, window, cx| this.correct(id, window, cx)))
        });
        let (face, beside) = self.face();
        let content = match is_named {
            true => {
                let face = div()
                    .flex_none()
                    .w(face)
                    .child(avatar(name, FACE))
                    .into_any_element();
                line(face, name.clone(), live, time.ml(px(-1.)), around, said)
            }
            false => div()
                .flex()
                .items_start()
                .typed(Type::new(13., 400., 1.6))
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_none()
                        .items_center()
                        .w(face)
                        .h(WORDS.line_height())
                        .child(time.ml(px(-6.)))
                        .children(live.map(|live| {
                            // Below the time, where it moves nothing.
                            div()
                                .absolute()
                                .top(px(21.))
                                .left_0()
                                .h(px(12.))
                                .flex()
                                .items_center()
                                .child(live)
                        })),
                )
                .child(div().flex_1().min_w_0().child(said)),
        };
        let told = [
            is_named.then(|| name.to_string()),
            Some(words::time(*start_ms)),
            Some(match corrected {
                true => text[..text.len() - self.lines.room.len()].to_owned(),
                false => text.to_string(),
            }),
            corrected.then(|| says::CORRECTED.to_owned()),
        ];
        let told: Vec<_> = told.into_iter().flatten().collect();
        div()
            .id(named("line"))
            .role(Aria::Article)
            .aria_label(told.join("　"))
            .test_support()
            .track_focus(&focus.row)
            .px(BLEEDS)
            .pt(px(if *is_named { 9. } else { 3. }))
            .pb(px(9.))
            .rounded(theme::SMALL_RADIUS)
            // It is there because somebody has looked for it.
            .when(focus.row.is_focused(window), |row| row.bg(theme::TINT))
            // The space beside what was said is there without a pen too.
            .child(content.gap(beside).child(match pen {
                Some(pen) => pen.into_any_element(),
                None => div().into_any_element(),
            }))
            .into_any_element()
    }

    /// The field in place of what was said.
    fn render_correction(&self, _: &Window, cx: &mut Context<Self>) -> Div {
        let Some(correcting) = &self.lines.correcting else {
            return div();
        };
        let now = match &self.text {
            Text::Here(text) => line_of(text, correcting).map(|line| text.lines[line].text.clone()),
            _ => None,
        };
        let late = now
            .filter(|now| *now != correcting.was)
            .map(|now| says::somebody_was_quicker(&now));
        let problem = correcting.problem.as_ref().map(ToString::to_string);
        let problem: String = late.into_iter().chain(problem).collect();
        let problem = (!problem.is_empty()).then(|| SharedString::from(problem));
        correcting
            .field
            .update(cx, |field, cx| field.show_problem(problem, cx));
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                small(Button::new("correction-save", says::CHANGE, PRIMARY))
                    .busy(correcting.busy)
                    .child(says::CHANGE)
                    .on_click(cx.listener(|this, _, window, cx| this.save_line(window, cx))),
            )
            .child(
                small(Button::new(
                    "correction-cancel",
                    words::CANCEL,
                    Skin::NORMAL,
                ))
                .child(words::CANCEL)
                .on_click(cx.listener(|this, _, window, cx| this.close_line(window, cx))),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .my(px(5.))
            .child(correcting.field.clone())
            .child(buttons)
    }

    /// When something was said, and what plays it from there. Only text if there is nothing to play. `of` is the line at
    /// which it stands.
    pub(super) fn render_moment(
        &self,
        id: SharedString,
        ms: u64,
        size: f32,
        ink: Rgba,
        of: Option<LineId>,
        cx: &Context<Self>,
    ) -> Div {
        let time = moment(words::time(ms)).text_size(px(size)).text_color(ink);
        if self.mix().is_none() {
            // As far from its edges as the words of the button.
            return div().flex_none().px(px(6.)).child(time);
        }
        let button = Button::new(id, words::play_from(ms), MOMENT)
            .px(px(6.))
            .py(px(5.))
            .child(time)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.play_from(ms, window, cx);
                // The player that has come may cover it.
                if let Some(row) = of.and_then(|line| this.lines.row_of(line)) {
                    this.lines.heights.bring(row, To::Edge);
                }
            }));
        div()
            .flex()
            .flex_none()
            .my(px(-5.))
            .mr(px(-6.))
            .child(button)
    }
}

/// What the height of the lines depends on.
struct Look {
    /// The picture, and the space beside it.
    face: (Pixels, Pixels),
    has_pens: bool,
}

impl Look {
    /// How high they are, as nearly as it can be told without making them.
    fn expect(&self, rows: &[Row], open: Option<usize>, width: Pixels, cx: &App) -> Vec<Pixels> {
        /// The field for correcting a line of one row, with its hint and its buttons.
        const OPEN: Pixels = px(145.);
        let (face, beside) = self.face;
        let pen = match self.has_pens {
            true => px(26.),
            false => px(0.),
        };
        let width = width - BLEEDS * 2. - face - beside * 2. - pen;
        let text = cx.text_system();
        let mut wrapper = text.line_wrapper(theme::font(WORDS.weight), px(WORDS.size));
        let heights = rows.iter().enumerate().map(|(at, row)| {
            let around = match row.is_named {
                true => px(18.) + NAME.line_height() + BELOW_NAME,
                false => px(12.),
            };
            if open == Some(at) {
                return around + OPEN;
            }
            let text = [LineFragment::text(&row.text)];
            let breaks = wrapper.wrap_line(&text, width, IndentAdjustment::NoIndent);
            around + WORDS.line_height() * (breaks.count() + 1) as f32
        });
        heights.collect()
    }
}

/// Behind a line that somebody has corrected.
const SMALL_WORDS: Type = Type::new(11., 400., 1.6);

const PRIMARY: Skin = Skin {
    words: Type::new(13., 650., 1.4),
    ..Skin::PRIMARY
};

const AROUND: Skin = Skin {
    ink: theme::ACCENT,
    ink_hover: theme::ACCENT,
    words: Type::new(12., 550., 1.4),
    ..Skin::BARE
};

const MOMENT: Skin = Skin {
    radius: px(7.),
    words: Type::new(11., 400., 1.6),
    ..Skin::BARE
};
