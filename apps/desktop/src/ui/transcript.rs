//! What was said in a recording, and the summary of it. It stands inside `Files`, in place of the list.

mod ask;
mod flow;
pub mod line;
mod lines;
mod playing;
mod questions;
mod refused;
mod rows;
mod stuck;
mod summary;

pub use ask::{Ask, AskEvent};
pub use questions::{Asking, Loss, loss_by_stopping, stop_question};
pub use refused::{Refusal, Wanted, why_refused};

use clowdermeet_protocol::{
    ErrorCode, Making, MakingState, RecordingSummary, RecordingTexts, Role, TextFailure, TextOrder,
    TextServices, Transcript, TranscriptState, UnixMillis,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, EventEmitter, FocusHandle, Role as Aria,
    ScrollHandle, SharedString, Subscription, Task, TestSupportExt as _, Window, div, px,
};

use super::button::{Button, Skin};
use super::choice::helper;
use super::dates::{date_and_time, utc_offset};
use super::dialog::Opened;
use super::files::Place;
use super::icon::{self, Icon};
use super::page::{problem, sentences};
use super::parts::{Tone, notice_with};
use super::popup::{Choice, menu};
use super::shared::Shared;
use super::space::Space;
use super::text::spaced;
use super::theme::{self, Type, Typed as _};
use super::words::records::{NOT_SAVED, length};
use super::words::transcript::{
    self as words, Kind, WayOn, again, again_text, holes_text, parts, reason_text, way_on,
};
use crate::api::Failure;
use crate::backend::{Backend, Reply, TextsOf};
use crate::saving::Saving;
use lines::Lines;
use playing::{Open, Played};
use questions::{About, Asked};
use stuck::Stuck;

/// One of them, open. `Files` goes on asking for the list, and hands over what that says with `take`.
pub struct Reading {
    of: TextsOf,
    place: Place,
    role: Role,
    /// Of whatever scrolls around it.
    scroll: ScrollHandle,
    shared: Shared,
    /// What the list says about this one. None until it has come.
    recording: Option<RecordingSummary>,
    services: Option<TextServices>,
    text: Text,
    /// The version that is on its way, if one is. Not any more once something was changed here: the answer to an earlier
    /// question would bring back what was changed.
    loading: Option<(String, Task<()>)>,
    pressed: Option<Pressed>,
    over: Option<Over>,
    /// The dialog that had the keyboard is gone, and nobody has closed it.
    takes_keyboard: bool,
    lines: Lines,
    open: Option<Open>,
    not_played: bool,
    played: Option<Played>,
    stuck: Stuck,
    /// Around all of it. The keyboard comes here if whatever had it goes away.
    focus: FocusHandle,
    /// Of the button for the menu, which is where a dialog out of that came from.
    more: FocusHandle,
    /// Of the button that makes, stops or tries again while there is no text. They take each other's place, so the
    /// keyboard stays where it is.
    first: FocusHandle,
    _subscriptions: [Subscription; 2],
}

/// What was said, as far as it is here.
enum Text {
    Loading,
    Failed,
    Here(Box<Transcript>),
}

/// What was pressed last.
struct Pressed {
    about: Kind,
    /// Why it did not work. None while it is on its way, and then until the list knows what it did.
    problem: Option<SharedString>,
}

/// The dialog that is open over the page or the call.
enum Over {
    Make {
        dialog: Entity<Ask>,
        _closed: Subscription,
    },
    Question(Asked),
}

pub enum ReadingEvent {
    /// To the list, also after the transcript was deleted.
    Back,
    /// Something was begun, stopped or deleted here, or refused, and the list does not know it yet. Ask for it at once.
    Changed,
}

impl EventEmitter<ReadingEvent> for Reading {}

