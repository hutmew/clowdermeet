//! The transcripts and summaries of the fake server. Nothing happens by itself: a test says when something is written, and
//! when it cannot be.
//!
//! `crates/protocol/src/lib.rs` has the rules, and `tests/ui/fake_texts.rs` holds this to them.

use std::collections::HashSet;

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{ServicesOf, TextFile, TextsOf};
use clowdermeet_protocol::{
    Corrected, Correction, CorrectionRequest, Decision, ErrorCode, Hole, LineId, MAX_CORRECTIONS,
    MAX_LINE_LENGTH, MakeTranscriptRequest, Making, MakingState, Mention, NextAction,
    ParticipantId, RecordingId, RecordingSummary, RecordingTexts, Role, RoomId, Speaker, Summary,
    SummaryState, TextFailure, TextOrder, TextService, TextServices, Topic, Transcript,
    TranscriptLine, TranscriptState, UnixMillis, clean_terms,
};

use super::{FakeServer, SERVER_CLOCK, person, room};

/// What the server has of one recording. Without anything of it everybody was told, and nothing was made.
#[derive(Clone)]
pub struct Texts {
    /// Whether everybody in the recording had the services of today on their screen.
    pub told_speech: bool,
    pub told_summary: bool,
    /// The one that people read.
    pub written: Option<Written>,
    /// A first one, a new one beside that, or what is missing in it. It waits, is being made or has failed.
    pub order: Option<Order>,
    /// The one that people read.
    pub summary: Option<Summary>,
    /// The same for that. One that waits counts as being made.
    pub summary_order: Option<Order>,
    /// Another one after each change.
    revision: u32,
}

#[derive(Clone)]
pub struct Written {
    /// The name of the speech service.
    pub by: String,
    pub lines: Vec<TranscriptLine>,
    pub holes: Vec<Hole>,
}

#[derive(Clone)]
pub struct Order {
    /// The name of the service that was asked.
    pub by: String,
    pub state: MakingState,
    /// Of a transcript. False for what is missing in the one that is there.
    whole: bool,
    /// The name of the service that makes a summary of it afterwards.
    then_summary: Option<String>,
}

impl Default for Texts {
    fn default() -> Self {
        Self {
            told_speech: true,
            told_summary: true,
            written: None,
            order: None,
            summary: None,
            summary_order: None,
            revision: 0,
        }
    }
}

impl Order {
    fn new(by: &TextService) -> Self {
        Self {
            by: by.name.clone(),
            state: MakingState::Waiting,
            whole: true,
            then_summary: None,
        }
    }

    fn goes_on(&self) -> bool {
        !matches!(self.state, MakingState::Failed { .. })
    }

    /// The reason that counts is the one of today.
    fn state_with(&self, today: Option<&TextService>) -> MakingState {
        let MakingState::Failed { reason, again_at } = self.state else {
            return self.state;
        };
        let reason = match (today, reason) {
            (None, _) => TextFailure::NoService,
            (Some(service), _) if service.name != self.by => TextFailure::ServiceChanged,
            (Some(_), TextFailure::NoService | TextFailure::ServiceChanged) => {
                TextFailure::ServiceUnavailable
            }
            (Some(_), reason) => reason,
        };
        let again_at = again_at.filter(|_| reason == TextFailure::DailyLimit);
        MakingState::Failed { reason, again_at }
    }
}

impl Texts {
    /// `controls` for the host and the co-hosts. `by_host` if those of today are the host's own.
    fn seen_by(
        &self,
        today: Option<&TextServices>,
        by_host: bool,
        controls: bool,
    ) -> RecordingTexts {
        let speech = today.map(|today| &today.speech);
        let summary = today.and_then(|today| today.summary.as_ref());
        let was_told = |told: bool, service: Option<&TextService>| {
            service.is_some_and(|service| told || !service.outside)
        };
        let version = self.written.as_ref().map(|_| {
            let made_at = self.summary.as_ref().map(|summary| summary.made_at.0);
            format!("{}-{}", self.revision, made_at.unwrap_or_default())
        });
        RecordingTexts {
            told_speech: was_told(self.told_speech, speech),
            told_summary: was_told(self.told_summary, summary),
            speech_by_host: controls && by_host && speech.is_some(),
            summary_by_host: controls && by_host && summary.is_some(),
            transcript: self.transcript(speech, controls),
            summary: self.summary(summary, controls),
            version: version.unwrap_or_default(),
        }
    }

