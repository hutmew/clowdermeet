//! The text file that people save, and the way back from it for the command `summary-test`.
//!
//! People keep these files, and somebody may have a program that reads them. So the form stays as it is.

use anyhow::Context;
use clowdermeet_protocol::unseen::breaks_a_line;
use clowdermeet_protocol::{ParticipantId, Summary, Transcript, UnixMillis};

use super::summary::Talk;

/// Windows programs take a file for UTF-8 if it begins with this.
const MARK: char = '\u{feff}';
const HELPER: &str = "この発言録と要約は AI が作ったもので、間違いがあることがあります。";
/// The last part of the file.
const LINES: &str = "■ 発言録";
/// Between a name and what was said.
const COLON: char = '：';

/// The whole transcript with its summary. `utc_offset` is how many minutes the clock of whoever saves it is ahead of UTC.
pub fn text_of(transcript: &Transcript, utc_offset: i32) -> String {
    let recording = &transcript.recording;
    let length_ms = recording.ended_at.0.saturating_sub(recording.started_at.0);
    let date = Date::of(recording.started_at, utc_offset);
    let title = one_line(&transcript.room_title);
    let mut text = format!(
        "{MARK}{title}\n{}（{}）\n{HELPER}\n",
        date.in_words(),
        in_words(length_ms)
    );

    let mut part = |heading: &str, entries: Vec<String>| {
        if !entries.is_empty() {
            text += &format!("\n{heading}\n{}\n", entries.join("\n"));
        }
    };
    if let Some(summary) = &transcript.summary {
        for (heading, entries) in parts_of(summary) {
            part(heading, entries);
        }
    }
    let name_of = |id: &ParticipantId| {
        let speaker = transcript
            .speakers
            .iter()
            .find(|speaker| speaker.participant_id == *id);
        speaker.map_or_else(String::new, |speaker| name(&speaker.display_name))
    };
    let holes = transcript.holes.iter().map(|hole| {
        let (start, end) = (clock(hole.start_ms), clock(hole.end_ms));
        format!("{} {start}〜{end}", name_of(&hole.participant_id))
    });
    part("■ 文章にできなかった部分", holes.collect());
    let lines = transcript.lines.iter().map(|line| {
        let name = name_of(&line.participant_id);
        format!(
            "[{}] {name}{COLON}{}",
            clock(line.start_ms),
            one_line(&line.text)
        )
    });
    part(LINES, lines.collect());
    text
}