impl Reading {
    pub fn new(
        of: TextsOf,
        place: Place,
        role: Role,
        scroll: ScrollHandle,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let subscriptions = [
            cx.observe(&shared.savings, |_, _, cx| cx.notify()),
            cx.on_focus_lost(window, |this, window, cx| {
                // Everywhere else somebody else knows where it goes.
                let around = window.focus_lost_restore_target(cx);
                if around.is_some_and(|around| this.focus.contains(&around, window)) {
                    this.focus.focus(window, cx);
                }
            }),
        ];
        Self {
            of,
            place,
            role,
            scroll,
            shared,
            recording: None,
            services: None,
            text: Text::Loading,
            loading: None,
            pressed: None,
            over: None,
            takes_keyboard: false,
            lines: Lines::new(window, cx),
            open: None,
            not_played: false,
            played: None,
            stuck: Stuck::default(),
            focus,
            more: cx.focus_handle(),
            first: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn of(&self) -> &TextsOf {
        &self.of
    }

    /// During a call it can change. It decides what is offered.
    pub fn set_role(&mut self, role: Role, cx: &mut Context<Self>) {
        if self.role != role {
            self.role = role;
            self.close_what_is_over();
            cx.notify();
        }
    }

    /// Of each answer of the list, also if nothing has changed: a transcript that did not come is asked for again then.
    pub fn take(
        &mut self,
        recording: &RecordingSummary,
        services: Option<&TextServices>,
        cx: &mut Context<Self>,
    ) {
        let before = self.recording.replace(recording.clone());
        self.services = services.cloned();
        // The buttons wait for this. Why something did not work is of interest until it is made after all.
        let is_same = before.is_some_and(|before| stage(&before.texts) == stage(&recording.texts));
        self.pressed = self
            .pressed
            .take()
            .filter(|pressed| is_same && pressed.problem.is_some());
        self.close_what_is_over();
        if self.mix().is_none() {
            self.close_player();
        }
        let version = &recording.texts.version;
        if version.is_empty() {
            self.loading = None;
            self.show(Text::Loading, cx);
        } else if !self.is_here(version) && !self.is_coming(version) {
            self.load(version.clone(), cx);
        }
        cx.notify();
    }

    fn is_here(&self, version: &str) -> bool {
        matches!(&self.text, Text::Here(text) if text.recording.texts.version == version)
    }

    fn is_coming(&self, version: &str) -> bool {
        let coming = self.loading.as_ref();
        coming.is_some_and(|(coming, _)| coming == version)
    }

    /// What is here stays until the new one has come.
    fn load(&mut self, version: String, cx: &mut Context<Self>) {
        let answer = self.shared.backend.transcript(self.of.clone());
        let task = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                // This task.
                if let Some((_, task)) = this.loading.take() {
                    task.detach();
                }
                match answer {
                    Ok(text) => this.show(Text::Here(Box::new(text)), cx),
                    Err(failure) => {
                        this.hear(&failure, cx);
                        if failure == Failure::Refused(ErrorCode::Forbidden) {
                            // The list knows what that means for this person.
                            cx.emit(ReadingEvent::Changed);
                        }
                        if !matches!(this.text, Text::Here(_)) {
                            this.show(Text::Failed, cx);
                        }
                    }
                }
                cx.notify();
            });
        });
        self.loading = Some((version, task));
    }

    fn load_again(&mut self, cx: &mut Context<Self>) {
        self.show(Text::Loading, cx);
        if let Some(recording) = &self.recording {
            self.load(recording.texts.version.clone(), cx);
        }
        cx.notify();
    }

    fn show(&mut self, text: Text, cx: &App) {
        self.text = text;
        self.show_lines();
        self.follow_player(cx);
    }

    fn hear(&self, failure: &Failure, cx: &mut Context<Self>) {
        let login = &self.shared.login;
        login.update(cx, |login, cx| login.heard(failure, cx));
    }

    /// Whether this person may have it made, corrected and deleted.
    fn controls(&self) -> bool {
        self.role.can_control_recording()
    }

    /// Whether a whole new one comes, with which everything that is done to this one goes.
    fn is_replaced(&self) -> bool {
        let texts = self.recording.as_ref().map(|recording| &recording.texts);
        texts.is_some_and(|texts| loss_by_stopping(texts) == Some(Loss::Again))
    }

    /// Whether the last thing that was pressed about it is on its way.
    fn is_busy(&self, about: Kind) -> bool {
        let pressed = self.pressed.as_ref();
        pressed.is_some_and(|pressed| pressed.about == about && pressed.problem.is_none())
    }

    fn problem_of(&self, about: Kind) -> Option<SharedString> {
        let pressed = self.pressed.as_ref()?;
        pressed.problem.clone().filter(|_| pressed.about == about)
    }

    fn why(&self, about: Kind, reason: TextFailure, again_at: Option<UnixMillis>) -> String {
        let now = UnixMillis::from((self.shared.outside.now)());
        let again = again_text(again_at, now);
        let texts = self.recording.as_ref().map(|recording| &recording.texts);
        let by_host = texts.is_some_and(|texts| about.is_by_host(texts));
        let services = self.services.as_ref();
        reason_text(about, reason, services, by_host, again.as_deref())
    }

    /// For a button that asks nothing first. `wanted` is what it has made, and by which services as far as this person
    /// knows.
    fn run<T: 'static>(
        &mut self,
        about: Kind,
        wanted: Option<(Wanted, TextServices)>,
        ask: impl FnOnce(&dyn Backend, TextsOf) -> Reply<T>,
        cx: &mut Context<Self>,
    ) {
        let pressed = self.pressed.as_ref();
        if pressed.is_some_and(|pressed| pressed.problem.is_none()) {
            return;
        }
        self.pressed = Some(Pressed {
            about,
            problem: None,
        });
        let answer = ask(&*self.shared.backend, self.of.clone());
        cx.spawn(async move |this, cx| {
            let refusal = match answer.await {
                Ok(_) => None,
                Err(failure) => explain(&this, failure, wanted, cx).await,
            };
            let _ = this.update(cx, |this, cx| {
                match refusal {
                    // Where the button was, there is something else in a moment.
                    Some(Refusal { text, is_begun, .. }) if is_begun => {
                        let toast = &this.shared.toast;
                        toast.update(cx, |toast, cx| toast.say(text, cx));
                    }
                    Some(Refusal { text, .. }) => {
                        this.pressed = Some(Pressed {
                            about,
                            problem: Some(text.into()),
                        });
                    }
                    None => {}
                }
                cx.emit(ReadingEvent::Changed);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Goes on with what has failed, or with what is missing.
    fn retry(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = self.services.clone() else {
            return;
        };
        let order = TextOrder {
            shown: shown.clone(),
        };
        let wanted = Some((Wanted::Again, shown));
        let ask = |backend: &dyn Backend, of| backend.retry_transcript(of, order);
        self.run(Kind::Transcript, wanted, ask, cx);
    }

    /// Ends what is being made, or takes away what has failed. Asks first where something is lost.
    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let texts = self.recording.as_ref().map(|recording| &recording.texts);
        if texts.is_some_and(|texts| loss_by_stopping(texts).is_some()) {
            return self.ask(About::Stop, None, window, cx);
        }
        let stop = |backend: &dyn Backend, of| backend.stop_transcript(of);
        self.run(Kind::Transcript, None, stop, cx);
    }

    /// The first one, or once more after one has failed. What goes where stands beside the button.
    fn make_summary(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = self.services.clone() else {
            return;
        };
        let order = TextOrder {
            shown: shown.clone(),
        };
        let wanted = Some((Wanted::Summary, shown));
        let ask = |backend: &dyn Backend, of| backend.make_summary(of, order);
        self.run(Kind::Summary, wanted, ask, cx);
    }

    /// Ends the one that is being made, or takes away that one has failed.
    fn stop_summary(&mut self, cx: &mut Context<Self>) {
        let stop = |backend: &dyn Backend, of| backend.stop_summary(of);
        self.run(Kind::Summary, None, stop, cx);
    }

    /// Opens the dialog, for the first one or for one in place of another. `opener` gets the keyboard back if it is not
    /// what has it now.
    fn ask_to_make(
        &mut self,
        opener: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(recording), Some(services)) = (self.recording.clone(), self.services.clone())
        else {
            return;
        };
        let opened = opened(opener.as_ref(), window, cx);
        let (of, shared) = (self.of.clone(), self.shared.clone());
        let dialog = cx.new(|cx| Ask::new(of, &recording, services, shared, opened, window, cx));
        let closed = cx.subscribe(&dialog, |this, _, event, cx| {
            let AskEvent::Closed { begun } = event;
            this.over = None;
            if *begun {
                this.pressed = Some(Pressed {
                    about: Kind::Transcript,
                    problem: None,
                });
                cx.emit(ReadingEvent::Changed);
            }
            cx.notify();
        });
        self.over = Some(Over::Make {
            dialog,
            _closed: closed,
        });
        cx.notify();
    }

    /// The one thing that Escape does here before anything else, such as closing the field of a line that somebody corrects.
    /// False if there is nothing for it to do. `Files` calls this only while no dialog and no menu is open.
    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.escape_lines(window, cx)
    }

    /// Whether the keyboard is in a field, so that a letter is no shortcut of the call.
    pub fn types(&self, window: &Window, cx: &App) -> bool {
        self.lines.types(window, cx)
    }

    /// Whether `render_over` has something. The shortcuts of the call do nothing meanwhile.
    pub fn has_dialog(&self) -> bool {
        self.over.is_some()
    }

    /// The dialog that is open. The page or the call draws it over everything else.
    pub fn render_over(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match self.over.as_ref()? {
            Over::Make { dialog, .. } => Some(dialog.clone().into_any_element()),
            Over::Question(asked) => self.render_question(asked, window, cx),
        }
    }

    /// One about the transcript or its summary, which waits until the list knows what the last one did.
    fn button(
        &self,
        id: &'static str,
        word: &'static str,
        about: Kind,
        press: Press,
        cx: &Context<Self>,
    ) -> Button {
        small(Button::new(id, word, Skin::NORMAL))
            .busy(self.is_busy(about))
            .child(word)
            .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
    }

    /// Which recording it is, and what can be done with all of it.
    fn render_head(
        &self,
        recording: &RecordingSummary,
        space: Space,
        cx: &mut Context<Self>,
    ) -> Div {
        let when = date_and_time(recording.started_at);
        let length = length(recorded(recording));
        let has_lines = match (recording.texts.transcript, &self.text) {
            (TranscriptState::Complete { .. }, Text::Here(text)) => !text.lines.is_empty(),
            (TranscriptState::Complete { lines, .. }, _) => lines > 0,
            _ => false,
        };
        let is_there = matches!(recording.texts.transcript, TranscriptState::Complete { .. });
        let more = (self.controls() && is_there).then(|| self.render_more(recording, space, cx));
        // In the panel nothing is above it but the heading.
        let above = match self.place {
            Place::Panel => 0.,
            _ => 18.,
        };
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(10.))
            .pt(px(above))
            .pb(px(14.))
            .typed(Type::new(14., 600., 1.6))
            .child(
                div()
                    .id("transcript-when")
                    .role(Aria::Label)
                    .aria_label(format!("{when} ・ {length}"))
                    .test_support()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .min_w_0()
                    .pt(px(8.))
                    .child(format!("{when} "))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(12.))
                            .text_color(theme::QUIET)
                            .child(format!("・ {length}")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .children(has_lines.then(|| self.render_save(recording, cx)))
                    .children(more),
            )
    }

    fn render_save(&self, recording: &RecordingSummary, cx: &mut Context<Self>) -> Button {
        let saving = self.shared.savings.read(cx).of_texts(&recording.id);
        let is_saving = matches!(saving, Some(Saving::Writing(_)));
        let word = match is_saving {
            true => words::SAVING,
            false => words::SAVE,
        };
        let started_at = recording.started_at;
        small(Button::new(
            "save-transcript",
            words::SAVE_TRANSCRIPT,
            Skin::NORMAL,
        ))
        .icon(Icon::Download, icon::SMALL)
        .busy(is_saving)
        .child(word)
        .on_click(cx.listener(move |this, _, window, cx| {
            let of = this.of.clone();
            let savings = this.shared.savings.clone();
            savings.update(cx, |savings, cx| {
                savings.save_texts(of, utc_offset(started_at), window, cx);
            });
        }))
    }

    fn render_more(
        &self,
        recording: &RecordingSummary,
        space: Space,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let choice = |id: &'static str, word: &'static str, choose: Press| {
            let this = cx.entity();
            Choice::new(id, None, word, move |window, cx| {
                this.update(cx, |this, cx| choose(this, window, cx));
            })
        };
        let can_make = self.services.is_some() && !is_being_made(&recording.texts);
        let make = can_make.then(|| {
            choice(
                "transcript-make-again",
                words::MAKE_TRANSCRIPT_AGAIN,
                |this, window, cx| this.ask_to_make(Some(this.more.clone()), window, cx),
            )
        });
        let delete = choice("transcript-delete", words::DELETE, |this, window, cx| {
            this.ask(About::Delete, Some(this.more.clone()), window, cx);
        });
        let more = Button::new("transcript-more", words::MORE, Skin::QUIET)
            .tip()
            .size(px(36.))
            .icon(Icon::More, icon::NORMAL)
            .track_focus(&self.more);
        let choices = make.into_iter().chain([delete]).collect();
        menu("transcript-menu", more, false, None, choices, space)
    }

    /// What there is to read, or why there is nothing.
    fn render_state(
        &mut self,
        texts: &RecordingTexts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let controls = self.controls();
        let services = self.services.as_ref();
        let about = Kind::Transcript;
        let first = |id, word, press| {
            let button = self.button(id, word, about, press, cx);
            button.track_focus(&self.first)
        };
        let make = || first("transcript-make", words::MAKE_TRANSCRIPT, MAKE);
        let stop = || first("transcript-stop", words::STOP, Self::stop);
        let nothing = Empty {
            icon: Icon::Note,
            text: SharedString::default(),
            role: Aria::Status,
            goes_on: false,
            buttons: Vec::new(),
            problem: self.problem_of(about),
        };
        let empty = match texts.transcript {
            TranscriptState::None => Empty {
                text: words::NONE.into(),
                buttons: services
                    .filter(|_| controls)
                    .map(|_| make())
                    .into_iter()
                    .collect(),
                ..nothing
            },
            TranscriptState::Waiting => Empty {
                text: words::WAITING.into(),
                goes_on: true,
                buttons: controls.then(stop).into_iter().collect(),
                ..nothing
            },
            TranscriptState::Working { percent } => Empty {
                text: words::working(percent).into(),
                // Nobody wants to hear each per cent of it.
                role: Aria::Label,
                goes_on: true,
                buttons: controls.then(stop).into_iter().collect(),
                ..nothing
            },
            TranscriptState::Failed { reason, again_at } => {
                let way = way_on(reason).filter(|_| services.is_some());
                let way = way.map(|way| match way {
                    WayOn::Again => first("transcript-retry", words::TRY_AGAIN, RETRY),
                    WayOn::Anew => make(),
                });
                let delete = self.button(
                    "transcript-delete",
                    words::DELETE,
                    about,
                    |this, window, cx| this.ask(About::Delete, None, window, cx),
                    cx,
                );
                let buttons = way.into_iter().chain([delete]);
                Empty {
                    icon: Icon::Info,
                    text: self.why(about, reason, again_at).into(),
                    role: Aria::Alert,
                    buttons: buttons.filter(|_| controls).collect(),
                    ..nothing
                }
            }
            TranscriptState::Complete {
                making, may_fill, ..
            } => match &self.text {
                Text::Loading => Empty {
                    text: words::LOADING.into(),
                    problem: None,
                    ..nothing
                },
                Text::Failed => Empty {
                    icon: Icon::Info,
                    text: words::FAILED.into(),
                    role: Aria::Alert,
                    buttons: vec![
                        small(Button::new(
                            "transcript-reload",
                            words::RELOAD,
                            Skin::NORMAL,
                        ))
                        .child(words::RELOAD)
                        .on_click(cx.listener(|this, _, _, cx| this.load_again(cx))),
                    ],
                    problem: None,
                    ..nothing
                },
                Text::Here(_) => return self.render_written(texts, making, may_fill, window, cx),
            },
        };
        vec![empty.render()]
    }

    fn render_written(
        &mut self,
        texts: &RecordingTexts,
        making: Option<Making>,
        may_fill: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let Text::Here(text) = &self.text else {
            return Vec::new();
        };
        let controls = self.controls();
        let has_lines = !text.lines.is_empty();
        let holes = holes_text(&text.holes, &text.speakers);
        let about = Kind::Transcript;
        let retry = || self.button("transcript-retry", words::TRY_AGAIN, about, RETRY, cx);

        let beside = making.filter(|_| controls);
        let beside = beside.map(|making| self.render_beside(making, cx));
        let problem = self.problem_of(about);
        let problem = problem.map(|text| div().child(problem_here(text)));
        let nothing = (!has_lines && holes.is_none()).then(|| {
            let silent = Empty {
                icon: Icon::Note,
                text: words::NOBODY_SPOKE.into(),
                role: Aria::Status,
                goes_on: false,
                buttons: Vec::new(),
                problem: None,
            };
            silent.render()
        });
        let is_said = has_lines || holes.is_some();
        let holes = holes.map(|text| {
            let retry = (controls && may_fill && making.is_none()).then(retry);
            let retry = retry.into_iter().collect();
            offer("transcript-holes", text, Tone::Calm, retry).mt(px(12.))
        });
        let summary = has_lines
            .then(|| self.render_summary(texts, window, cx))
            .flatten();
        let said = is_said.then(|| {
            let title = Type::new(14., 700., 1.4);
            let title = div()
                .id("lines-title")
                .role(Aria::Heading)
                .aria_level(self.level())
                .aria_label(words::lines::LINES)
                .test_support()
                .typed(title)
                .child(spaced(
                    words::lines::LINES,
                    px(title.size * theme::HEADING_SPACING),
                ));
            div()
                .pt(px(20.))
                .border_t_1()
                .border_color(theme::LINE)
                .child(title)
                .children(holes)
                .children(has_lines.then(|| self.render_lines(window, cx)))
        });
        [beside, problem, summary, nothing, said]
            .into_iter()
            .flatten()
            .collect()
    }

    /// What is being made beside the transcript that is there, or has failed.
    fn render_beside(&self, Making { whole, state }: Making, cx: &Context<Self>) -> Div {
        let id = "transcript-beside";
        let about = Kind::Transcript;
        let (tone, text, buttons) = match state {
            MakingState::Failed { reason, again_at } => {
                let (failed, keep) = match whole {
                    true => (again::FAILED, again::KEEP_OLD),
                    false => (parts::FAILED, parts::CLOSE),
                };
                // For a whole new one there is the menu.
                let retry = self.services.is_some() && way_on(reason) == Some(WayOn::Again);
                let retry = retry
                    .then(|| self.button("transcript-retry", words::TRY_AGAIN, about, RETRY, cx));
                let keep = self.button("transcript-keep", keep, about, Self::stop, cx);
                let why = self.why(about, reason, again_at);
                let buttons = retry.into_iter().chain([keep]).collect();
                (Tone::Problem, format!("{failed}{why}"), buttons)
            }
            MakingState::Waiting | MakingState::Working { .. } => {
                let text = match (whole, state) {
                    (true, MakingState::Working { percent }) => again::working(percent),
                    (true, _) => again::WAITING.to_owned(),
                    (false, MakingState::Working { percent }) => parts::working(percent),
                    (false, _) => parts::WAITING.to_owned(),
                };
                let keeps = if whole { again::OLD_STAYS } else { "" };
                let stop = self.button("transcript-stop", words::STOP, about, Self::stop, cx);
                (Tone::Calm, format!("{text}{keeps}"), vec![stop])
            }
        };
        offer(id, text, tone, buttons)
    }

    /// Of the headings in it, for screen readers.
    fn level(&self) -> usize {
        match self.place {
            Place::Panel => 3,
            _ => 2,
        }
    }

    /// Only in the panel, which has the heading of the list. A page has these two itself.
    fn render_title(&self, cx: &mut Context<Self>) -> Div {
        let back = small(Button::new(
            "transcript-back",
            words::BACK_TO_LIST,
            Skin::NORMAL,
        ))
        .icon(Icon::Left, icon::SMALL)
        .child(words::BACK_TO_LIST)
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ReadingEvent::Back)));
        let words = Type::new(17., 700., 1.4);
        let title = div()
            .id("transcript-title")
            .role(Aria::Heading)
            .aria_level(2)
            .aria_label(words::TRANSCRIPT)
            .test_support()
            .mt(px(14.))
            .typed(words)
            .child(spaced(
                words::TRANSCRIPT,
                px(words.size * theme::HEADING_SPACING),
            ));
        div().child(div().flex().child(back)).child(title)
    }
}

