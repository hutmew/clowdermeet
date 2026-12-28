//! What is asked before something is stopped or deleted.

use clowdermeet_protocol::{
    MakingState, RecordingTexts, SummaryState, TextOrder, TextServices, TranscriptState,
};
use futures_util::FutureExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, FocusHandle, SharedString, Window, div, px};

use super::{Over, Reading, ReadingEvent, Wanted, explain, opened};
use crate::ui::dialog::{LEAVE, Opened, Question, asks};
use crate::ui::page::hint;
use crate::ui::words::transcript::{
    CANCEL, DELETED, MAKE_AGAIN, lines_untold, questions as words, summary, summary_use,
};

/// What is lost if the transcript that is being made is stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    First,
    /// A whole new one beside the one that is there.
    Again,
}

/// None if nothing is being made, and for missing parts: there everything that is written stays.
pub fn loss_by_stopping(texts: &RecordingTexts) -> Option<Loss> {
    match texts.transcript {
        TranscriptState::Waiting | TranscriptState::Working { .. } => Some(Loss::First),
        TranscriptState::Complete {
            making: Some(making),
            ..
        } if making.whole && !matches!(making.state, MakingState::Failed { .. }) => {
            Some(Loss::Again)
        }
        _ => None,
    }
}

/// How far a question is.
pub struct Asking<'a> {
    /// On its way.
    pub busy: bool,
    /// Why it did not work.
    pub problem: Option<SharedString>,
    pub opened: &'a Opened,
}

/// Before a transcript that is being made is stopped.
pub fn stop_question(
    loss: Loss,
    asking: Asking,
    confirm: impl Fn(&mut Window, &mut App) + 'static,
    close: impl Fn(&mut Window, &mut App) + Clone + 'static,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let (title, word) = match loss {
        Loss::First => (words::STOP, words::CONFIRM_STOP),
        Loss::Again => (words::STOP_AGAIN, words::CONFIRM_STOP_AGAIN),
    };
    let question = Question {
        id: "stop-question",
        title: title.into(),
        confirm: (word, "stop-confirm"),
        // The word of the other questions would mean stopping it.
        cancel: (CANCEL, "stop-cancel"),
        busy: asking.busy,
        problem: asking.problem,
        password: None,
        opened: asking.opened,
    };
    let text = asks(words::stop_text(loss == Loss::Again));
    let question = question.render(text, confirm, close, window, cx);
    question.into_any_element()
}

/// A question that the view of a transcript asks.
pub(super) struct Asked {
    about: About,
    /// Those that it names. They change only together with a word about that.
    services: Option<TextServices>,
    /// On its way.
    busy: bool,
    problem: Option<SharedString>,
    opened: Opened,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum About {
    Stop,
    Delete,
    SummaryAgain,
    SummaryDelete,
}

impl Reading {
    /// `opener` gets the keyboard back if it is not what has it now.
    pub(super) fn ask(
        &mut self,
        about: About,
        opener: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.over = Some(Over::Question(Asked {
            about,
            services: self.services.clone(),
            busy: false,
            problem: None,
            opened: opened(opener.as_ref(), window, cx),
        }));
        cx.notify();
    }

    /// A dialog goes with the right to it, and with what it is about. It does not come back by itself.
    pub(super) fn close_what_is_over(&mut self) {
        let is_over = self.over.as_ref().is_some_and(|over| !self.is_still(over));
        if is_over {
            self.over = None;
            self.takes_keyboard = true;
        }
    }

    fn is_still(&self, over: &Over) -> bool {
        let Some(recording) = self.recording.as_ref().filter(|_| self.controls()) else {
            return false;
        };
        let texts = &recording.texts;
        let is_summed_up = matches!(
            texts.summary,
            SummaryState::Complete | SummaryState::Failed { .. }
        );
        match over {
            Over::Make { .. } => true,
            Over::Question(asked) => match asked.about {
                About::Stop => loss_by_stopping(texts).is_some(),
                About::Delete => texts.transcript != TranscriptState::None,
                About::SummaryAgain => is_summed_up && !self.is_replaced(),
                About::SummaryDelete => is_summed_up,
            },
        }
    }

