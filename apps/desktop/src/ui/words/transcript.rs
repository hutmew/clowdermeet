//! What was said in a recording as a text, 発言録, and its summary. Below the sentences is what the screens have to work
//! out for them. The web client has the same in `logic/transcript.ts`, and its tests the same cases.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use clowdermeet_protocol::{
    Correction, ErrorCode, Hole, MAX_CORRECTIONS, MAX_LINE_LENGTH, Making, MakingState,
    RecordingTexts, Speaker, SummaryState, TextFailure, TextService, TextServices, TranscriptLine,
    TranscriptState, UnixMillis, clean_terms,
};
use objc2_foundation::{NSCharacterSet, NSString};

use super::records::length;
use super::registering::too_often_without_mail;
use crate::api::{Failure, Wait};
use crate::ui::dates::date_and_time;
use crate::ui::recording::clock;

pub const TRANSCRIPT: &str = "発言録";

/// Both of them.
pub const ABOUT_AI: &str = "発言録と要約は AI が作ったもので、間違いがあることがあります。大事なところは録画で確認してください。";

pub const LOADING: &str = "発言録を読み込んでいます…";
pub const FAILED: &str = "発言録を読み込めませんでした。";
pub const RELOAD: &str = "再読み込み";
pub const NONE: &str = "この録画の発言録はまだありません。";
pub const WAITING: &str = "順番を待っています。";
pub const NOBODY_SPOKE: &str = "話している声が見つかりませんでした。";
/// Below whatever is being made, and in the dialog that begins it.
pub const GOES_ON: &str = "この画面を閉じても、サーバーで続きます。";

pub fn working(percent: u8) -> String {
    format!("発言録を作っています… {percent}%")
}

pub const BACK_TO_LIST: &str = "録画一覧に戻る";
pub const SAVE: &str = "保存";
/// For those who do not see what it stands beside. So are all with 発言録 in them where the button itself has less.
pub const SAVE_TRANSCRIPT: &str = "発言録を保存";
/// It is too short for a number.
pub const SAVING: &str = "保存しています…";
pub const MORE: &str = "その他の操作";
pub const MAKE: &str = "作る";
pub const MAKE_TRANSCRIPT: &str = "発言録を作る";
pub const MAKE_AGAIN: &str = "作り直す";
pub const MAKE_TRANSCRIPT_AGAIN: &str = "発言録を作り直す";
pub const OPEN: &str = "開く";
pub const OPEN_TRANSCRIPT: &str = "発言録を開く";
pub const STOP: &str = "やめる";
/// In the questions about stopping, where やめる would be mistaken for the other button.
pub const CANCEL: &str = "キャンセル";
pub const TRY_AGAIN: &str = "もう一度試す";
pub const DELETE: &str = "発言録と要約を削除";
pub const DELETED: &str = "発言録を削除しました。";

/// The row in the list of recordings, above those of the files.
pub mod row {
    pub const NONE: &str = "まだ作っていません";
    pub const WAITING: &str = "順番を待っています";
    pub const NOBODY_SPOKE: &str = "話している声が見つかりませんでした";
    pub const ONLY_HOLES: &str = "一部を文章にできませんでした";
    pub const FAILED: &str = "作れませんでした";
    pub const AGAIN_WAITING: &str = "作り直す順番を待っています";
    pub const AGAIN_FAILED: &str = "作り直せませんでした";

    pub fn working(percent: u8) -> String {
        format!("作っています… {percent}%")
    }

    pub fn lines(lines: u32) -> String {
        format!("{lines}件の発言")
    }

    pub fn lines_and_summary(lines: u32) -> String {
        format!("要約と{lines}件の発言")
    }

    pub fn again_working(percent: u8) -> String {
        format!("作り直しています… {percent}%")
    }

    pub fn parts_working(percent: u8) -> String {
        format!("抜けている部分を作っています… {percent}%")
    }
}

/// The questions before something is lost.
pub mod questions {
    /// Those about stopping. The second is for a new one beside one that is there.
    pub const STOP: &str = "発言録を作るのをやめますか？";
    pub const CONFIRM_STOP: &str = "作るのをやめる";
    pub const STOP_AGAIN: &str = "発言録を作り直すのをやめますか？";
    pub const CONFIRM_STOP_AGAIN: &str = "作り直すのをやめる";
    const LOST: &str = "ここまでに作った分は消えます。";
    const OLD_STAYS: &str = "今の発言録はそのまま残ります。";

    pub fn stop_text(has_old: bool) -> String {
        match has_old {
            true => format!("{LOST}{OLD_STAYS}"),
            false => LOST.to_owned(),
        }
    }

    pub const DELETE: &str = "発言録と要約を削除しますか？";
    const GONE: &str = "直した内容も消え、元に戻せません。録画は残ります。";
    const CAN_BE_MADE: &str = "発言録は、あとからもう一度作れます。";

    /// `can_make`: this server has a service that can make another one.
    pub fn delete_text(can_make: bool) -> String {
        match can_make {
            true => format!("{GONE}{CAN_BE_MADE}"),
            false => GONE.to_owned(),
        }
    }

    pub const DELETE_SUMMARY: &str = "要約を削除しますか？";
    pub const DELETE_SUMMARY_TEXT: &str = "元に戻せません。発言録は残ります。";
    /// The button of both questions about deleting.
    pub const CONFIRM_DELETING: &str = "削除する";
}

/// The dialog that has a transcript made, for the first time or once more.
pub mod ask {
    use clowdermeet_protocol::{MAX_TERM_LENGTH, MAX_TERM_WORDS, MAX_TERMS, TermsProblem};

    pub const ABOUT: &str = "それぞれの参加者の音声から、話した内容を文章にします。";

    /// Where that happens stands behind it: `speech_use` has these two.
    pub fn sends(service: &str) -> String {
        format!(
            "話している部分の音声と、参加者の名前、ミーティングの名前、下の欄に書いた名前や用語を、{service}へ送ります。"
        )
    }

    pub const STAYS_HERE: &str = "このサーバーの中で文章にします。";
    pub const NOT_TOLD: &str = "この録画を始めたとき、音声を外部のサービスへ送ることが、参加者全員の画面には出ていませんでした。先に本人たちに確認してください。";
    /// In place of one that is there.
    pub const REPLACES: &str =
        "今の発言録と要約は、新しいものができると、直したところも含めて消えます。";
    pub const TERMS: &str = "名前や用語（任意）";
    pub const TERMS_HINT: &str = "番組名、人の名前、専門用語など、聞き間違えられやすい言葉を、1行に1つ書いてください。参加者の名前とミーティングの名前は、書かなくても使われます。";