impl Render for Reading {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.takes_keyboard) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        let space = Space::of(window, cx);
        let all = div()
            .id("transcript")
            .role(Aria::Region)
            .aria_label(words::TRANSCRIPT)
            .test_support()
            .track_focus(&self.focus)
            .relative()
            .min_w_0()
            .tab_group()
            .when(self.place == Place::Panel, |all| {
                all.child(self.render_title(cx))
            });
        let Some(recording) = self.recording.clone() else {
            let loading = Empty {
                icon: Icon::Note,
                text: words::LOADING.into(),
                role: Aria::Status,
                goes_on: false,
                buttons: Vec::new(),
                problem: None,
            };
            return all.child(loading.render());
        };
        let is_there = matches!(recording.texts.transcript, TranscriptState::Complete { .. });
        let is_by_ai = match &self.text {
            Text::Here(text) => is_there && (!text.lines.is_empty() || text.summary.is_some()),
            _ => false,
        };
        let saving = self.shared.savings.read(cx).of_texts(&recording.id);
        let head = div()
            .child(self.render_head(&recording, space, cx))
            .when(saving == Some(Saving::Failed), |head| {
                head.child(problem("transcript-not-saved", NOT_SAVED).into_any_element())
                    .pb(px(14.))
            })
            .children(is_by_ai.then(|| {
                let words = helper(words::ABOUT_AI);
                heard(words, "about-ai", Aria::Label, words::ABOUT_AI)
            }));
        let room = self.render_player_room();
        let state = self.render_state(&recording.texts, window, cx);
        let player = self.render_player();
        // Tab goes through the player first, which is laid out last so that it is above the lines.
        all.child(head)
            .children(room)
            .child(
                div()
                    .tab_group()
                    .tab_index(2)
                    .tab_stop(false)
                    .children(state.into_iter().map(|part| part.mt(BETWEEN))),
            )
            .children(player)
    }
}