    fn transcript(&self, today: Option<&TextService>, controls: bool) -> TranscriptState {
        let order = self.order.as_ref();
        let making = order.map(|order| Making {
            whole: order.whole,
            state: order.state_with(today),
        });
        let Some(Written { by, lines, holes }) = &self.written else {
            return match making.map(|making| making.state) {
                Some(MakingState::Waiting) => TranscriptState::Waiting,
                Some(MakingState::Working { percent }) => TranscriptState::Working { percent },
                Some(MakingState::Failed { reason, again_at }) if controls => {
                    TranscriptState::Failed { reason, again_at }
                }
                _ => TranscriptState::None,
            };
        };
        let is_the_same = today.is_some_and(|today| today.name == *by);
        TranscriptState::Complete {
            lines: lines.len() as u32,
            has_holes: !holes.is_empty(),
            may_fill: controls && !holes.is_empty() && is_the_same,
            making: making.filter(|_| controls),
        }
    }

    fn summary(&self, today: Option<&TextService>, controls: bool) -> SummaryState {
        if self.written.is_none() {
            return SummaryState::None;
        }
        // The others read the one from before, and hear nothing of the new one.
        let hears_of_it = controls || self.summary.is_none();
        let order = self.summary_order.as_ref().filter(|_| hears_of_it);
        match order.map(|order| order.state_with(today)) {
            Some(MakingState::Waiting | MakingState::Working { .. }) => SummaryState::Working,
            Some(MakingState::Failed { reason, again_at }) if controls => {
                SummaryState::Failed { reason, again_at }
            }
            _ if self.summary.is_some() => SummaryState::Complete,
            _ => SummaryState::None,
        }
    }

    /// Whether there are other lines soon, so that nobody can work with those of now.
    fn is_replaced(&self) -> bool {
        let order = self.order.as_ref();
        order.is_some_and(|order| order.whole && order.goes_on())
    }

    fn lines_have_changed(&mut self) {
        self.revision += 1;
        if let Some(summary) = &mut self.summary {
            summary.outdated = true;
        }
    }

    fn correct(&mut self, corrections: &[Correction]) -> Result<Corrected, Failure> {
        if self.is_replaced() {
            return Err(refused(ErrorCode::Conflict));
        }
        let written = self.written.as_mut();
        let lines = &mut written.ok_or(refused(ErrorCode::Conflict))?.lines;
        let mut late = Vec::new();
        let mut has_changed = false;
        for Correction { id, text, was } in corrections {
            let text = text.replace(['\r', '\n'], " ").trim().to_owned();
            let at = lines.iter().position(|line| line.id == *id);
            match at.filter(|at| lines[*at].text == *was) {
                None => late.push(*id),
                Some(_) if text == *was => {}
                Some(at) if text.is_empty() => {
                    lines.remove(at);
                    has_changed = true;
                }
                Some(at) => {
                    lines[at].text = text;
                    lines[at].corrected = true;
                    has_changed = true;
                }
            }
        }
        let is_meant = |line: &&TranscriptLine| corrections.iter().any(|one| one.id == line.id);
        let lines = lines.iter().filter(is_meant).cloned().collect();
        if has_changed {
            self.lines_have_changed();
        }
        Ok(Corrected { lines, late })
    }
}

/// Without any service, until `set_text_services` names some.
impl FakeServer {
    /// What makes texts from now on, also for whoever is in the call.
    pub fn set_text_services(&self, services: Option<TextServices>) {
        self.text_services.replace(services.clone());
        self.call.send_modify(|call| call.text_services = services);
    }