    pub fn terms_problem(problem: TermsProblem) -> String {
        match problem {
            TermsProblem::TooMany => format!("名前や用語は{MAX_TERMS}個までです。"),
            TermsProblem::TooLong => format!("1つの言葉は{MAX_TERM_LENGTH}文字までです。"),
            TermsProblem::TooManyWords => format!(
                "1つの行に書ける単語は{MAX_TERM_WORDS}つまでです。長いものは、行を分けてください。"
            ),
            TermsProblem::WrongSign => "名前や用語には < > { } [ ] \\ を使えません。".to_owned(),
        }
    }

    pub const ALSO_SUMMARY: &str = "要約も作る";
    /// Somebody else has begun one a moment before.
    pub const TOO_LATE: &str = "ほかの人が先に始めました。";
    pub const OTHER_SERVICES: &str =
        "送り先のサービスが変わりました。内容をもう一度確かめてください。";
}

/// What the host and the co-hosts read above a transcript while a new one is being made beside it.
pub mod again {
    pub const WAITING: &str = "発言録を作り直す順番を待っています。";
    /// Behind both.
    pub const OLD_STAYS: &str = "できるまでは今のものが残ります。";
    /// The reason comes behind it.
    pub const FAILED: &str = "発言録を作り直せませんでした。";
    pub const KEEP_OLD: &str = "今のものを残す";

    pub fn working(percent: u8) -> String {
        format!("発言録を作り直しています… {percent}%")
    }
}

/// The same for what is missing in one.
pub mod parts {
    pub const WAITING: &str = "抜けている部分を作る順番を待っています。";
    /// The reason comes behind it.
    pub const FAILED: &str = "抜けている部分を作れませんでした。";
    pub const CLOSE: &str = "閉じる";

    pub fn working(percent: u8) -> String {
        format!("抜けている部分を作っています… {percent}%")
    }
}

/// The lines: correcting them, looking for something, and replacing it.
pub mod lines {
    /// Above them, as `summary::SUMMARY` is above the summary.
    pub const LINES: &str = "発言";
    pub const CORRECTED: &str = "修正済み";
    pub const CORRECT: &str = "この発言を直す";
    pub const EMPTY_HINT: &str = "空にして変更すると、この発言は消えます。";
    pub const CHANGE: &str = "変更する";

    /// Above the field, if somebody else has changed the line meanwhile.
    pub fn somebody_was_quicker(text: &str) -> String {
        format!("ほかの人が先にこの発言を直しました。今の内容：「{text}」")
    }

    pub const SEARCH: &str = "発言を検索";
    pub const NOTHING_FOUND: &str = "見つかりませんでした。";
    /// Leads from a line that was found to its place among the others.
    pub const SHOW_AROUND: &str = "前後を見る";

    pub fn found(lines: usize) -> String {
        format!("{lines}件")
    }

    pub const REPLACE: &str = "まとめて直す";
    pub const NEW_WORD: &str = "直したあとの言葉";
    pub const REPLACE_HINT: &str = "印の付いたところを、すべてこの言葉に置き換えます。";

    pub fn replace(lines: usize) -> String {
        format!("{lines}件を直す")
    }

    pub fn replaced(lines: usize) -> String {
        format!("{lines}件の発言を直しました。")
    }

    /// Behind that, if some are as they were.
    pub fn not_replaced(lines: usize) -> String {
        format!("{lines}件は直せませんでした。")
    }
}

pub mod summary {
    pub const SUMMARY: &str = "要約";
    pub const TOPICS: &str = "話したこと";
    pub const MENTIONS: &str = "話に出てきたもの";
    pub const DECISIONS: &str = "決定事項";
    pub const ACTIONS: &str = "次のアクション";

    pub fn made(when: &str) -> String {
        format!("{when}に作成")
    }

    pub const NONE: &str = "要約はまだありません。";
    pub const WORKING: &str = "要約を作っています…";
    /// The reason comes behind it.
    pub const FAILED: &str = "要約を作れませんでした。";
    pub const OLD: &str = "この要約は、今の発言録より前のものです。";
    pub const MAKE: &str = "要約を作る";
    pub const MAKE_AGAIN: &str = "要約を作り直す";
    pub const DELETE: &str = "要約を削除";

    /// Stands at every button that has one made: `summary_use` has these two.
    pub fn sends(service: &str) -> String {
        format!(
            "発言の文章と、参加者の名前、ミーティングの名前、名前や用語を、{service}へ送ります。"
        )
    }

    pub const STAYS_HERE: &str = "このサーバーの中で作ります。";
    pub const NOT_TOLD: &str = "この録画を始めたとき、発言の文章を外部のサービスへ送ることが、参加者全員の画面には出ていませんでした。先に本人たちに確認してください。";
    pub const MAKE_AGAIN_QUESTION: &str = "要約を作り直しますか？";
    /// Behind `summary_use`, in the text of that question.
    pub const REPLACES: &str = "今の要約は、新しいものができると消えます。";
}

/// Where audio and words may go: to those services that are not on this server. None if there is no such one.
pub fn told_sentence(services: Option<&TextServices>) -> Option<String> {
    let TextServices { speech, summary } = services?;
    let outside = |service: &TextService| service.outside.then(|| service.name.clone());
    let speech = outside(speech);
    let summary = summary.as_ref().and_then(outside);
    Some(match (speech, summary) {
        (Some(speech), Some(summary)) => format!(
            "録画した音声、発言の文章、参加者の名前、ミーティングの名前は、発言録と要約を作るために、外部のサービス（{speech}、{summary}）へ送られることがあります。"
        ),
        (Some(speech), None) => format!(
            "録画した音声、参加者の名前、ミーティングの名前は、発言録を作るために、外部のサービス（{speech}）へ送られることがあります。"
        ),
        (None, Some(summary)) => format!(
            "発言の文章、参加者の名前、ミーティングの名前は、要約を作るために、外部のサービス（{summary}）へ送られることがあります。"
        ),
        (None, None) => return None,
    })
}

/// Where the audio goes if a transcript is made, for the dialog: behind `ask::ABOUT`.
pub fn speech_use(services: &TextServices) -> String {
    let TextService { name, outside } = &services.speech;
    match outside {
        true => ask::sends(name),
        false => ask::STAYS_HERE.to_owned(),
    }
}