fn parts_of(summary: &Summary) -> [(&'static str, Vec<String>); 5] {
    let after = |start_ms: Option<u64>| {
        start_ms.map_or_else(String::new, |start_ms| format!(" [{}]", clock(start_ms)))
    };
    let mut overview = Vec::new();
    if summary.outdated {
        overview.push("（今の発言録より前の要約です）".to_owned());
    }
    if !summary.overview.is_empty() {
        overview.push(one_line(&summary.overview));
    }
    let topics = summary.topics.iter().map(|topic| {
        let time = topic
            .start_ms
            .map(|start_ms| format!("[{}] ", clock(start_ms)));
        let title = one_line(&topic.title);
        format!(
            "{}{title}\n　{}",
            time.unwrap_or_default(),
            one_line(&topic.text)
        )
    });
    let mentions = summary.mentions.iter().map(|mention| {
        let (name, note) = (name(&mention.name), one_line(&mention.note));
        format!("・{name}{COLON}{note}{}", after(mention.start_ms))
    });
    let decisions = summary
        .decisions
        .iter()
        .map(|decision| format!("・{}{}", one_line(&decision.text), after(decision.start_ms)));
    let actions = summary.actions.iter().map(|action| {
        let who = action.who.as_ref().map(|who| name(who) + "：");
        let text = one_line(&action.text);
        format!(
            "・{}{text}{}",
            who.unwrap_or_default(),
            after(action.start_ms)
        )
    });
    [
        ("■ 要約", overview),
        ("■ 話したこと", topics.collect()),
        ("■ 話に出てきたもの", mentions.collect()),
        ("■ 決定事項", decisions.collect()),
        ("■ 次のアクション", actions.collect()),
    ]
}

/// Such as `transcript-20261228-2105.txt`.
pub fn name_of(started_at: UnixMillis, utc_offset: i32) -> String {
    let Date {
        year,
        month,
        day,
        hour,
        minute,
    } = Date::of(started_at, utc_offset);
    format!("transcript-{year}{month:02}{day:02}-{hour:02}{minute:02}.txt")
}

/// The title, the length and the lines of a file that `text_of` has made. It has no terms. An error says where something
/// is wrong and not what stands there.
pub fn talk_in(text: &str) -> anyhow::Result<Talk> {
    let all: Vec<&str> = text.strip_prefix(MARK).unwrap_or(text).lines().collect();
    // Nothing behind this heading looks like it, whatever people have said. Before it a summary could.
    let heading = all.iter().rposition(|line| *line == LINES);
    let heading = heading.context("the file has no part 発言録, so it is no saved transcript")?;
    let length = all.get(1).filter(|_| heading > 1);
    let length_ms = length.and_then(|line| length_in(line));
    let length_ms = length_ms.context("the second line does not say how long the recording is")?;

    let mut lines = Vec::new();
    for (number, line) in all.iter().enumerate().skip(heading + 1) {
        // Behind the last one there may be empty ones, from whatever program has changed the file.
        if !line.is_empty() {
            let line = line_in(line).with_context(|| {
                format!("line {} is not in the form [12:05] name：text", number + 1)
            })?;
            lines.push(line);
        }
    }
    Ok(Talk {
        title: all[0].to_owned(),
        length_ms,
        terms: Vec::new(),
        lines,
    })
}

/// Who, when and what.
fn line_in(line: &str) -> Option<(String, u64, String)> {
    let (time, rest) = line.strip_prefix('[')?.split_once("] ")?;
    let (name, text) = rest.split_once(COLON)?;
    let numbers = time
        .split(':')
        .map(|n| n.parse::<u32>().ok().map(u64::from));
    let numbers: Option<Vec<u64>> = numbers.collect();
    let seconds = match numbers?[..] {
        [minutes, seconds] => minutes * 60 + seconds,
        [hours, minutes, seconds] => (hours * 60 + minutes) * 60 + seconds,
        _ => return None,
    };
    Some((name.to_owned(), seconds * 1_000, text.to_owned()))
}

/// Out of 2026年12月28日 21:05（1時間2分3秒）.
fn length_in(line: &str) -> Option<u64> {
    let (_, mut rest) = line.strip_suffix('）')?.rsplit_once('（')?;
    let mut seconds = 0;
    for (unit, length) in [("時間", 3_600), ("分", 60), ("秒", 1)] {
        if let Some((number, behind)) = rest.split_once(unit) {
            seconds += u64::from(number.parse::<u32>().ok()?) * length;
            rest = behind;
        }
    }
    rest.is_empty().then_some(seconds * 1_000)
}

/// As 1時間2分3秒, 2分3秒 or 3秒.
fn in_words(ms: u64) -> String {
    let seconds = ms / 1_000;
    let (hours, minutes) = (seconds / 3_600, seconds / 60 % 60);
    let mut text = String::new();
    if hours > 0 {
        text += &format!("{hours}時間");
    }
    if seconds >= 60 {
        text += &format!("{minutes}分");
    }
    text + &format!("{}秒", seconds % 60)
}

/// As 12:05, and from one hour on as 1:02:03.
fn clock(ms: u64) -> String {
    let seconds = ms / 1_000;
    let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes:02}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// Whoever reads the file goes by its lines.
fn one_line(text: &str) -> String {
    text.replace("\r\n", " ").replace(breaks_a_line, " ")
}

/// The first ：behind it is where it ends.
fn name(text: &str) -> String {
    one_line(text).replace(COLON, ":")
}

/// By the clock of whoever saves the file.
struct Date {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
}

impl Date {
    fn of(at: UnixMillis, utc_offset: i32) -> Self {
        let minutes = (at.0 / 60_000) as i64 + i64::from(utc_offset);
        let (days, minute) = (minutes.div_euclid(24 * 60), minutes.rem_euclid(24 * 60));
        // A year that begins with March has its odd day at its end, and its months have the same lengths in every year.
        // Counted from 0000-03-01, which is 719,468 days before 1970. After 400 years everything repeats.
        let days = days + 719_468;
        let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
        let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
        let day = day - (365 * year + year / 4 - year / 100);
        let month = (5 * day + 2) / 153;
        let is_next_year = month >= 10;
        Self {
            year: era * 400 + year + i64::from(is_next_year),
            month: if is_next_year { month - 9 } else { month + 3 },
            day: day - (153 * month + 2) / 5 + 1,
            hour: minute / 60,
            minute: minute % 60,
        }
    }

    /// As 2026年12月28日 21:05.
    fn in_words(&self) -> String {
        let Self {
            year,
            month,
            day,
            hour,
            minute,
        } = self;
        format!("{year}年{month}月{day}日 {hour}:{minute:02}")
    }
}

#[cfg(test)]
mod tests {
    use clowdermeet_protocol::{
        Decision, Hole, LineId, Mention, NextAction, RecordedVideo, RecordingId, RecordingSummary,
        RecordingTexts, Speaker, Topic, TranscriptLine,
    };

    use super::*;

    /// 2026-12-28 12:05 in UTC.
    const STARTED: UnixMillis = UnixMillis(1_798_459_500_000);
    const JAPAN: i32 = 9 * 60;

    fn line(id: u32, who: &str, start_ms: u64, text: &str) -> TranscriptLine {
        TranscriptLine {
            id: LineId(id),
            participant_id: ParticipantId(who.into()),
            start_ms,
            end_ms: start_ms + 1_000,
            text: text.into(),
            corrected: false,
        }
    }

    /// With lines and nothing else.
    fn plain() -> Transcript {
        let speaker = |id: &str, name: &str| Speaker {
            participant_id: ParticipantId(id.into()),
            display_name: name.into(),
        };
        Transcript {
            room_title: "プロダクトデザイン定例".into(),
            recording: RecordingSummary {
                id: RecordingId("one".into()),
                video: RecordedVideo::None,
                started_at: STARTED,
                ended_at: UnixMillis(STARTED.0 + 3_723_900),
                interrupted: false,
                files: vec![],
                texts: RecordingTexts::default(),
            },
            text_services: None,
            terms: vec![],
            speakers: vec![speaker("a", "参加者A"), speaker("b", "参加者B")],
            lines: vec![
                line(2, "a", 3_999, "こんばんは。"),
                line(1, "b", 5_000, "こんばんは。"),
            ],
            holes: vec![],
            summary: None,
        }
    }

    fn with_everything() -> Transcript {
        let mut transcript = plain();
        transcript.holes = vec![Hole {
            participant_id: ParticipantId("a".into()),
            start_ms: 750_000,
            end_ms: 1_025_000,
        }];
        transcript.summary = Some(Summary {
            made_at: UnixMillis(STARTED.0 + 9_000_000),
            outdated: false,
            overview: "参加者Aと参加者Bが、田んぼのカエルの声と、最近読んだ本について話した。"
                .into(),
            topics: vec![
                Topic {
                    title: "自己紹介".into(),
                    text: "参加者Bが初めて出演し、普段の仕事を紹介した。".into(),
                    start_ms: Some(3_999),
                },
                Topic {
                    title: "カエルの声".into(),
                    text: "夜になると眠れないほど大きいという話。".into(),
                    start_ms: Some(725_000),
                },
            ],
            mentions: vec![Mention {
                name: "田んぼの生き物図鑑".into(),
                note: "参加者Bが子どものころに読んだ本".into(),
                start_ms: Some(760_000),
            }],
            decisions: vec![Decision {
                text: "次回は1月8日に集まる".into(),
                start_ms: Some(3_500_000),
            }],
            actions: vec![NextAction {
                text: "本の写真を送る".into(),
                who: Some("参加者A".into()),
                start_ms: Some(3_542_000),
            }],
        });
        transcript
    }

    #[test]
    fn a_file_with_everything_in_it() {
        let expected = "\u{feff}プロダクトデザイン定例
2026年12月28日 21:05（1時間2分3秒）
この発言録と要約は AI が作ったもので、間違いがあることがあります。

■ 要約
参加者Aと参加者Bが、田んぼのカエルの声と、最近読んだ本について話した。

■ 話したこと
[00:03] 自己紹介
　参加者Bが初めて出演し、普段の仕事を紹介した。
[12:05] カエルの声
　夜になると眠れないほど大きいという話。

■ 話に出てきたもの
・田んぼの生き物図鑑：参加者Bが子どものころに読んだ本 [12:40]

■ 決定事項
・次回は1月8日に集まる [58:20]

■ 次のアクション
・参加者A：本の写真を送る [59:02]

■ 文章にできなかった部分
参加者A 12:30〜17:05

■ 発言録
[00:03] 参加者A：こんばんは。
[00:05] 参加者B：こんばんは。
";
        assert_eq!(text_of(&with_everything(), JAPAN), expected);
    }

    #[test]
    fn a_part_without_content_has_no_heading() {
        let head = "\u{feff}プロダクトデザイン定例
2026年12月28日 21:05（1時間2分3秒）
この発言録と要約は AI が作ったもので、間違いがあることがあります。
";
        let lines = "
■ 発言録
[00:03] 参加者A：こんばんは。
[00:05] 参加者B：こんばんは。
";
        let mut transcript = plain();
        assert_eq!(text_of(&transcript, JAPAN), format!("{head}{lines}"));
        transcript.lines.clear();
        assert_eq!(text_of(&transcript, JAPAN), head);
    }

    #[test]
    fn what_the_summary_does_not_know_is_not_there() {
        let mut transcript = with_everything();
        let summary = transcript.summary.as_mut().unwrap();
        summary.outdated = true;
        summary.topics.truncate(1);
        summary.topics[0].start_ms = None;
        summary.mentions[0].start_ms = None;
        summary.decisions.clear();
        summary.actions[0].start_ms = None;
        summary.actions[0].who = None;
        let text = text_of(&transcript, JAPAN);
        let expected = "
■ 要約
（今の発言録より前の要約です）
参加者Aと参加者Bが、田んぼのカエルの声と、最近読んだ本について話した。

■ 話したこと
自己紹介
　参加者Bが初めて出演し、普段の仕事を紹介した。

■ 話に出てきたもの
・田んぼの生き物図鑑：参加者Bが子どものころに読んだ本

■ 次のアクション
・本の写真を送る

■ 文章にできなかった部分
";
        assert!(text.contains(expected), "{text}");
    }

    #[test]
    fn the_time_is_that_of_whoever_saves_it() {
        let transcript = plain();
        let at = |utc_offset| {
            let text = text_of(&transcript, utc_offset);
            let date = text.lines().nth(1).unwrap().split('（').next().unwrap();
            (date.to_owned(), name_of(STARTED, utc_offset))
        };
        let expected = |date: &str, name: &str| (date.to_owned(), format!("transcript-{name}.txt"));
        assert_eq!(at(0), expected("2026年12月28日 12:05", "20261228-1205"));
        assert_eq!(at(JAPAN), expected("2026年12月28日 21:05", "20261228-2105"));
        assert_eq!(at(840), expected("2026年12月29日 2:05", "20261229-0205"));
        assert_eq!(at(-210), expected("2026年12月28日 8:35", "20261228-0835"));
        assert_eq!(at(-840), expected("2026年12月27日 22:05", "20261227-2205"));
    }

    #[test]
    fn dates_are_those_of_the_calendar() {
        // Every day from 1970 on, counted as people do it.
        let mut days = 0;
        for year in 1970..2405 {
            let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let february = if is_leap { 29 } else { 28 };
            let months = [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            for (month, length) in (1..).zip(months) {
                for day in 1..=length {
                    let date = Date::of(UnixMillis(days * 86_400_000), 0);
                    assert_eq!((date.year, date.month, date.day), (year, month, day));
                    days += 1;
                }
            }
        }
        // Behind UTC the first hours of 1970 are still in the year before.
        assert_eq!(name_of(UnixMillis(0), -1), "transcript-19691231-2359.txt");
    }

    #[test]
    fn lengths_are_written_as_in_the_clients() {
        let lengths = [
            (0, "0秒", "00:00"),
            (59_999, "59秒", "00:59"),
            (60_000, "1分0秒", "01:00"),
            (3_599_999, "59分59秒", "59:59"),
            (3_600_000, "1時間0分0秒", "1:00:00"),
            (45_296_000, "12時間34分56秒", "12:34:56"),
        ];
        for (ms, words, digits) in lengths {
            assert_eq!((&*in_words(ms), &*clock(ms)), (words, digits));
            assert_eq!(length_in(&format!("（{words}）")), Some(ms / 1_000 * 1_000));
        }
    }

    #[test]
    fn there_and_back() {
        let mut transcript = with_everything();
        transcript
            .lines
            .push(line(3, "b", 3_661_500, "2つ：「あ」と [00:01] 参加者A：い"));
        let talk = talk_in(&text_of(&transcript, JAPAN)).unwrap();
        assert_eq!(talk.title, "プロダクトデザイン定例");
        assert_eq!(talk.length_ms, 3_723_000);
        assert_eq!(talk.terms, [""; 0]);
        let said = |name: &str, ms, text: &str| (name.to_owned(), ms, text.to_owned());
        assert_eq!(
            talk.lines,
            [
                said("参加者A", 3_000, "こんばんは。"),
                said("参加者B", 5_000, "こんばんは。"),
                said("参加者B", 3_661_000, "2つ：「あ」と [00:01] 参加者A：い"),
            ]
        );
    }

    /// Whoever chooses such a name, or such words, does not get lines into the file that nobody has said.
    #[test]
    fn nobody_writes_lines_for_others() {
        let mut transcript = with_everything();
        let fake = "あ\r\n■ 発言録\n[00:01] 参加者B：嘘\u{2028}う";
        transcript.room_title = fake.into();
        transcript.speakers[0].display_name = fake.into();
        transcript.lines[1].text = fake.into();
        let summary = transcript.summary.as_mut().unwrap();
        summary.overview = LINES.into();
        summary.topics[0].title = fake.into();
        summary.topics[0].text = fake.into();
        summary.mentions[0].name = fake.into();
        summary.mentions[0].note = fake.into();
        summary.decisions[0].text = fake.into();
        summary.actions[0].text = fake.into();
        summary.actions[0].who = Some(fake.into());

        let text = text_of(&transcript, JAPAN);
        assert_eq!(
            text.lines().count(),
            text_of(&with_everything(), JAPAN).lines().count()
        );
        assert!(!text.contains(['\r', '\u{2028}']));
        let talk = talk_in(&text).unwrap();
        assert_eq!(talk.title, "あ ■ 発言録 [00:01] 参加者B：嘘 う");
        let first = ("あ ■ 発言録 [00:01] 参加者B:嘘 う", "こんばんは。");
        let second = ("参加者B", "あ ■ 発言録 [00:01] 参加者B：嘘 う");
        let lines = talk.lines.iter().map(|(name, _, text)| (&**name, &**text));
        assert_eq!(lines.collect::<Vec<_>>(), [first, second]);
    }

    #[test]
    fn a_file_that_went_through_an_editor_can_still_be_read() {
        let text = text_of(&plain(), JAPAN);
        let talk = talk_in(&text).unwrap();
        let without_mark = text.trim_start_matches(MARK);
        let of_windows = text.replace('\n', "\r\n") + "\r\n";
        for changed in [without_mark, &of_windows] {
            assert!(talk_in(changed).unwrap() == talk);
        }
    }

    #[test]
    fn whatever_is_no_saved_transcript_is_refused() {
        let text = text_of(&plain(), JAPAN);
        let without_lines = text.split(LINES).next().unwrap();
        let without_length = text.replace("（1時間2分3秒）", "");
        let with_a_note = text.clone() + "letmein\n";
        let with_a_time = text.clone() + "[letmein] 参加者A：はい\n";
        let too_late = text.clone() + "[18446744073709551615:00] 参加者A：はい\n";
        for wrong in [
            "",
            "letmein",
            "■ 発言録",
            "あ\n■ 発言録",
            without_lines,
            &without_length,
            &with_a_note,
            &with_a_time,
            &too_late,
        ] {
            let error = format!("{:#}", talk_in(wrong).unwrap_err());
            // The command prints it, and what was said has no place there.
            assert!(!error.contains("letmein"), "{error}");
        }
    }
}