    /// Whether this meeting can have texts: its host has the services for it, or there are some from before.
    pub(super) fn has_texts(&self, of: &RoomId) -> bool {
        let texts = self.texts.borrow();
        let has_some = *of == room() && texts.values().any(|one| one.written.is_some());
        // 参加者B has set nothing for their own meetings.
        let is_own = self.meetings.borrow().iter().any(|meeting| {
            let is_host = meeting.role == Role::Host;
            meeting.room_id == *of && is_host
        });
        let of = match is_own {
            true => ServicesOf::Own,
            false => ServicesOf::Everybody,
        };
        has_some || self.settings_of(of).ready
    }

    /// As the host sees them.
    pub fn texts_of(&self, recording: &str) -> RecordingTexts {
        self.texts_for(&RecordingId(recording.into()), true)
    }

    /// Whatever somebody else does. A client sees that there is something new.
    pub fn change_texts<T>(&self, recording: &str, change: impl FnOnce(&mut Texts) -> T) -> T {
        let mut all = self.texts.borrow_mut();
        let texts = all.entry(RecordingId(recording.into())).or_default();
        texts.revision += 1;
        change(texts)
    }

    /// There is a transcript with `lines()`, by the service of today, and a summary if there is a service for that too.
    pub fn has_transcript(&self, recording: &str) {
        let services = self.text_services.borrow().clone();
        self.change_texts(recording, |texts| {
            texts.written = Some(Written {
                by: services
                    .as_ref()
                    .map_or_else(String::new, |today| today.speech.name.clone()),
                lines: lines(),
                holes: Vec::new(),
            });
            texts.summary = services.and_then(|today| today.summary).map(|_| summary());
            (texts.order, texts.summary_order) = (None, None);
        });
    }

    /// As if somebody had ordered it: the `whole` of a transcript, or what is missing in the one that is there.
    pub fn has_ordered(&self, recording: &str, whole: bool, state: MakingState) {
        let by = service("ElevenLabs");
        self.change_texts(recording, |texts| {
            texts.order = Some(Order {
                state,
                whole,
                ..Order::new(&by)
            });
        });
    }

    /// What was ordered is being made by now.
    pub fn is_writing(&self, recording: &str, percent: u8) {
        self.change_order(recording, MakingState::Working { percent });
    }

    pub fn cannot_write(&self, recording: &str, reason: TextFailure, again_at: Option<UnixMillis>) {
        self.change_order(recording, MakingState::Failed { reason, again_at });
    }

    fn change_order(&self, recording: &str, state: MakingState) {
        self.change_texts(recording, |texts| {
            let order = texts.order.as_mut();
            order.expect("a transcript was ordered").state = state;
        });
    }

    /// What was ordered is there. The summary begins only then.
    pub fn has_written(&self, recording: &str) {
        self.change_texts(recording, |texts| {
            let order = texts.order.take().expect("a transcript was ordered");
            match &mut texts.written {
                Some(written) if !order.whole => {
                    written.holes.clear();
                    texts.lines_have_changed();
                }
                written => {
                    *written = Some(Written {
                        by: order.by,
                        lines: lines(),
                        holes: Vec::new(),
                    });
                    texts.summary = None;
                    texts.summary_order = order.then_summary.map(|name| Order {
                        whole: false,
                        ..Order::new(&service(&name))
                    });
                }
            }
        });
    }

    pub fn has_summed_up(&self, recording: &str) {
        self.change_texts(recording, |texts| {
            texts.summary_order.take().expect("a summary was ordered");
            texts.summary = Some(summary());
        });
    }

    pub fn cannot_sum_up(
        &self,
        recording: &str,
        reason: TextFailure,
        again_at: Option<UnixMillis>,
    ) {
        self.change_texts(recording, |texts| {
            let order = texts.summary_order.as_mut();
            let order = order.expect("a summary was ordered");
            order.state = MakingState::Failed { reason, again_at };
        });
    }