/// Where the lines go if a summary is made. None on a server that makes none.
pub fn summary_use(services: &TextServices) -> Option<String> {
    let TextService { name, outside } = services.summary.as_ref()?;
    Some(match outside {
        true => summary::sends(name),
        false => summary::STAYS_HERE.to_owned(),
    })
}

/// What to know before the audio of this recording goes out, if not everybody in it was told.
pub fn speech_untold(texts: &RecordingTexts, services: &TextServices) -> Option<&'static str> {
    (services.speech.outside && !texts.told_speech).then_some(ask::NOT_TOLD)
}

/// The same before its lines go out.
pub fn lines_untold(texts: &RecordingTexts, services: &TextServices) -> Option<&'static str> {
    let is_outside = services
        .summary
        .as_ref()
        .is_some_and(|service| service.outside);
    (is_outside && !texts.told_summary).then_some(summary::NOT_TOLD)
}

/// The small text of the row in the list, or None if there is no row. `is_host` counts the co-hosts, and `can_make` is
/// whether this server has a speech service.
pub fn row_text(texts: &RecordingTexts, is_host: bool, can_make: bool) -> Option<String> {
    let text = match texts.transcript {
        TranscriptState::None if is_host && can_make => row::NONE.to_owned(),
        TranscriptState::Failed { .. } if is_host => row::FAILED.to_owned(),
        TranscriptState::None | TranscriptState::Failed { .. } => return None,
        TranscriptState::Waiting => row::WAITING.to_owned(),
        TranscriptState::Working { percent } => row::working(percent),
        TranscriptState::Complete {
            lines,
            has_holes,
            making,
            ..
        } => {
            let making = making.filter(|_| is_host);
            making.and_then(making_text).unwrap_or_else(|| {
                match (lines, has_holes, texts.summary) {
                    (0, false, _) => row::NOBODY_SPOKE.to_owned(),
                    (0, true, _) => row::ONLY_HOLES.to_owned(),
                    (_, _, SummaryState::Complete) => row::lines_and_summary(lines),
                    _ => row::lines(lines),
                }
            })
        }
    };
    Some(text)
}

/// None if the row says nothing about it.
fn making_text(Making { whole, state }: Making) -> Option<String> {
    match (whole, state) {
        (true, MakingState::Waiting) => Some(row::AGAIN_WAITING.to_owned()),
        (true, MakingState::Working { percent }) => Some(row::again_working(percent)),
        (true, MakingState::Failed { .. }) => Some(row::AGAIN_FAILED.to_owned()),
        (false, MakingState::Waiting) => Some(row::WAITING.to_owned()),
        (false, MakingState::Working { percent }) => Some(row::parts_working(percent)),
        (false, MakingState::Failed { .. }) => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowButton {
    Make,
    Stop,
    Open,
    Save,
}

/// What can be pressed in that row, from left to right. Lines that are there can be saved, whatever is made beside them.
pub fn row_buttons(texts: &RecordingTexts, is_host: bool, can_make: bool) -> Vec<RowButton> {
    use RowButton::*;
    match texts.transcript {
        TranscriptState::None if is_host && can_make => vec![Make],
        TranscriptState::Waiting | TranscriptState::Working { .. } if is_host => vec![Stop],
        TranscriptState::Failed { .. } if is_host => vec![Open],
        TranscriptState::Complete { lines, making, .. } => {
            let making = making.filter(|_| is_host).map(|making| making.state);
            let can_stop = !matches!(making, None | Some(MakingState::Failed { .. }));
            let stop = can_stop.then_some(Stop);
            let save = (lines > 0).then_some(Save);
            [Some(Open), stop, save].into_iter().flatten().collect()
        }
        _ => Vec::new(),
    }
}

/// What a service was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Transcript,
    Summary,
}

impl Kind {
    /// Whether the service of today is one that the host has set, with a key of their own.
    pub fn is_by_host(self, texts: &RecordingTexts) -> bool {
        match self {
            Kind::Transcript => texts.speech_by_host,
            Kind::Summary => texts.summary_by_host,
        }
    }
}

/// Why it was not made, and who can do something about it: see `Kind::is_by_host`. `services` are those of today, and
/// `again` is when it can be tried again, as `again_text` has it.
pub fn reason_text(
    kind: Kind,
    reason: TextFailure,
    services: Option<&TextServices>,
    by_host: bool,
    again: Option<&str>,
) -> String {
    let service = services.and_then(|services| match kind {
        Kind::Transcript => Some(&services.speech),
        Kind::Summary => services.summary.as_ref(),
    });
    let no_service = match kind {
        Kind::Transcript => "このミーティングでは、今は発言録を作れません。",
        Kind::Summary => "このミーティングでは、今は要約を作れません。",
    };
    let Some(TextService { name, .. }) = service else {
        return no_service.to_owned();
    };
    let text = match reason {
        TextFailure::ServiceRefused if by_host => {
            return format!(
                "{name}が、ホストの保存した API キーを受け付けませんでした。ホストが「設定」で確認してください。"
            );
        }
        TextFailure::ServiceLimit if by_host => {
            return format!(
                "{name}の残高か利用枠が足りません。API キーを保存したホストが、{name}で確認してください。"
            );
        }
        TextFailure::ServiceChanged if by_host => {
            "ホストが使うサービスが変わったため、続きを作れません。新しく作ることはできます。"
        }
        TextFailure::ServiceRefused => {
            return format!(
                "{name}が、このサーバーの設定を受け付けませんでした。サーバーの管理者に連絡してください。"
            );
        }
        TextFailure::ServiceLimit => {
            return format!(
                "{name}の残高か利用枠が足りません。サーバーの管理者に連絡してください。"
            );
        }
        TextFailure::ServiceUnavailable => {
            return format!(
                "{name}を利用できませんでした。しばらく待ってから、もう一度お試しください。"
            );
        }
        TextFailure::Declined => return format!("{name}が、この内容の要約を断りました。"),
        TextFailure::ServiceChanged => {
            "このサーバーが使うサービスが変わったため、続きを作れません。新しく作ることはできます。"
        }
        TextFailure::NoService => no_service,
        TextFailure::DailyLimit => match again {
            Some(when) => {
                return format!(
                    "このサーバーで1日に作れる量に達しました。{when}を過ぎてから、もう一度お試しください。"
                );
            }
            None => {
                "このサーバーで1日に作れる量に達したため、途中で止まりました。もう一度お試しください。"
            }
        },
        TextFailure::FilesMissing => "この録画の音声ファイルが見つかりません。",
        TextFailure::TooLong => "発言録が長すぎるため、要約を作れません。",
        TextFailure::Internal => "サーバーで問題が起きました。もう一度お試しください。",
    };
    text.to_owned()
}

/// What leads on from there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WayOn {
    /// The same once more, by `TRY_AGAIN`.
    Again,
    /// A new one, with the dialog or the sentence before it. For a new transcript beside one that is there, that stands
    /// in the menu of the view already.
    Anew,
}

