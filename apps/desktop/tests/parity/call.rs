//! The pairs for the call. `pairs.rs` says what they are.

use clowdermeet_desktop::call::{DeviceKind, MediaFailure};
use clowdermeet_desktop::ui::recording::{Phase, problem, problem_for};
use clowdermeet_desktop::ui::words::entry::devices::name as device_name;
use clowdermeet_desktop::ui::words::room::*;
use clowdermeet_protocol::{
    FailureReason, GuestEntry, RecordingAccess, RecordingMode, RecordingState, UnixMillis,
};

use super::{Line, NUMBER, whole, with};

const NAME: &str = "${name}";

pub fn pairs() -> Vec<Line> {
    let recording = marks().into_iter().chain(problems());
    recording
        .chain(people())
        .chain(coming_in())
        .chain(taking_out())
        .chain(devices_in_the_call())
        .collect()
}

fn people() -> Vec<Line> {
    let person = "${fullName(person)}";
    let who_may_see = who_may_see(RecordingAccess::Everyone);
    let assistant = "${aiStateName[ai.participant.state]}";
    vec![
        ("${name}（あなた）", ourselves(NAME)),
        ("${fullName(person)}の映像", camera_of(person)),
        ("${fullName(person)}の画面", screen_of(person)),
        ("${person.name} の画面", screen_plate("${person.name}")),
        ("${name}を大きく表示", make_large(NAME)),
        ("参加者 ${count}", people_button("${count}")),
        (
            "参加者　${others.length + 1}人${ai?.participant ? \" ＋ AI 1名\" : \"\"}",
            people_title(
                "${others.length + 1}",
                "${ai?.participant ? \" ＋ AI 1名\" : \"\"}",
            ),
        ),
        ("${menu.title}を選択", choose("${menu.title}")),
        (
            "録画を見たり保存したりできる人: ${accessName[value]}",
            who_may_see.replace("参加者全員", "${accessName[value]}"),
        ),
        (
            "音声で参加　${aiStateName[ai.participant.state]}",
            joined_by_voice(assistant),
        ),
        ("${aiName}の発言を止める", stop_speaking("${aiName}")),
    ]
}

fn coming_in() -> Vec<Line> {
    use requests::*;
    let all = [
        ("requestText.typed", TYPED),
        ("requestText.loggedIn", LOGGED_IN),
        ("requestText.answerFailed", ANSWER_FAILED),
    ];
    let filled_in = [
        ("requestText.line", with(line(NUMBER as usize), "${count}")),
        ("${name}さんの参加を許可", let_in(NAME)),
        ("${name}さんの参加を拒否", refuse(NAME)),
    ];
    whole(all).chain(filled_in).collect()
}

fn taking_out() -> Vec<Line> {
    use removal::*;
    let all = [
        ("removalText.effect.open", effect(GuestEntry::Open)),
        ("removalText.effect.ask", effect(GuestEntry::Ask)),
        ("removalText.effect.closed", effect(GuestEntry::Closed)),
        ("removalText.askFromNowOn", ASK_FROM_NOW_ON),
        ("removalText.askFromNowOnHint", ASK_FROM_NOW_ON_HINT),
        ("removalText.alsoOffTheList", ALSO_OFF_THE_LIST),
    ];
    let filled_in = [
        ("${person.name}さんを退出させる", remove("${person.name}")),
        ("removalText.question", question(NAME)),
        ("removalText.done", done(NAME)),
        ("removalText.doneAndAsking", done_and_asking(NAME)),
    ];
    whole(all).chain(filled_in).collect()
}

fn devices_in_the_call() -> Vec<Line> {
    use MediaFailure::*;
    use devices::*;
    let camera_name = device_name(DeviceKind::Camera);
    vec![
        ("deviceName.screen", SCREEN.to_owned()),
        ("refused", camera(Denied).replace(camera_name, NAME)),
        (
            "refused",
            microphone(Denied).replace(device_name(DeviceKind::Microphone), NAME),
        ),
        ("microphoneMessage.not_found", microphone(NotFound)),
        ("microphoneMessage.in_use", microphone(InUse)),
        ("microphoneMessage.other", microphone(Other)),
        // A camera is the only device about which a call speaks as the page before it does.
        (
            "mediaMessage.not_found",
            camera(NotFound).replace(camera_name, NAME),
        ),
        (
            "mediaMessage.in_use",
            camera(InUse).replace(camera_name, NAME),
        ),
        (
            "mediaMessage.other",
            camera(Other).replace(camera_name, NAME),
        ),
        ("画面共有は開始されませんでした。", screen(Denied)),
        ("mediaMessage.other", screen(Other).replace(SCREEN, NAME)),
    ]
}

/// On the button in the top bar, as its name, and above its menu.
fn marks() -> Vec<Line> {
    use Phase::*;
    let all = [
        ("recordingMark.idle.text", Idle.shown()),
        ("recordingMark.idle.title", Idle.name()),
        ("recordingMark.starting.text", Starting.shown()),
        ("recordingMark.starting.title", Starting.name()),
        ("recordingMark.audio.text", Audio.shown()),
        ("recordingMark.audio.title", Audio.name()),
        ("recordingMark.audio.menu", Audio.menu()),
        ("recordingMark.preparing.text", Preparing.shown()),
        ("recordingMark.preparing.title", Preparing.name()),
        ("recordingMark.video.text", Video.shown()),
        ("recordingMark.video.title", Video.name()),
        ("recordingMark.video.menu", Video.menu()),
        ("recordingMark.stopping.text", Stopping.shown()),
        ("recordingMark.stopping.title", Stopping.name()),
        ("recordingMark.failed.text", Failed.shown()),
        ("recordingMark.failed.title", Failed.name()),
        ("recordingMark.failed.menu", Failed.menu()),
        ("recordingMark.unknown.text", Unknown.shown()),
        ("recordingMark.unknown.title", Unknown.name()),
    ];
    whole(all).collect()
}

fn problems() -> Vec<Line> {
    let video_lost = RecordingState::Recording {
        mode: RecordingMode::Video,
        started_at: UnixMillis(0),
        video_started_at: Some(UnixMillis(5)),
        video_lost: true,
    };
    let mut all = vec![
        ("録画の状態を確認できません。", problem(None)),
        (
            "失われた映像があります。音声の録音は続いています。",
            problem(Some(&video_lost)),
        ),
    ];
    let mut in_list = Vec::new();
    for (reason, text, more) in [
        (
            FailureReason::CouldNotStart,
            "failureMessage.could_not_start.text",
            None,
        ),
        (
            FailureReason::AudioIncomplete,
            "failureMessage.audio_incomplete.text",
            Some("failureMessage.audio_incomplete.inList"),
        ),
        (
            FailureReason::Interrupted,
            "failureMessage.interrupted.text",
            Some("failureMessage.interrupted.inList"),
        ),
        (
            FailureReason::VideoLost,
            "failureMessage.video_lost.text",
            Some("failureMessage.video_lost.inList"),
        ),
    ] {
        let failed = Some(&RecordingState::Failed { reason });
        all.push((text, problem(failed)));
        let whole = problem_for(failed, true).unwrap();
        let rest = whole.strip_prefix(problem(failed).unwrap()).unwrap();
        match more {
            Some(more) => in_list.push((more, rest.to_owned())),
            None => assert_eq!(rest, ""),
        }
    }
    let all = all
        .into_iter()
        .map(|(name, text)| (name, text.unwrap().to_owned()));
    all.chain(in_list).collect()
}