    fn texts_for(&self, recording: &RecordingId, controls: bool) -> RecordingTexts {
        let texts = self.texts.borrow().get(recording).cloned();
        let today = self.text_services.borrow();
        let texts = texts.unwrap_or_default();
        texts.seen_by(today.as_ref(), self.services_by_host.get(), controls)
    }

    /// As it stands in the list, for somebody with this role.
    pub(super) fn with_texts(&self, recording: &RecordingSummary, role: Role) -> RecordingSummary {
        RecordingSummary {
            texts: self.texts_for(&recording.id, role.can_control_recording()),
            ..recording.clone()
        }
    }

    fn find_recording(&self, of: &TextsOf) -> Result<RecordingSummary, Failure> {
        let recordings = self.recordings.borrow();
        let is_meant = |one: &&RecordingSummary| one.id == of.recording && of.room == room();
        let found = recordings.iter().find(is_meant).cloned();
        found.ok_or(refused(ErrorCode::NotFound))
    }

    /// For everything but reading. Who asks comes first, and what there is last.
    fn control_texts(&self, of: &TextsOf) -> Result<(), Failure> {
        let (role, _) = self.right_to_recordings(&of.room, of.session.as_ref())?;
        if !role.can_control_recording() {
            return Err(refused(ErrorCode::Forbidden));
        }
        self.find_recording(of).map(|_| ())
    }

    /// Whoever sends something to a service has to have seen which one that is.
    fn services_as_shown(
        &self,
        shown: &TextServices,
        with_summary: bool,
    ) -> Result<TextServices, Failure> {
        let today = self.text_services.borrow().clone();
        let is_shown = |today: &TextServices| {
            today.speech == shown.speech && (!with_summary || today.summary == shown.summary)
        };
        today.filter(is_shown).ok_or(refused(ErrorCode::Conflict))
    }

    /// Does this if nothing speaks against it. Otherwise nothing changes.
    fn order(
        &self,
        of: &TextsOf,
        order: impl FnOnce(&mut Texts) -> Result<(), ErrorCode>,
    ) -> Result<RecordingTexts, Failure> {
        let mut texts = self.texts.borrow_mut();
        order(texts.entry(of.recording.clone()).or_default()).map_err(refused)?;
        drop(texts);
        Ok(self.texts_for(&of.recording, true))
    }

    pub(super) fn read_transcript(&self, of: &TextsOf) -> Result<Transcript, Failure> {
        let (role, access) = self.right_to_recordings(&of.room, of.session.as_ref())?;
        if !role.can_see_recordings(access) {
            return Err(refused(ErrorCode::Forbidden));
        }
        let recording = self.find_recording(of)?;
        let texts = self.texts.borrow().get(&of.recording).cloned();
        let texts = texts.unwrap_or_default();
        let (lines, holes) = match texts.written {
            Some(Written { lines, holes, .. }) => (lines, holes),
            None => Default::default(),
        };
        let speakers = ["a", "b", "c", "d"].map(|letter| Speaker {
            participant_id: ParticipantId(letter.into()),
            display_name: person(letter).display_name,
        });
        Ok(Transcript {
            room_title: self.title.borrow().clone(),
            recording: self.with_texts(&recording, role),
            text_services: self.text_services.borrow().clone(),
            terms: match role.can_control_recording() {
                true => self.terms.borrow().clone(),
                false => Vec::new(),
            },
            speakers: speakers.into(),
            lines,
            holes,
            summary: texts.summary,
        })
    }