/// None if nothing here helps.
pub fn way_on(reason: TextFailure) -> Option<WayOn> {
    match reason {
        TextFailure::ServiceRefused
        | TextFailure::ServiceLimit
        | TextFailure::ServiceUnavailable
        | TextFailure::DailyLimit
        | TextFailure::Declined
        | TextFailure::Internal => Some(WayOn::Again),
        TextFailure::ServiceChanged => Some(WayOn::Anew),
        TextFailure::NoService | TextFailure::FilesMissing | TextFailure::TooLong => None,
    }
}

/// When something can be tried again, by the clock of this Mac. None once that is past.
pub fn again_text(again_at: Option<UnixMillis>, now: UnixMillis) -> Option<String> {
    again_at.filter(|at| at.0 > now.0).map(date_and_time)
}

/// Why something about the texts was not done. For `conflict` the screens look first at what they have asked for: often
/// `ask::TOO_LATE` or `ask::OTHER_SERVICES` says more.
pub fn refused(failure: &Failure) -> String {
    match failure {
        Failure::TooOften { wait_seconds } => {
            too_often_without_mail(Wait::of(*wait_seconds)).to_owned()
        }
        Failure::Refused(ErrorCode::TooOften) => too_often_without_mail(Wait::Minute).to_owned(),
        failure => failure.to_string(),
    }
}

/// What could not be made into text, in the order in which it is given. None if nothing is missing.
pub fn holes_text(holes: &[Hole], speakers: &[Speaker]) -> Option<String> {
    if holes.is_empty() {
        return None;
    }
    let names: HashMap<_, _> = speakers
        .iter()
        .map(|speaker| (&speaker.participant_id, speaker.display_name.as_str()))
        .collect();
    let holes = holes.iter().map(|hole| {
        let name = names.get(&hole.participant_id).copied().unwrap_or_default();
        self::hole(name, &time(hole.start_ms), &time(hole.end_ms))
    });
    Some(self::holes(&holes.collect::<Vec<_>>().join("、")))
}

pub fn holes(holes: &str) -> String {
    format!("次の部分は文章にできませんでした：{holes}")
}

pub fn hole(name: &str, from: &str, to: &str) -> String {
    format!("{name} {from}〜{to}")
}

/// Where something was said, as it stands beside a line.
pub fn time(ms: u64) -> String {
    clock(Duration::from_millis(ms))
}

/// The same for those who do not see it.
pub fn play_from(ms: u64) -> String {
    format!("{}から再生", length(Duration::from_millis(ms)))
}

/// The names and words in a field with one in each line, or what is wrong with them.
pub fn terms_in(typed: &str) -> Result<Vec<String>, String> {
    let lines: Vec<String> = typed.lines().map(str::to_owned).collect();
    clean_terms(&lines).map_err(ask::terms_problem)
}

/// How long a name counts. A line has 20 to 120 letters, and a name above each of them would hide the talk.
const NAME_AGAIN_MS: u64 = 60_000;

/// For each line whether the name stands above it: where another person begins, and again when a minute has passed since
/// it stood there last.
pub fn begins_turn(lines: &[TranscriptLine]) -> Vec<bool> {
    let mut last: Option<&TranscriptLine> = None;
    let begins = lines.iter().map(|line| {
        let goes_on = last.is_some_and(|last| {
            last.participant_id == line.participant_id
                && line.start_ms.saturating_sub(last.start_ms) < NAME_AGAIN_MS
        });
        if !goes_on {
            last = Some(line);
        }
        !goes_on
    });
    begins.collect()
}

/// Where in a line something stands, one place after the other. How wide the letters are, whether they are capital ones,
/// and spaces make no difference. Nothing but spaces is nowhere.
pub fn matches(line: &str, sought: &str) -> Vec<Range<usize>> {
    let sought: Vec<char> = folded(sought)
        .into_iter()
        .map(|(letter, _)| letter)
        .collect();
    let line = folded(line);
    let mut found = Vec::new();
    let mut at = 0;
    while !sought.is_empty() && at + sought.len() <= line.len() {
        let here = &line[at..at + sought.len()];
        if !here.iter().map(|(letter, _)| letter).eq(&sought) {
            at += 1;
            continue;
        }
        let place = here[0].1.start..here[here.len() - 1].1.end;
        at += sought.len();
        // One sign can stand for several letters, and it is found once.
        while line.get(at).is_some_and(|(_, of)| of.start < place.end) {
            at += 1;
        }
        found.push(place);
    }
    found
}

/// The line with something else at each of these places.
pub fn replaced(line: &str, sought: &str, by: &str) -> String {
    let mut new = String::new();
    let mut rest = 0;
    for place in matches(line, sought) {
        new.push_str(&line[rest..place.start]);
        new.push_str(by);
        rest = place.end;
    }
    new + &line[rest..]
}

/// The corrections that replace something in all lines that have it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Replacements {
    /// One request each, because the server takes only so many at once.
    pub parts: Vec<Vec<Correction>>,
    /// How many lines would get more letters than a line can have. They are left out.
    pub too_long: usize,
}

pub fn replacements(lines: &[TranscriptLine], sought: &str, by: &str) -> Replacements {
    let changed = lines.iter().filter_map(|line| {
        let text = replaced(&line.text, sought, by);
        (text != line.text).then(|| Correction {
            id: line.id,
            was: line.text.clone(),
            text,
        })
    });
    let (fit, too_long): (Vec<_>, Vec<_>) =
        changed.partition(|line| line.text.chars().count() <= MAX_LINE_LENGTH);
    Replacements {
        parts: fit.chunks(MAX_CORRECTIONS).map(<[_]>::to_vec).collect(),
        too_long: too_long.len(),
    }
}