    fn close_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Over::Question(asked)) = self.over.take() {
            asked.opened.close(window, cx);
        }
        cx.notify();
    }

    /// The question stays open if it does not work.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Over::Question(asked)) = &mut self.over else {
            return;
        };
        let (about, shown) = (asked.about, asked.services.clone());
        let (backend, of) = (&self.shared.backend, self.of.clone());
        let answer = match (about, &shown) {
            _ if asked.busy => return,
            (About::Stop, _) => backend.stop_transcript(of),
            (About::Delete, _) => backend.delete_transcript(of),
            (About::SummaryDelete, _) => backend.delete_summary(of),
            (About::SummaryAgain, Some(shown)) => {
                let shown = shown.clone();
                let answer = backend.make_summary(of, TextOrder { shown });
                answer.map(|answer| answer.map(drop)).boxed_local()
            }
            (About::SummaryAgain, None) => return,
        };
        asked.busy = true;
        asked.problem = None;
        let wanted = shown.filter(|_| about == About::SummaryAgain);
        let wanted = wanted.map(|shown| (Wanted::Summary, shown));
        let toast = self.shared.toast.clone();
        // Whoever goes somewhere else meanwhile has done it all the same.
        cx.spawn_in(window, async move |this, cx| {
            let refusal = match answer.await {
                Ok(()) => None,
                Err(failure) => explain(&this, failure, wanted, cx).await,
            };
            let is_deleted = refusal.is_none() && about == About::Delete;
            let _ = this.update_in(cx, |this, window, cx| {
                let open = this.over.as_mut().and_then(|over| match over {
                    Over::Question(asked) if asked.about == about => Some(asked),
                    _ => None,
                });
                match (open, refusal) {
                    (Some(asked), Some(refusal)) => {
                        asked.busy = false;
                        asked.problem = Some(refusal.text.into());
                        let now = refusal.now.and_then(|now| now.text_services);
                        if let Some(now) = now.filter(|now| now.summary.is_some()) {
                            asked.services = Some(now);
                        }
                    }
                    (Some(_), None) => this.close_question(window, cx),
                    (None, _) => {}
                }
                cx.emit(match is_deleted {
                    true => ReadingEvent::Back,
                    false => ReadingEvent::Changed,
                });
                cx.notify();
            });
            if is_deleted {
                let _ = cx.update(|_, cx| toast.update(cx, |toast, cx| toast.say(DELETED, cx)));
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_question(
        &self,
        asked: &Asked,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let texts = &self.recording.as_ref()?.texts;
        let asking = Asking {
            busy: asked.busy,
            problem: asked.problem.clone(),
            opened: &asked.opened,
        };
        let this = cx.entity();
        let confirm = {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.confirm(window, cx));
            }
        };
        let close = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.close_question(window, cx));
        };
        let (title, word, ids, text) = match asked.about {
            About::Stop => {
                let loss = loss_by_stopping(texts)?;
                return Some(stop_question(loss, asking, confirm, close, window, cx));
            }
            About::Delete => (
                words::DELETE,
                words::CONFIRM_DELETING,
                ["delete-question", "delete-confirm", "delete-cancel"],
                div().child(asks(words::delete_text(self.services.is_some()))),
            ),
            About::SummaryAgain => {
                let services = asked.services.as_ref()?;
                let text = format!("{}{}", summary_use(services)?, summary::REPLACES);
                let untold = lines_untold(texts, services);
                (
                    summary::MAKE_AGAIN_QUESTION,
                    MAKE_AGAIN,
                    ["again-question", "again-confirm", "again-cancel"],
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(asks(text))
                        .children(untold.map(|text| hint("again-untold", text))),
                )
            }
            About::SummaryDelete => (
                words::DELETE_SUMMARY,
                words::CONFIRM_DELETING,
                ["delete-question", "delete-confirm", "delete-cancel"],
                div().child(asks(words::DELETE_SUMMARY_TEXT)),
            ),
        };
        let [id, confirm_id, cancel_id] = ids;
        let question = Question {
            id,
            title: title.into(),
            confirm: (word, confirm_id),
            cancel: (LEAVE, cancel_id),
            busy: asking.busy,
            problem: asking.problem,
            password: None,
            opened: asking.opened,
        };
        let question = question.render(text, confirm, close, window, cx);
        Some(question.into_any_element())
    }
}