    pub(super) fn order_transcript(
        &self,
        of: &TextsOf,
        request: MakeTranscriptRequest,
    ) -> Result<RecordingTexts, Failure> {
        self.control_texts(of)?;
        let terms = clean_terms(&request.terms).map_err(|_| refused(ErrorCode::InvalidRequest))?;
        let today = self.services_as_shown(&request.shown, request.summary)?;
        let then_summary = match (request.summary, today.summary) {
            (true, None) => return Err(refused(ErrorCode::Conflict)),
            (true, Some(service)) => Some(service.name),
            (false, _) => None,
        };
        let texts = self.order(of, |texts| {
            let is_there = texts.written.is_some() || texts.order.is_some();
            let goes_on = texts.order.as_ref().is_some_and(Order::goes_on);
            if goes_on || is_there && !request.replace {
                return Err(ErrorCode::Conflict);
            }
            texts.order = Some(Order {
                then_summary,
                ..Order::new(&today.speech)
            });
            Ok(())
        })?;
        self.terms.replace(terms);
        Ok(texts)
    }

    pub(super) fn order_again(
        &self,
        of: &TextsOf,
        TextOrder { shown }: TextOrder,
    ) -> Result<RecordingTexts, Failure> {
        self.control_texts(of)?;
        let today = self.services_as_shown(&shown, true)?;
        self.order(of, |texts| {
            let is_today = |by: &str| match by == today.speech.name {
                true => Ok(()),
                false => Err(ErrorCode::Conflict),
            };
            match (&mut texts.order, &texts.written) {
                (Some(order), _) if !order.goes_on() => {
                    is_today(&order.by)?;
                    order.state = MakingState::Waiting;
                }
                (order @ None, Some(written)) if !written.holes.is_empty() => {
                    is_today(&written.by)?;
                    *order = Some(Order {
                        whole: false,
                        ..Order::new(&today.speech)
                    });
                }
                _ => return Err(ErrorCode::Conflict),
            }
            Ok(())
        })
    }

    pub(super) fn order_summary(
        &self,
        of: &TextsOf,
        TextOrder { shown }: TextOrder,
    ) -> Result<RecordingTexts, Failure> {
        self.control_texts(of)?;
        let today = self.services_as_shown(&shown, true)?;
        let by = today.summary.ok_or(refused(ErrorCode::Conflict))?;
        self.order(of, |texts| {
            let has_lines =
                (texts.written.as_ref()).is_some_and(|written| !written.lines.is_empty());
            let goes_on = texts.summary_order.as_ref().is_some_and(Order::goes_on);
            if !has_lines || goes_on || texts.is_replaced() {
                return Err(ErrorCode::Conflict);
            }
            texts.summary_order = Some(Order {
                whole: false,
                ..Order::new(&by)
            });
            Ok(())
        })
    }

    /// Ends or deletes something. It is no mistake if there is nothing of the kind.
    pub(super) fn end_texts(
        &self,
        of: &TextsOf,
        end: impl FnOnce(&mut Texts),
    ) -> Result<(), Failure> {
        self.control_texts(of)?;
        self.order(of, |texts| {
            end(texts);
            Ok(())
        })?;
        Ok(())
    }

    pub(super) fn correct(
        &self,
        of: &TextsOf,
        CorrectionRequest { lines }: &CorrectionRequest,
    ) -> Result<Corrected, Failure> {
        self.control_texts(of)?;
        let ids: HashSet<LineId> = lines.iter().map(|line| line.id).collect();
        let is_proper = (1..=MAX_CORRECTIONS).contains(&lines.len())
            && ids.len() == lines.len()
            && (lines.iter()).all(|line| line.text.trim().chars().count() <= MAX_LINE_LENGTH);
        if !is_proper {
            return Err(refused(ErrorCode::InvalidRequest));
        }
        let mut texts = self.texts.borrow_mut();
        texts
            .entry(of.recording.clone())
            .or_default()
            .correct(lines)
    }

    /// The real one has the whole text in it.
    pub(super) fn text_file(&self, of: &TextsOf, utc_offset: i32) -> Result<TextFile, Failure> {
        // The address has only the recording in it, so that one counts first.
        self.find_recording(of)?;
        let transcript = self.read_transcript(of)?;
        if !(-840..=840).contains(&utc_offset) {
            return Err(refused(ErrorCode::InvalidRequest));
        }
        if transcript.recording.texts.version.is_empty() {
            return Err(refused(ErrorCode::NotFound));
        }
        let title = [transcript.room_title];
        let lines = transcript.lines.into_iter().map(|line| line.text);
        let text: Vec<String> = title.into_iter().chain(lines).collect();
        Ok(TextFile {
            name: format!("transcript-{}.txt", of.recording),
            bytes: format!("\u{feff}{}\n", text.join("\n")).into(),
        })
    }
}