/// The letters by which something is found, each with the place of the sign from which it comes: NFKC, small letters and no
/// spaces.
fn folded(text: &str) -> Vec<(char, Range<usize>)> {
    let mut letters = Vec::new();
    let mut signs = text.char_indices().peekable();
    while let Some((start, first)) = signs.next() {
        let mut end = start + first.len_utf8();
        while let Some((at, next)) = signs.next_if(|(_, next)| goes_with_the_one_before(*next)) {
            end = at + next.len_utf8();
        }
        let mut add = |letter: char| {
            let small = letter
                .to_lowercase()
                .filter(|letter| !letter.is_whitespace());
            letters.extend(small.map(|letter| (letter, start..end)));
        };
        let sign = &text[start..end];
        if is_plain(first) && sign.len() == first.len_utf8() {
            add(first);
        } else {
            // The first one leaves the marks of a narrow letter beside it.
            let sign = NSString::from_str(sign)
                .precomposedStringWithCompatibilityMapping()
                .precomposedStringWithCanonicalMapping();
            sign.to_string().chars().for_each(add);
        }
    }
    letters
}

/// The compatibility mapping leaves it as it is. Most letters are of this kind, and there are many in a transcript.
fn is_plain(letter: char) -> bool {
    matches!(letter, ' '..='~' | '、' | '。' | 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー' | '一'..='\u{9fff}')
}

/// A mark such as the dots of が, which can stand alone behind the letter, or a part of a Korean one.
fn goes_with_the_one_before(letter: char) -> bool {
    match letter {
        '\0'..='\u{2ff}' => false,
        letter if is_plain(letter) => false,
        // Those for the narrow letters are no marks for Unicode.
        '\u{ff9e}' | '\u{ff9f}' | '\u{1160}'..='\u{11ff}' => true,
        letter => NSCharacterSet::nonBaseCharacterSet().longCharacterIsMember(letter.into()),
    }
}

#[cfg(test)]
mod tests {
    use clowdermeet_protocol::{LineId, ParticipantId};

    use super::*;

    fn service(name: &str) -> TextService {
        TextService {
            name: name.into(),
            outside: true,
        }
    }

    fn here(service: TextService) -> TextService {
        TextService {
            outside: false,
            ..service
        }
    }

    fn services(speech: TextService, summary: Option<TextService>) -> TextServices {
        TextServices { speech, summary }
    }

    const BOTH: &str = "録画した音声、発言の文章、参加者の名前、ミーティングの名前は、発言録と要約を作るために、外部のサービス（話す、まとめる）へ送られることがあります。";
    const ONLY_AUDIO: &str = "録画した音声、参加者の名前、ミーティングの名前は、発言録を作るために、外部のサービス（話す）へ送られることがあります。";
    const ONLY_LINES: &str = "発言の文章、参加者の名前、ミーティングの名前は、要約を作るために、外部のサービス（まとめる）へ送られることがあります。";

    #[test]
    fn people_are_told_of_the_services_that_are_outside() {
        let (speech, summary) = (|| service("話す"), || service("まとめる"));
        for (services, expected) in [
            (None, None),
            (Some(services(speech(), Some(summary()))), Some(BOTH)),
            (Some(services(speech(), None)), Some(ONLY_AUDIO)),
            (
                Some(services(speech(), Some(here(summary())))),
                Some(ONLY_AUDIO),
            ),
            (
                Some(services(here(speech()), Some(summary()))),
                Some(ONLY_LINES),
            ),
            (Some(services(here(speech()), Some(here(summary())))), None),
            (Some(services(here(speech()), None)), None),
        ] {
            let told = told_sentence(services.as_ref());
            assert_eq!(told.as_deref(), expected, "{services:?}");
        }
    }

    #[test]
    fn whoever_makes_one_reads_where_it_goes() {
        let (speech, summary) = (service("話す"), service("まとめる"));
        let both = services(speech.clone(), Some(summary.clone()));
        assert_eq!(
            speech_use(&both),
            "話している部分の音声と、参加者の名前、ミーティングの名前、下の欄に書いた名前や用語を、話すへ送ります。"
        );
        assert_eq!(
            summary_use(&both).unwrap(),
            "発言の文章と、参加者の名前、ミーティングの名前、名前や用語を、まとめるへ送ります。"
        );
        // A service of this server is not named.
        let own = services(here(speech.clone()), Some(here(summary)));
        assert_eq!(speech_use(&own), "このサーバーの中で文章にします。");
        assert_eq!(summary_use(&own).unwrap(), "このサーバーの中で作ります。");
        assert_eq!(summary_use(&services(speech, None)), None);
    }

    #[test]
    fn whoever_makes_one_reads_that_not_everybody_was_told() {
        let (speech, summary) = (service("話す"), service("まとめる"));
        let both = services(speech.clone(), Some(summary.clone()));
        let told = |told_speech, told_summary| RecordingTexts {
            told_speech,
            told_summary,
            ..Default::default()
        };
        let read = |texts: &RecordingTexts, services: &TextServices| {
            (
                speech_untold(texts, services),
                lines_untold(texts, services),
            )
        };
        let (of_speech, of_lines) = (Some(ask::NOT_TOLD), Some(summary::NOT_TOLD));
        assert_eq!(read(&told(true, true), &both), (None, None));
        // Of each service by itself.
        assert_eq!(read(&told(false, true), &both), (of_speech, None));
        assert_eq!(read(&told(true, false), &both), (None, of_lines));
        assert_eq!(read(&told(false, false), &both), (of_speech, of_lines));
        // Nothing leaves this server, so there is nothing to tell.
        let own = services(here(speech.clone()), Some(here(summary)));
        assert_eq!(read(&told(false, false), &own), (None, None));
        let without_summary = services(speech, None);
        assert_eq!(
            read(&told(false, false), &without_summary),
            (of_speech, None)
        );
    }

    fn complete(lines: u32, has_holes: bool, making: Option<Making>) -> TranscriptState {
        TranscriptState::Complete {
            lines,
            has_holes,
            may_fill: false,
            making,
        }
    }

    /// Each state with what the host reads and can press, and the same for everybody else.
    #[test]
    fn the_row_of_each_state() {
        use RowButton::*;
        const FAILED: TranscriptState = TranscriptState::Failed {
            reason: TextFailure::Internal,
            again_at: None,
        };
        const NOT_MADE: MakingState = MakingState::Failed {
            reason: TextFailure::Internal,
            again_at: None,
        };
        type Row = (Option<&'static str>, &'static [RowButton]);
        const NOTHING: Row = (None, &[]);
        const LINES: Row = (Some("132件の発言"), &[Open, Save]);
        const SILENT: Row = (Some("話している声が見つかりませんでした"), &[Open]);
        const ONLY_HOLES: Row = (Some("一部を文章にできませんでした"), &[Open]);
        let beside = |whole, state| complete(132, false, Some(Making { whole, state }));
        let working = MakingState::Working { percent: 40 };
        let rows: [(TranscriptState, Row, Row); 14] = [
            (
                TranscriptState::None,
                (Some("まだ作っていません"), &[Make]),
                NOTHING,
            ),
            (
                TranscriptState::Waiting,
                (Some("順番を待っています"), &[Stop]),
                (Some("順番を待っています"), &[]),
            ),
            (
                TranscriptState::Working { percent: 40 },
                (Some("作っています… 40%"), &[Stop]),
                (Some("作っています… 40%"), &[]),
            ),
            (complete(132, false, None), LINES, LINES),
            (complete(132, true, None), LINES, LINES),
            (complete(0, false, None), SILENT, SILENT),
            (complete(0, true, None), ONLY_HOLES, ONLY_HOLES),
            (
                beside(true, MakingState::Waiting),
                (Some("作り直す順番を待っています"), &[Open, Stop, Save]),
                LINES,
            ),
            (
                beside(true, working),
                (Some("作り直しています… 40%"), &[Open, Stop, Save]),
                LINES,
            ),
            (
                beside(true, NOT_MADE),
                (Some("作り直せませんでした"), &[Open, Save]),
                LINES,
            ),
            (
                beside(false, MakingState::Waiting),
                (Some("順番を待っています"), &[Open, Stop, Save]),
                LINES,
            ),
            (
                beside(false, working),
                (
                    Some("抜けている部分を作っています… 40%"),
                    &[Open, Stop, Save],
                ),
                LINES,
            ),
            (beside(false, NOT_MADE), LINES, LINES),
            (FAILED, (Some("作れませんでした"), &[Open]), NOTHING),
        ];
        for (transcript, host, others) in rows {
            let texts = RecordingTexts {
                transcript,
                ..Default::default()
            };
            for (is_host, (text, buttons)) in [(true, host), (false, others)] {
                let row = row_text(&texts, is_host, true);
                assert_eq!(row.as_deref(), text, "{transcript:?}");
                assert_eq!(
                    row_buttons(&texts, is_host, true),
                    buttons,
                    "{transcript:?}"
                );
            }
        }
    }

    #[test]
    fn there_is_nothing_to_save_without_a_line() {
        use RowButton::*;
        let working = MakingState::Working { percent: 40 };
        let not_made = MakingState::Failed {
            reason: TextFailure::Internal,
            again_at: None,
        };
        for (state, is_host, expected) in [
            (working, true, &[Open, Stop][..]),
            (not_made, true, &[Open]),
            (working, false, &[Open]),
        ] {
            let whole = false;
            let texts = RecordingTexts {
                transcript: complete(0, true, Some(Making { whole, state })),
                ..Default::default()
            };
            assert_eq!(row_buttons(&texts, is_host, true), expected, "{state:?}");
        }
    }

    #[test]
    fn the_row_names_a_summary_that_is_there() {
        for (summary, expected) in [
            (SummaryState::None, "132件の発言"),
            (SummaryState::Working, "132件の発言"),
            (SummaryState::Complete, "要約と132件の発言"),
        ] {
            let texts = RecordingTexts {
                transcript: complete(132, false, None),
                summary,
                ..Default::default()
            };
            assert_eq!(row_text(&texts, false, true).as_deref(), Some(expected));
        }
    }

    /// Those from before can be opened there. Nobody is offered to make one.
    #[test]
    fn a_server_without_a_service_has_only_what_is_there() {
        let row = |transcript| {
            let texts = RecordingTexts {
                transcript,
                ..Default::default()
            };
            (
                row_text(&texts, true, false),
                row_buttons(&texts, true, false),
            )
        };
        assert_eq!(row(TranscriptState::None), (None, vec![]));
        let there = (
            Some("132件の発言".to_owned()),
            vec![RowButton::Open, RowButton::Save],
        );
        assert_eq!(row(complete(132, false, None)), there);
    }

    #[test]
    fn what_leads_on_from_a_failure() {
        use TextFailure::*;
        for (reasons, expected) in [
            (
                &[
                    ServiceRefused,
                    ServiceLimit,
                    ServiceUnavailable,
                    DailyLimit,
                    Declined,
                    Internal,
                ][..],
                Some(WayOn::Again),
            ),
            (&[ServiceChanged], Some(WayOn::Anew)),
            (&[NoService, FilesMissing, TooLong], None),
        ] {
            for reason in reasons {
                assert_eq!(way_on(*reason), expected, "{reason:?}");
            }
        }
    }

    #[test]
    fn every_reason_says_what_to_do() {
        use TextFailure::*;
        let both = services(service("話す"), Some(service("まとめる")));
        let say = |kind, reason| {
            let again = Some("12月29日　9:00");
            reason_text(kind, reason, Some(&both), false, again)
        };
        for (reason, of_transcript, of_summary) in [
            (
                ServiceRefused,
                "話すが、このサーバーの設定を受け付けませんでした。サーバーの管理者に連絡してください。",
                "まとめるが、このサーバーの設定を受け付けませんでした。サーバーの管理者に連絡してください。",
            ),
            (
                ServiceLimit,
                "話すの残高か利用枠が足りません。サーバーの管理者に連絡してください。",
                "まとめるの残高か利用枠が足りません。サーバーの管理者に連絡してください。",
            ),
            (
                ServiceUnavailable,
                "話すを利用できませんでした。しばらく待ってから、もう一度お試しください。",
                "まとめるを利用できませんでした。しばらく待ってから、もう一度お試しください。",
            ),
            (
                ServiceChanged,
                "このサーバーが使うサービスが変わったため、続きを作れません。新しく作ることはできます。",
                "このサーバーが使うサービスが変わったため、続きを作れません。新しく作ることはできます。",
            ),
            (
                NoService,
                "このミーティングでは、今は発言録を作れません。",
                "このミーティングでは、今は要約を作れません。",
            ),
            (
                DailyLimit,
                "このサーバーで1日に作れる量に達しました。12月29日　9:00を過ぎてから、もう一度お試しください。",
                "このサーバーで1日に作れる量に達しました。12月29日　9:00を過ぎてから、もう一度お試しください。",
            ),
            (
                FilesMissing,
                "この録画の音声ファイルが見つかりません。",
                "この録画の音声ファイルが見つかりません。",
            ),
            (
                TooLong,
                "発言録が長すぎるため、要約を作れません。",
                "発言録が長すぎるため、要約を作れません。",
            ),
            (
                Declined,
                "話すが、この内容の要約を断りました。",
                "まとめるが、この内容の要約を断りました。",
            ),
            (
                Internal,
                "サーバーで問題が起きました。もう一度お試しください。",
                "サーバーで問題が起きました。もう一度お試しください。",
            ),
        ] {
            assert_eq!(say(Kind::Transcript, reason), of_transcript);
            assert_eq!(say(Kind::Summary, reason), of_summary);
        }
        // A new day has begun.
        assert_eq!(
            reason_text(Kind::Transcript, DailyLimit, Some(&both), false, None),
            "このサーバーで1日に作れる量に達したため、途中で止まりました。もう一度お試しください。"
        );
        // There is none to name on a server that has none today.
        assert_eq!(
            reason_text(Kind::Transcript, ServiceLimit, None, false, None),
            "このミーティングでは、今は発言録を作れません。"
        );
        let only_speech = services(service("話す"), None);
        assert_eq!(
            reason_text(Kind::Summary, ServiceLimit, Some(&only_speech), false, None),
            "このミーティングでは、今は要約を作れません。"
        );
    }

    #[test]
    fn with_a_key_of_the_host_only_the_host_can_do_something() {
        use TextFailure::*;
        let both = services(service("話す"), Some(service("まとめる")));
        let texts = RecordingTexts {
            speech_by_host: true,
            ..Default::default()
        };
        assert!(Kind::Transcript.is_by_host(&texts) && !Kind::Summary.is_by_host(&texts));
        let own = |kind, reason| reason_text(kind, reason, Some(&both), true, None);
        assert_eq!(
            own(Kind::Transcript, ServiceRefused),
            "話すが、ホストの保存した API キーを受け付けませんでした。ホストが「設定」で確認してください。"
        );
        assert_eq!(
            own(Kind::Summary, ServiceLimit),
            "まとめるの残高か利用枠が足りません。API キーを保存したホストが、まとめるで確認してください。"
        );
        assert_eq!(
            own(Kind::Summary, ServiceChanged),
            "ホストが使うサービスが変わったため、続きを作れません。新しく作ることはできます。"
        );
        for reason in [ServiceUnavailable, NoService, Internal] {
            let of_server = reason_text(Kind::Transcript, reason, Some(&both), false, None);
            assert_eq!(own(Kind::Transcript, reason), of_server);
        }
    }

    #[test]
    fn a_time_that_is_past_is_not_said() {
        let (before, at) = (UnixMillis(1_766_966_400_000), UnixMillis(1_766_966_400_001));
        assert_eq!(again_text(Some(at), before), Some(date_and_time(at)));
        assert_eq!(again_text(Some(at), at), None);
        assert_eq!(again_text(None, before), None);
    }

    #[test]
    fn nobody_is_told_of_mails_here() {
        let too_often = |wait_seconds| refused(&Failure::TooOften { wait_seconds });
        assert_eq!(too_often(60), too_often_without_mail(Wait::Minute));
        assert_eq!(too_often(3600), too_often_without_mail(Wait::Hour));
        // Also if the server leaves out how long that is.
        assert_eq!(
            refused(&Failure::Refused(ErrorCode::TooOften)),
            too_often(0)
        );
        assert_eq!(
            refused(&Failure::Unreachable),
            Failure::Unreachable.to_string()
        );
    }

    fn person(id: &str) -> ParticipantId {
        ParticipantId(id.into())
    }

    #[test]
    fn holes_have_a_name_and_two_times() {
        let speakers = ["a", "b"].map(|id| Speaker {
            participant_id: person(id),
            display_name: format!("参加者{}", id.to_uppercase()),
        });
        let hole = |id, start_ms, end_ms| Hole {
            participant_id: person(id),
            start_ms,
            end_ms,
        };
        assert_eq!(holes_text(&[], &speakers), None);
        let one = [hole("a", 750_000, 1_025_000)];
        assert_eq!(
            holes_text(&one, &speakers).unwrap(),
            "次の部分は文章にできませんでした：参加者A 12:30〜17:05"
        );
        let two = [
            hole("a", 750_000, 1_025_000),
            hole("b", 2_410_999, 3_723_000),
        ];
        assert_eq!(
            holes_text(&two, &speakers).unwrap(),
            "次の部分は文章にできませんでした：参加者A 12:30〜17:05、参加者B 40:10〜1:02:03"
        );
    }

    #[test]
    fn a_time_can_be_seen_and_heard() {
        for (ms, seen, heard) in [
            (0, "0:00", "0秒から再生"),
            (3_999, "0:03", "3秒から再生"),
            (725_000, "12:05", "12分5秒から再生"),
            (3_723_000, "1:02:03", "1時間2分3秒から再生"),
        ] {
            assert_eq!((time(ms), play_from(ms)), (seen.into(), heard.into()));
        }
    }

    #[test]
    fn one_term_in_each_line() {
        let terms = terms_in(" 参加者A \n\n図鑑\r\n図鑑\nカエル の 声\n").unwrap();
        assert_eq!(terms, ["参加者A", "図鑑", "カエル の 声"]);
        assert_eq!(terms_in("").unwrap(), [""; 0]);
        let many: String = (0..81).map(|n| format!("用語{n}\n")).collect();
        for (typed, problem) in [
            (many.as_str(), "名前や用語は80個までです。"),
            (&"あ".repeat(51), "1つの言葉は50文字までです。"),
            (
                "a b c d e f",
                "1つの行に書ける単語は5つまでです。長いものは、行を分けてください。",
            ),
            ("a<b", r"名前や用語には < > { } [ ] \ を使えません。"),
        ] {
            assert_eq!(terms_in(typed).unwrap_err(), problem);
        }
    }

    #[test]
    fn a_name_stands_where_another_person_begins_and_every_minute() {
        let line = |(id, start_ms): (&str, u64)| TranscriptLine {
            participant_id: person(id),
            start_ms,
            end_ms: start_ms + 1000,
            ..said(0, "はい。")
        };
        let names = |lines: &[(&str, u64)]| {
            let lines: Vec<_> = lines.iter().copied().map(line).collect();
            begins_turn(&lines)
        };
        assert_eq!(names(&[]), [false; 0]);
        assert_eq!(
            names(&[("a", 0), ("a", 5_000), ("b", 6_000), ("a", 7_000)]),
            [true, false, true, true]
        );
        // A minute since the name stood there, and not since the last line.
        assert_eq!(
            names(&[("a", 0), ("a", 59_999), ("a", 60_000), ("a", 119_999)]),
            [true, false, true, false]
        );
    }

    /// What is marked, as text.
    fn marked<'a>(line: &'a str, sought: &str) -> Vec<&'a str> {
        let places = matches(line, sought).into_iter();
        places.map(|place| &line[place]).collect()
    }

    #[test]
    fn width_size_and_spaces_make_no_difference() {
        for (line, sought, found) in [
            ("田んぼのカエルの声", "カエル", &["カエル"][..]),
            ("カエルとカエル", "カエル", &["カエル", "カエル"]),
            ("田んぼの声", "カエル", &[]),
            // On either side.
            ("ｶｴﾙの声", "カエル", &["ｶｴﾙ"]),
            ("カエルの声", "ｶｴﾙ", &["カエル"]),
            ("ＡＢＣとabcとAbc", "aBC", &["ＡＢＣ", "abc", "Abc"]),
            ("１２月", "12", &["１２"]),
            // A letter and its marks are one, however they are written.
            ("ｶﾞｲﾄﾞとガイド", "ガイド", &["ｶﾞｲﾄﾞ", "ガイド"]),
            ("ﾌﾟﾛﾀﾞｸﾄの話", "プロダクト", &["ﾌﾟﾛﾀﾞｸﾄ"]),
            ("か\u{3099}っこう", "がっ", &["か\u{3099}っ"]),
            ("か\u{3099}っこう", "か", &[]),
            ("ﾊﾟﾝ", "ハ", &[]),
            // Within what was found, and within what is looked for.
            ("参加者 A です", "参加者A", &["参加者 A"]),
            ("参加者Aです", " 参加者\u{3000}A ", &["参加者A"]),
            // Kana of the other kind are other letters.
            ("田んぼのカエルの声", "かえる", &[]),
            // One sign for several letters is found as a whole, and once.
            ("㍻の年", "成", &["㍻"]),
            ("㍿と株式会社", "株式", &["㍿", "株式"]),
            ("㍿㍿", "会", &["㍿", "㍿"]),
            ("㌔㌔", "キロ", &["㌔", "㌔"]),
            // One after the other, and never over each other.
            ("ああああ", "ああ", &["ああ", "ああ"]),
            ("あああ", "ああ", &["ああ"]),
            ("(a.b) a+b", "a+b", &["a+b"]),
            ("🐸と🐸", "🐸", &["🐸", "🐸"]),
            ("𠮷田さん", "田", &["田"]),
            // Nothing to look for is nowhere.
            ("声", "", &[]),
            ("a b", " \u{3000}", &[]),
            ("", "声", &[]),
        ] {
            assert_eq!(marked(line, sought), found, "{sought} in {line}");
        }
    }

    #[test]
    fn what_was_found_is_replaced_and_nothing_else() {
        for (line, sought, by, expected) in [
            ("ｶｴﾙとカエル。", "カエル", "蛙", "蛙と蛙。"),
            ("参加者 A です", "参加者A", "参加者B", "参加者B です"),
            ("あああ", "ああ", "い", "いあ"),
            ("声", "カエル", "蛙", "声"),
            ("声", "", "蛙", "声"),
            ("カエル", "カエル", "$&$1", "$&$1"),
            // The new word can have the old one in it.
            ("カエルの声", "カエル", "カエルカエル", "カエルカエルの声"),
        ] {
            assert_eq!(replaced(line, sought, by), expected, "{sought} in {line}");
        }
    }

    fn said(id: u32, text: &str) -> TranscriptLine {
        TranscriptLine {
            id: LineId(id),
            participant_id: person("a"),
            start_ms: 0,
            end_ms: 1000,
            text: text.into(),
            corrected: false,
        }
    }

    #[test]
    fn a_word_is_replaced_in_every_line_that_has_it() {
        let lines = [
            said(1, "カエルの声"),
            said(2, "本の話"),
            said(3, "ｶｴﾙとカエル"),
            // Right already.
            said(4, "蛙"),
        ];
        let correction = |id, was: &str, text: &str| Correction {
            id: LineId(id),
            was: was.into(),
            text: text.into(),
        };
        let expected = Replacements {
            parts: vec![vec![
                correction(1, "カエルの声", "蛙の声"),
                correction(3, "ｶｴﾙとカエル", "蛙と蛙"),
            ]],
            too_long: 0,
        };
        assert_eq!(replacements(&lines, "カエル", "蛙"), expected);
        for sought in ["蛙", "鳥", ""] {
            let nothing = Replacements::default();
            assert_eq!(replacements(&lines, sought, "蛙"), nothing, "{sought}");
        }
    }

    #[test]
    fn a_line_stays_as_short_as_the_server_takes_it() {
        let line = |id, length: usize| said(id, &format!("🐸{}", "あ".repeat(length - 1)));
        let lines = [line(1, 499), line(2, 500)];
        let Replacements { parts, too_long } = replacements(&lines, "🐸", "🐸🐸");
        assert_eq!((parts.len(), parts[0].len(), too_long), (1, 1, 1));
        assert_eq!(parts[0][0].id, LineId(1));
    }

    #[test]
    fn the_server_gets_200_lines_at_a_time() {
        let lines: Vec<_> = (0..401).map(|id| said(id, "カエル")).collect();
        let parts = replacements(&lines, "カエル", "蛙").parts;
        assert_eq!(
            parts.iter().map(Vec::len).collect::<Vec<_>>(),
            [200, 200, 1]
        );
        let ids = parts.concat().into_iter().map(|line| line.id.0);
        assert!(ids.eq(0..401));
    }

    /// Otherwise a letter would be looked for as another one than the system makes of it.
    #[test]
    fn plain_letters_are_as_the_system_has_them() {
        let plain: Vec<char> = ('\0'..='\u{ffff}').filter(|c| is_plain(*c)).collect();
        assert!(plain.len() > 20_000);
        for letters in plain.chunks(1000) {
            let letters: String = letters.iter().collect();
            let system = NSString::from_str(&letters).precomposedStringWithCompatibilityMapping();
            assert_eq!(system.to_string(), letters);
        }
    }
}