type Press = fn(&mut Reading, &mut Window, &mut Context<Reading>);

const MAKE: Press = |this, window, cx| this.ask_to_make(None, window, cx);
const RETRY: Press = |this, _, cx| this.retry(cx);

/// Between two parts of it.
const BETWEEN: gpui_kit::Pixels = px(18.);

/// How far it is, without how much of it is done.
fn stage(texts: &RecordingTexts) -> impl PartialEq + use<> {
    use std::mem::discriminant;

    let making = match texts.transcript {
        TranscriptState::Complete { making, .. } => {
            making.map(|making| (making.whole, discriminant(&making.state)))
        }
        _ => None,
    };
    let transcript = discriminant(&texts.transcript);
    (transcript, making, discriminant(&texts.summary))
}

/// Whether a transcript is on its way, whatever is there already.
fn is_being_made(texts: &RecordingTexts) -> bool {
    match texts.transcript {
        TranscriptState::Waiting | TranscriptState::Working { .. } => true,
        TranscriptState::Complete { making, .. } => {
            making.is_some_and(|making| !matches!(making.state, MakingState::Failed { .. }))
        }
        TranscriptState::None | TranscriptState::Failed { .. } => false,
    }
}

fn recorded(recording: &RecordingSummary) -> std::time::Duration {
    let (began, ended) = (recording.started_at.0, recording.ended_at.0);
    std::time::Duration::from_millis(ended.saturating_sub(began))
}