fn refused(code: ErrorCode) -> Failure {
    Failure::Refused(code)
}

/// One of somebody else, as people know it.
pub fn service(name: &str) -> TextService {
    TextService {
        name: name.into(),
        outside: true,
    }
}

/// Two that belong to somebody else.
pub fn services() -> TextServices {
    TextServices {
        speech: service("ElevenLabs"),
        summary: Some(service("Anthropic")),
    }
}

/// Of the recording of `recorded`: people go on, take turns, speak at once, and are quiet for a while.
pub fn lines() -> Vec<TranscriptLine> {
    let said = [
        (
            "a",
            3,
            "こんばんは。今日は田んぼのカエルの声について話します。",
        ),
        ("b", 5, "こんばんは。よろしくお願いします。"),
        ("b", 9, "初めて出演するので、少し緊張しています。"),
        ("a", 14, "普段はどんな仕事をしていますか？"),
        (
            "b",
            18,
            "図書館で働いています。子どものころから本が好きで、最近は図鑑ばかり読んでいます。",
        ),
        (
            "a",
            95,
            "うちのまわりは田んぼなので、夜になるとカエルの声がとても大きいです。",
        ),
        ("a", 101, "窓を閉めても聞こえます。"),
        ("b", 102, "眠れないくらいですか？"),
        ("a", 108, "慣れると、ないほうが寂しいですね。"),
        (
            "b",
            760,
            "子どものころに読んだ「田んぼの生き物図鑑」という本があります。",
        ),
        ("a", 768, "表紙の写真を送ってください。"),
        ("b", 1_015, "次回は1月8日に集まりましょう。"),
    ];
    let lines = said.into_iter().enumerate();
    lines
        .map(|(at, (letter, second, text))| line(at as u32 + 1, letter, second * 1000, text))
        .collect()
}

/// Of 参加者A for "a". It takes three seconds.
pub fn line(id: u32, letter: &str, start_ms: u64, text: &str) -> TranscriptLine {
    TranscriptLine {
        id: LineId(id),
        participant_id: ParticipantId(letter.into()),
        start_ms,
        end_ms: start_ms + 3000,
        text: text.into(),
        corrected: false,
    }
}

/// Something of 参加者A for "a" that could not be written, by seconds.
pub fn hole(letter: &str, from: u64, to: u64) -> Hole {
    Hole {
        participant_id: ParticipantId(letter.into()),
        start_ms: from * 1000,
        end_ms: to * 1000,
    }
}

/// Of `lines`, made a moment ago.
pub fn summary() -> Summary {
    let at = |second: u64| Some(second * 1000);
    Summary {
        made_at: SERVER_CLOCK.now(),
        outdated: false,
        overview: "参加者Aと参加者Bが、田んぼのカエルの声と、最近読んだ本について話した。".into(),
        topics: vec![
            Topic {
                title: "自己紹介".into(),
                text: "参加者Bが初めて出演し、図書館での仕事を紹介した。".into(),
                start_ms: at(3),
            },
            Topic {
                title: "カエルの声".into(),
                text: "夜になると窓を閉めても聞こえるほど大きいという話。".into(),
                start_ms: at(95),
            },
        ],
        mentions: vec![Mention {
            name: "田んぼの生き物図鑑".into(),
            note: "参加者Bが子どものころに読んだ本".into(),
            start_ms: at(760),
        }],
        decisions: vec![Decision {
            text: "次回は1月8日に集まる".into(),
            start_ms: at(1_015),
        }],
        actions: vec![NextAction {
            text: "本の表紙の写真を送る".into(),
            who: Some("参加者B".into()),
            start_ms: at(768),
        }],
    }
}
