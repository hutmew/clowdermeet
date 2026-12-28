//! The list of recordings, playing and saving them.

use clowdermeet_desktop::playback::PlayState;
use clowdermeet_protocol::{
    MakingState, RecordedVideo, RecordingFile, RecordingFileKind, RecordingId, RecordingSummary,
    RecordingTexts, TextFailure,
};

use super::support::fake::transcripts::{Written, hole, line, services, summary};
use super::*;

pub const VIDEO: &str = "play-sample-video.mp4";
const SOUND: &str = "play-sample-mixed.wav";
/// The one recording that the design shows.
pub const SAMPLE: &str = "sample";

pub fn part() -> Part {
    let views: Vec<(&str, Change)> = vec![
        ("records", |_| {}),
        ("records-many", |view| {
            let many = (0..50).map(|days| before(days, |_| {}));
            view.server.recordings.replace(many.collect());
        }),
        ("records-empty", |view| {
            view.server.recordings.borrow_mut().clear();
        }),
        ("records-loading", |view| {
            view.server.never_answers(Question::Recordings);
        }),
        ("records-error", |view| {
            view.server
                .fails(Question::Recordings, Failure::Unreachable);
        }),
        ("records-several", |view| {
            let several = [
                before(0, |one| {
                    one.video = RecordedVideo::Finishing;
                    one.files.remove(0);
                }),
                before(1, |one| {
                    one.video = RecordedVideo::Lost;
                    one.interrupted = true;
                    let video = RecordingFileKind::CompositeVideo;
                    let rescued = file("video-rescued.mp4", 9_400_000, video);
                    one.files.insert(0, rescued);
                }),
                before(2, |one| one.video = RecordedVideo::WithoutSound),
                before(3, |one| {
                    one.video = RecordedVideo::None;
                    one.files.remove(0);
                }),
            ];
            view.server.recordings.replace(several.into());
            // The first answer was good, so the list stays.
            let server = view.server.clone();
            view.happens(move || server.fails(Question::Recordings, Failure::Unreachable));
            view.wait(Duration::from_secs(5));
        }),
        ("records-home", |view| {
            view.prefill = Prefill::default();
            view.steps.clear();
            view.press(&["recordings-room"]);
        }),
        // One name is too long for its line. Its file is on its way, one before it is there, and one has failed.
        ("records-saving", |view| {
            let folder = std::env::temp_dir().join("clowdermeet-views");
            // Of the last time. Nothing is ever replaced.
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).expect("a folder for what is saved");
            view.save_to = Some(folder);
            let mut one = before(0, |_| {});
            let long =
                "参加者B（プロダクトデザイン部・コミュニケーション基盤・アクセシビリティ推進担当）";
            one.files[3].kind = voice(long);
            for (file, size) in one.files.iter_mut().zip([84_200_000, 100_000, 200_000]) {
                file.size_bytes = size;
            }
            view.server.recordings.replace(vec![one]);
            view.press(&["save-sample-mixed.wav"]);
            let server = view.server.clone();
            view.happens(move || server.fails(Question::File, Failure::Unreachable));
            view.press(&["save-sample-参加者C.wav"]);
            let server = view.server.clone();
            view.happens(move || {
                server.answers_again(Question::File);
                server.stands_still_after.set(Some(1_634_000));
            });
            view.press(&["save-sample-参加者B.wav"]);
            // Until the words about the first two are gone.
            view.wait(Duration::from_secs(5));
        }),
        ("records-fileerror", |view| {
            view.press(&[VIDEO]);
            let players = view.players.clone();
            view.happens(move || present(&players).set_state(PlayState::Failed));
        }),
        ("records-player", |view| plays(view, PlayState::Playing)),
        ("records-paused", |view| plays(view, PlayState::Paused)),
        ("records-player-audio", |view| view.press(&[SOUND])),
        ("records-player-opening", |view| {
            view.press(&[VIDEO]);
            let players = view.players.clone();
            view.happens(move || present(&players).set_state(PlayState::Opening));
        }),
        ("records-player-full", |view| {
            plays(view, PlayState::Playing);
            view.press(&["player-full"]);
            // The controls come back with the pointer.
            view.act(|window, cx| window.pointer_move(point(px(300.), px(200.)), None, cx));
        }),
        ("records-texts", |view| has_texts(view, &STATES)),
        ("records-texts-guest", |view| {
            has_texts(view, &STATES);
            as_guest(view);
            view.call.recording_access = RecordingAccess::Everyone;
        }),
        ("records-texts-stop", |view| {
            has_texts(view, &[State::first(WORKING)]);
            view.press(&["stop-texts-sample"]);
        }),
        ("records-texts-stop-again", |view| {
            has_texts(view, &[State::written(132).again(WORKING)]);
            view.press(&["stop-texts-sample"]);
        }),
        // It can still show what was made before.
        ("records-texts-no-service", |view| {
            let written = State::written(132);
            has_texts(view, &[NOTHING, written.with_summary(), written]);
            view.call.text_services = None;
        }),
    ];
    Part { start, views }
}

const WAITING: MakingState = MakingState::Waiting;
const WORKING: MakingState = MakingState::Working { percent: 40 };
const FAILED: MakingState = MakingState::Failed {
    reason: TextFailure::ServiceUnavailable,
    again_at: None,
};

