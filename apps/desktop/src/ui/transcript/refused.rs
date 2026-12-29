//! Why nothing is being made after somebody has asked for it.

use std::rc::Rc;

use clowdermeet_protocol::{
    ErrorCode, MakingState, SummaryState, TextFailure, TextServices, Transcript, TranscriptState,
};

use crate::api::Failure;
use crate::backend::{Backend, TextsOf};
use crate::ui::words::transcript::{self as words, Kind, ask, reason_text};

/// What somebody wants to have made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// A transcript where there is none.
    First,
    /// More of one, or another one.
    Again,
    Summary,
}

pub struct Refusal {
    pub text: String,
    /// As it is by now, if the server was asked.
    pub now: Option<Box<Transcript>>,
    /// Somebody else has begun it.
    pub is_begun: bool,
}

impl Refusal {
    pub fn of(failure: &Failure) -> Self {
        Self {
            text: words::refused(failure),
            now: None,
            is_begun: false,
        }
    }
}

/// `shown` are the services that somebody has read before.
pub async fn why_refused(
    failure: Failure,
    shown: &TextServices,
    wanted: Wanted,
    backend: Rc<dyn Backend>,
    of: TextsOf,
) -> Refusal {
    if !matches!(failure, Failure::Refused(ErrorCode::Conflict)) {
        return Refusal::of(&failure);
    }
    match backend.transcript(of).await {
        Ok(now) => what_has_changed(now, shown, wanted),
        Err(failure) => Refusal::of(&failure),
    }
}

/// What the server means with a conflict, which it does not say.
fn what_has_changed(now: Transcript, shown: &TextServices, wanted: Wanted) -> Refusal {
    let is_begun = is_begun(&now, wanted);
    let text = match &now.text_services {
        _ if is_begun => ask::TOO_LATE.to_owned(),
        None => reason_text(Kind::Transcript, TextFailure::NoService, None, false, None),
        Some(services) if wanted == Wanted::Summary && services.summary.is_none() => reason_text(
            Kind::Summary,
            TextFailure::NoService,
            Some(services),
            false,
            None,
        ),
        Some(services) if services != shown => ask::OTHER_SERVICES.to_owned(),
        Some(_) => Failure::Refused(ErrorCode::Conflict).to_string(),
    };
    Refusal {
        text,
        now: Some(Box::new(now)),
        is_begun,
    }
}

/// Whether somebody else was quicker with the same, or with something that this would come between.
fn is_begun(now: &Transcript, wanted: Wanted) -> bool {
    let texts = &now.recording.texts;
    if wanted == Wanted::First {
        return texts.transcript != TranscriptState::None;
    }
    let making = match texts.transcript {
        TranscriptState::Waiting | TranscriptState::Working { .. } => return true,
        TranscriptState::Complete { making, .. } => making,
        TranscriptState::None | TranscriptState::Failed { .. } => None,
    };
    let goes_on = making.filter(|making| !matches!(making.state, MakingState::Failed { .. }));
    match wanted {
        Wanted::Summary => {
            texts.summary == SummaryState::Working || goes_on.is_some_and(|making| making.whole)
        }
        Wanted::First | Wanted::Again => goes_on.is_some(),
    }
}