/// Why something was not done. Only for what is made the server is asked what has changed.
async fn explain(
    reading: &gpui_kit::WeakEntity<Reading>,
    failure: Failure,
    wanted: Option<(Wanted, TextServices)>,
    cx: &mut gpui_kit::AsyncApp,
) -> Option<Refusal> {
    let heard = reading.update(cx, |this, cx| {
        this.hear(&failure, cx);
        (this.shared.backend.clone(), this.of.clone())
    });
    let (backend, of) = heard.ok()?;
    Some(match wanted {
        Some((wanted, shown)) => why_refused(failure, &shown, wanted, backend, of).await,
        None => Refusal::of(&failure),
    })
}

/// The keyboard goes back to `opener`, or to what has it now.
fn opened(opener: Option<&FocusHandle>, window: &mut Window, cx: &mut App) -> Opened {
    let opened = Opened::new(window, cx);
    match opener {
        Some(opener) => opened.back_to(opener),
        None => opened,
    }
}

/// As high as the buttons beside a heading.
fn small(button: Button) -> Button {
    button.min_h(px(38.)).px(px(15.))
}

fn problem_here(text: SharedString) -> impl IntoElement {
    problem("transcript-problem", text)
}

/// Words with a role. Without one a screen reader would leave them out.
fn heard(
    words: Div,
    id: impl Into<ElementId>,
    role: Aria,
    text: impl Into<SharedString>,
) -> impl ParentElement + Styled + IntoElement {
    words.id(id).role(role).aria_label(text).test_support()
}

