//! The dialog before a transcript is made: what goes where, names and special words, and whether a summary follows. It
//! opens from the list of the recordings and from the transcript.

use clowdermeet_protocol::{
    MAX_TERM_LENGTH, MAX_TERMS, MakeTranscriptRequest, RecordingSummary, RecordingTexts,
    TextServices, TranscriptState,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, Role as Aria, SharedString, Subscription, Window, div,
    px,
};

use super::heard;
use super::refused::{Refusal, Wanted, why_refused};
use crate::api::Failure;
use crate::backend::TextsOf;
use crate::ui::button::{Button, Skin};
use crate::ui::choice::{Tick, helper};
use crate::ui::dialog::{Opened, Sheet, problem_in, said, wide};
use crate::ui::field::LinesField;
use crate::ui::page::hint;
use crate::ui::shared::Shared;
use crate::ui::words::transcript::{self as words, ask};

/// Twice as many letters as the server takes, with an end of each line. Whoever has a few terms too many still has all of
/// them there and reads so, and somebody who pastes a whole book does not wait for it.
const MOST_LETTERS: usize = 2 * MAX_TERMS * (MAX_TERM_LENGTH + 1);

pub struct Ask {
    of: TextsOf,
    shared: Shared,
    /// What it names. That changes only together with a word about it. The list may know of other services earlier.
    services: TextServices,
    texts: RecordingTexts,
    /// One was there when this was opened, also one that has failed.
    was_there: bool,
    /// One can be read, and this one would take its place.
    replaces: bool,
    terms: Entity<LinesField>,
    /// Whether it is known what the meeting has kept. It would lose that otherwise.
    knows_terms: bool,
    /// Nobody is told that something is wrong with them before that.
    has_tried: bool,
    summary: bool,
    /// On its way.
    busy: bool,
    problem: Option<SharedString>,
    /// By somebody else.
    is_begun: bool,
    opened: Option<Opened>,
    _terms: Subscription,
}

pub enum AskEvent {
    /// `begun` if a transcript is being made now, by this person or by somebody else.
    Closed { begun: bool },
}

impl EventEmitter<AskEvent> for Ask {}

impl Ask {
    /// `services` are those that the dialog names, and that the server compares with its own.
    pub fn new(
        of: TextsOf,
        recording: &RecordingSummary,
        services: TextServices,
        shared: Shared,
        opened: Opened,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (name, hint) = (ask::TERMS, ask::TERMS_HINT);
        let terms = LinesField::new("terms", name, hint, MOST_LETTERS, "", window, cx);
        terms.update(cx, |terms, cx| terms.lock(true, cx));
        let typed = cx.subscribe(&terms, |this, _, _, cx| {
            this.check(cx);
        });
        let status = recording.texts.transcript;
        let mut this = Self {
            of,
            shared,
            services,
            texts: recording.texts.clone(),
            was_there: status != TranscriptState::None,
            replaces: matches!(status, TranscriptState::Complete { .. }),
            terms,
            knows_terms: false,
            has_tried: false,
            summary: true,
            busy: false,
            problem: None,
            is_begun: false,
            opened: Some(opened),
            _terms: typed,
        };
        this.load_terms(window, cx);
        this
    }