/// Each state in which a transcript can be, the last recording first.
const STATES: [State; 14] = [
    NOTHING,
    State::first(WAITING),
    State::first(WORKING),
    State::written(132),
    State::written(132).with_summary(),
    State::written(0),
    State::written(0).with_hole(),
    State::written(132).again(WAITING),
    State::written(132).again(WORKING),
    State::written(132).again(FAILED),
    State::written(132).with_hole().for_hole(WAITING),
    State::written(132).with_hole().for_hole(WORKING),
    State::written(132).with_hole().for_hole(FAILED),
    State::first(FAILED),
];

/// What there is of the transcript of one recording.
#[derive(Clone, Copy)]
struct State {
    /// So many lines.
    written: Option<u32>,
    has_hole: bool,
    has_summary: bool,
    /// Another one, or what is missing in this one.
    ordered: Option<(bool, MakingState)>,
}

const NOTHING: State = State {
    written: None,
    has_hole: false,
    has_summary: false,
    ordered: None,
};

impl State {
    const fn first(state: MakingState) -> Self {
        NOTHING.again(state)
    }

    const fn written(lines: u32) -> Self {
        Self {
            written: Some(lines),
            ..NOTHING
        }
    }

    const fn with_summary(self) -> Self {
        Self {
            has_summary: true,
            ..self
        }
    }

    const fn with_hole(self) -> Self {
        Self {
            has_hole: true,
            ..self
        }
    }

    const fn again(self, state: MakingState) -> Self {
        Self {
            ordered: Some((true, state)),
            ..self
        }
    }

    const fn for_hole(self, state: MakingState) -> Self {
        Self {
            ordered: Some((false, state)),
            ..self
        }
    }
}

/// One recording for each of these, a day apart. The sound of everybody stands for all its files.
fn has_texts(view: &mut View, states: &[State]) {
    view.call.text_services = Some(services());
    let recordings = (0..states.len() as u64).map(|days| {
        before(days, |one| {
            one.video = RecordedVideo::None;
            one.files.drain(2..);
            one.files.remove(0);
        })
    });
    view.server.recordings.replace(recordings.collect());
    let recordings = view.server.recordings.borrow();
    for (recording, state) in recordings.iter().zip(states) {
        let RecordingId(recording) = &recording.id;
        view.server.change_texts(recording, |texts| {
            texts.written = state.written.map(|lines| Written {
                by: services().speech.name,
                lines: (1..=lines).map(|id| line(id, "a", 0, "はい。")).collect(),
                holes: state
                    .has_hole
                    .then(|| hole("a", 0, 60))
                    .into_iter()
                    .collect(),
            });
            texts.summary = state.has_summary.then(summary);
        });
        if let Some((whole, making)) = state.ordered {
            view.server.has_ordered(recording, whole, making);
        }
    }
}

/// The host comes from the call, and there is only `SAMPLE`.
pub fn start() -> View {
    let mut view = View::new(Prefill {
        join_when_ready: true,
        ..with_link()
    });
    view.server.recordings.replace(vec![before(0, |_| {})]);
    view.end(EndReason::WeLeft);
    view.press(&["open-records"]);
    view
}

/// The first of the video, and after 203 seconds.
fn plays(view: &mut View, state: PlayState) {
    view.press(&[VIDEO]);
    let players = view.players.clone();
    view.happens(move || {
        shows_a_picture(&players);
        let player = present(&players);
        player.play_until(203.);
        player.set_state(state);
    });
}

pub fn shows_a_picture(players: &FakePlayers) {
    let camera = camera("recorded");
    let picture = camera.pictures.borrow().clone().expect("it has a picture");
    present(players).picture.replace(Some(picture.pixels));
}

fn present(players: &FakePlayers) -> Rc<support::player::FakePlayer> {
    players.present().expect("something plays")
}

/// The same recording some days before, with this change.
pub fn before(days: u64, change: fn(&mut RecordingSummary)) -> RecordingSummary {
    /// 2026-12-22 at 14:00 in Tokyo.
    const START: u64 = 1_797_915_600_000;
    let started_at = START - days * 86_400_000;
    let mut recording = RecordingSummary {
        id: RecordingId(match days {
            0 => SAMPLE.into(),
            _ => format!("{SAMPLE}-{days}"),
        }),
        video: RecordedVideo::Complete,
        started_at: UnixMillis(started_at),
        ended_at: UnixMillis(started_at + 852_000),
        interrupted: false,
        files: vec![
            file("video.mp4", 84_200_000, RecordingFileKind::CompositeVideo),
            file("mixed.wav", 9_400_000, RecordingFileKind::MixedAudio),
            file("参加者C.wav", 3_600_000, voice("参加者C")),
            file("参加者B.wav", 3_800_000, voice("参加者B")),
            file("参加者D.wav", 3_500_000, voice("参加者D")),
            file("参加者A.wav", 3_600_000, voice("参加者A")),
            file("manifest.json", 2_000, RecordingFileKind::Manifest),
        ],
        texts: RecordingTexts::default(),
    };
    change(&mut recording);
    recording
}

fn file(name: &str, size_bytes: u64, kind: RecordingFileKind) -> RecordingFile {
    RecordingFile {
        name: name.into(),
        size_bytes,
        kind,
    }
}

fn voice(name: &str) -> RecordingFileKind {
    RecordingFileKind::ParticipantAudio {
        participant_id: ParticipantId(name.into()),
        display_name: name.into(),
    }
}