/// A notice with something to press below its words. Only the words are read out by themselves.
fn offer(id: &'static str, text: impl Into<SharedString>, tone: Tone, buttons: Vec<Button>) -> Div {
    let text = text.into();
    let role = match tone {
        Tone::Problem => Aria::Alert,
        Tone::Calm => Aria::Label,
    };
    let buttons = (!buttons.is_empty()).then(|| {
        let buttons = buttons.into_iter();
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .mt(px(9.))
            .mb(px(3.))
            .children(buttons.map(|button| button.min_h(px(32.)).text_size(px(12.))))
    });
    let words = heard(div().child(text.clone()), id, role, text);
    notice_with(div().child(words).children(buttons), tone)
}

/// In place of the lines.
struct Empty {
    icon: Icon,
    text: SharedString,
    role: Aria,
    /// Something is being made, and nobody has to wait here for it.
    goes_on: bool,
    buttons: Vec<Button>,
    /// What did not work about it.
    problem: Option<SharedString>,
}

impl Empty {
    fn render(self) -> Div {
        let words = div().text_center().child(sentences(&self.text));
        let text = heard(words, "transcript-state", self.role, self.text);
        let goes_on = self.goes_on.then(|| {
            let words = helper(words::GOES_ON).text_center();
            heard(words, "transcript-goes-on", Aria::Label, words::GOES_ON)
        });
        let buttons = (!self.buttons.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(10.))
                .children(self.buttons)
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .py(px(44.))
            .typed(Type::new(13., 400., 1.6))
            .text_color(theme::QUIET)
            .child(self.icon.view(px(34.), theme::QUIET))
            .child(text)
            .children(goes_on)
            .children(buttons)
            .children(self.problem.map(problem_here))
    }
}