    /// Those that the meeting has kept from the last time.
    fn load_terms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        self.problem = None;
        let answer = self.shared.backend.transcript(self.of.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Ok(now) => {
                        this.knows_terms = true;
                        this.terms.update(cx, |terms, cx| {
                            terms.set_text(&now.terms.join("\n"), window, cx);
                            terms.lock(false, cx);
                        });
                    }
                    Err(failure) => {
                        this.hear(&failure, cx);
                        this.problem = Some(failure.to_string().into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn hear(&self, failure: &Failure, cx: &mut Context<Self>) {
        let login = &self.shared.login;
        login.update(cx, |login, cx| login.heard(failure, cx));
    }

    /// Says what is wrong with the terms, once somebody has tried. Returns them if nothing is.
    fn check(&mut self, cx: &mut Context<Self>) -> Option<Vec<String>> {
        let terms = words::terms_in(&self.terms.read(cx).text(cx));
        let problem = match &terms {
            Err(problem) if self.has_tried => Some(SharedString::from(problem.clone())),
            _ => None,
        };
        self.terms
            .update(cx, |field, cx| field.show_problem(problem, cx));
        terms.ok()
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.is_begun {
            return;
        }
        if !self.knows_terms {
            return self.load_terms(window, cx);
        }
        self.has_tried = true;
        let Some(terms) = self.check(cx) else {
            let terms = self.terms.clone();
            return terms.update(cx, |terms, cx| terms.focus(window, cx));
        };
        self.busy = true;
        self.problem = None;
        let (backend, of) = (self.shared.backend.clone(), self.of.clone());
        let shown = self.services.clone();
        let request = MakeTranscriptRequest {
            terms,
            summary: self.summary && shown.summary.is_some(),
            replace: self.was_there,
            shown: shown.clone(),
        };
        let wanted = match self.was_there {
            true => Wanted::Again,
            false => Wanted::First,
        };
        let answer = backend.make_transcript(of.clone(), request);
        // It goes on if somebody closes the dialog.
        cx.spawn_in(window, async move |this, cx| {
            let Err(failure) = answer.await else {
                let _ = this.update_in(cx, |this, window, cx| this.end(true, window, cx));
                return;
            };
            let _ = this.update(cx, |this, cx| this.hear(&failure, cx));
            let refusal = why_refused(failure, &shown, wanted, backend, of).await;
            let _ = this.update(cx, |this, cx| this.refuse(refusal, cx));
        })
        .detach();
        cx.notify();
    }

    fn refuse(&mut self, refusal: Refusal, cx: &mut Context<Self>) {
        let Refusal {
            text,
            now,
            is_begun,
        } = refusal;
        self.busy = false;
        self.problem = Some(text.into());
        self.is_begun = is_begun;
        if let Some(now) = now
            && let Some(services) = now.text_services
        {
            self.services = services;
            self.texts = now.recording.texts;
        }
        cx.notify();
    }

    fn end(&mut self, begun: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opened) = self.opened.take() {
            opened.close(window, cx);
            cx.emit(AskEvent::Closed { begun });
            cx.notify();
        }
    }

    fn render_content(&self, cx: &mut Context<Self>) -> Div {
        let services = &self.services;
        let untold = words::speech_untold(&self.texts, services);
        let about = format!("{}{}", ask::ABOUT, words::speech_use(services));
        let about = said()
            .child(heard(
                div().child(about.clone()),
                "ask-about",
                Aria::Label,
                about,
            ))
            .children(untold.map(|text| hint("ask-untold", text)))
            .when(self.replaces, |said| {
                said.child(hint("ask-replaces", ask::REPLACES))
            });
        let summary = words::summary_use(services).map(|sends| {
            let this = cx.weak_entity();
            let tick = Tick::new(
                "also-summary",
                ask::ALSO_SUMMARY,
                self.summary,
                move |on, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.summary = on;
                        cx.notify();
                    });
                },
            );
            // The other sentence says as much already.
            let also = words::lines_untold(&self.texts, services)
                .filter(|_| self.summary && untold.is_none());
            div()
                .child(tick)
                .child(heard(
                    helper(sends.clone()),
                    "ask-lines",
                    Aria::Label,
                    sends,
                ))
                .children(also.map(|text| div().mt(px(10.)).child(hint("ask-lines-untold", text))))
        });
        let word = match self.replaces {
            true => words::MAKE_AGAIN,
            false => words::MAKE,
        };
        // Not always in sight: in a low window whoever comes to them has passed what is sent, and to whom.
        let buttons = div()
            .flex()
            .gap(px(10.))
            .child(
                wide(Button::new("ask-confirm", word, Skin::PRIMARY))
                    .busy(self.busy || self.is_begun)
                    .child(word)
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
            )
            .child(
                wide(Button::new("ask-cancel", words::CANCEL, Skin::NORMAL))
                    .child(words::CANCEL)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.end(this.is_begun, window, cx)),
                    ),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(about)
            .child(self.terms.clone())
            .children(summary)
            .child(heard(
                helper(words::GOES_ON),
                "ask-goes-on",
                Aria::Label,
                words::GOES_ON,
            ))
            .children(self.problem.clone().map(problem_in))
            .child(buttons)
    }
}

impl Render for Ask {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.render_content(cx);
        let Some(opened) = &self.opened else {
            return div().into_any_element();
        };
        let title = match self.replaces {
            true => words::MAKE_TRANSCRIPT_AGAIN,
            false => words::MAKE_TRANSCRIPT,
        };
        let sheet = Sheet {
            id: "ask-dialog",
            title: title.into(),
            content: content.into_any_element(),
            foot: None,
            // A slip of the hand would lose the words that somebody has typed.
            stays_open: true,
        };
        let this = cx.entity();
        let close = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.end(this.is_begun, window, cx));
        };
        sheet.render(opened, close, window, cx).into_any_element()
    }
}
