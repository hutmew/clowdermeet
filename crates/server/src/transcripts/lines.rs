//! From words to lines, the same for every service.
//!
//! A line is what somebody says without a break, but not much more than a sentence of it. So what the other one says in
//! between stands beside the sentence to which it belongs, and not a minute further down.
//!
//! No word is taken out, and none is made up to fill a gap. Letters are counted as characters, signs and spaces too.

use std::fmt;

use clowdermeet_protocol::unseen::{breaks_a_line, shows_nothing, without_useless_signs};

use super::cutting::Placed;

/// After such a pause a new line begins, however short the last one is.
const PAUSE_MS: u64 = 1_000;
/// From so many letters on a line ends with its sentence.
const SENTENCE: usize = 40;
/// From so many on it ends at a comma or a short pause too.
const LONG: usize = 120;
const SHORT_PAUSE_MS: u64 = 300;
/// It never has more.
const LONGEST: usize = 200;

/// What becomes a `protocol::TranscriptLine`.
#[derive(Clone, PartialEq, Eq)]
pub struct Line {
    /// Milliseconds since the recording began.
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// What was said stays out of every log.
impl fmt::Debug for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Line({} to {} ms)", self.start_ms, self.end_ms)
    }
}

/// The lines of one parcel. A line without a letter is none.
pub fn lines(words: &[Placed]) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for word in with_their_signs(words).into_iter().flat_map(take_apart) {
        match lines.last_mut() {
            Some(line) if !ends_before(line, &word) => {
                line.text.push_str(&word.text);
                line.end_ms = line.end_ms.max(word.end_ms);
            }
            _ => lines.push(word),
        }
    }
    let lines = lines.into_iter().map(|line| Line {
        text: line.text.trim().to_owned(),
        ..line
    });
    lines.filter(|line| has_letter(&line.text)).collect()
}

fn has_letter(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_alphanumeric() && !shows_nothing(c))
}

fn letters(text: &str) -> usize {
    text.trim().chars().count()
}

/// Whether a new line begins with this word.
fn ends_before(line: &Line, next: &Line) -> bool {
    let pause = next.start_ms.saturating_sub(line.end_ms);
    let length = letters(&line.text);
    let with_next = letters(&format!("{}{}", line.text, next.text));
    pause >= PAUSE_MS
        || length >= SENTENCE && ends_sentence(&line.text, &next.text)
        || length >= LONG && (pause >= SHORT_PAUSE_MS || ends_with_comma(&line.text))
        || with_next > LONGEST
}

/// The signs and spaces behind the last letter.
fn last_signs(text: &str) -> &str {
    let without = text.trim_end_matches(|c: char| !c.is_alphanumeric());
    &text[without.len()..]
}

/// Also if a bracket is closed after it.
fn ends_sentence(text: &str, next: &str) -> bool {
    let signs = last_signs(text);
    // As in 2.5 or example.com.
    let is_inside_a_word = signs == "." && next.starts_with(|c: char| c.is_ascii_alphanumeric());
    signs.contains(['。', '？', '！', '?', '!', '.', '．']) && !is_inside_a_word
}

fn ends_with_comma(text: &str) -> bool {
    last_signs(text).contains('、')
}

/// Each word with the signs and spaces that come before the next one. They have times of their own at some services, but
/// a pause goes from one word to the next, whatever stands between them.
fn with_their_signs(words: &[Placed]) -> Vec<Line> {
    let mut whole: Vec<Line> = Vec::new();
    let mut before_all = String::new();
    for word in words {
        // The database takes no zeros, and a line has no line breaks in it and nothing that hides something.
        let text = without_useless_signs(&word.text).replace(breaks_a_line, " ");
        match whole.last_mut() {
            _ if has_letter(&text) => whole.push(Line {
                start_ms: word.start_ms,
                end_ms: word.end_ms.max(word.start_ms),
                text: std::mem::take(&mut before_all) + &text,
            }),
            Some(last) => last.text.push_str(&text),
            None => before_all.push_str(&text),
        }
    }
    whole
}

/// Some services give several sentences as one word. So a word is cut wherever a line may end inside it, and also where
/// it is longer than a line by itself. What does not become the end of a line is put together again.
fn take_apart(word: Line) -> Vec<Line> {
    // The place of each cut, and how many letters are before it.
    let mut cuts = vec![(0, 0)];
    let mut letters = 0;
    for (at, c) in word.text.char_indices() {
        let (before, rest) = word.text.split_at(at);
        let may_end =
            c.is_alphanumeric() && (ends_sentence(before, rest) || ends_with_comma(before));
        let since_last = letters - cuts[cuts.len() - 1].1;
        if may_end || since_last == LONGEST {
            cuts.push((at, letters));
        }
        letters += 1;
    }
    cuts.push((word.text.len(), letters));

    // Nobody knows when each letter was said, so they all get the same share of the time.
    let length = word.end_ms - word.start_ms;
    let when = |before: usize| word.start_ms + length * before as u64 / letters.max(1) as u64;
    let parts = cuts.windows(2).map(|part| {
        let [(first, before), (end, before_end)] = [part[0], part[1]];
        Line {
            start_ms: when(before),
            end_ms: when(before_end),
            text: word.text[first..end].to_owned(),
        }
    });
    parts.collect()
}

#[cfg(test)]
mod tests {
    use super::super::cutting::{Piece, place};
    use super::super::speech::Word;
    use super::*;

    fn word(text: &str, start_ms: u64, end_ms: u64) -> Placed {
        Placed {
            text: text.to_owned(),
            start_ms,
            end_ms,
        }
    }

    /// One after the other without a pause, each 100 ms long.
    fn at_once<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<Placed> {
        let words = (0..).zip(texts);
        words
            .map(|(n, text)| word(text, n * 100, n * 100 + 100))
            .collect()
    }

    fn texts(words: &[Placed]) -> Vec<String> {
        lines(words).into_iter().map(|line| line.text).collect()
    }

    fn line(text: &str, start_ms: u64, end_ms: u64) -> Line {
        Line {
            text: text.to_owned(),
            start_ms,
            end_ms,
        }
    }

    #[test]
    fn a_second_of_silence_ends_a_line() {
        let with_pause = |ms: u64| {
            let words = [
                word("はい", 5_000, 5_400),
                word("うん", 5_400 + ms, 6_000 + ms),
            ];
            lines(&words)
        };
        assert_eq!(with_pause(999), [line("はいうん", 5_000, 6_999)]);
        assert_eq!(
            with_pause(1_000),
            [line("はい", 5_000, 5_400), line("うん", 6_400, 7_000)]
        );
    }

    /// At some services what stands between two words lasts as long as the pause.
    #[test]
    fn a_pause_goes_from_word_to_word() {
        let words = [
            word("はい", 0, 400),
            word("。", 400, 1_500),
            word(" ", 1_500, 3_000),
            word("うん", 3_000, 3_200),
        ];
        assert_eq!(
            lines(&words),
            [line("はい。", 0, 400), line("うん", 3_000, 3_200)]
        );
    }

    #[test]
    fn a_long_line_ends_with_its_sentence() {
        for sign in [
            "。", "？", "！", "?", "!", ".", "．", "！？", "…。", "。」", "。👍", "? ",
        ] {
            let first = "あ".repeat(39) + sign;
            assert_eq!(
                texts(&at_once([&*first, "い"])),
                [first.trim(), "い"],
                "{sign}"
            );
            // The same if the sign is a word of its own.
            let apart = at_once([&*"あ".repeat(39), sign, "い"]);
            assert_eq!(texts(&apart), [first.trim(), "い"], "{sign}");
            // One letter less.
            let rest = 39 - sign.trim().chars().count();
            let short = "あ".repeat(rest) + sign;
            assert_eq!(texts(&at_once([&*short, "い"])), [short + "い"], "{sign}");
        }
        for sign in ["", "、", "…", "」"] {
            let first = "あ".repeat(60) + sign;
            assert_eq!(texts(&at_once([&*first, "い"])), [first + "い"], "{sign}");
        }
    }

    #[test]
    fn a_dot_inside_a_word_ends_nothing() {
        let before = "あ".repeat(50);
        for (one, other) in [("2.", "5"), ("example.", "com"), ("v1.", "2です")] {
            let whole = format!("{before}{one}{other}");
            assert_eq!(texts(&at_once([&*whole])), [&*whole]);
            assert_eq!(texts(&at_once([&*before, one, other])), [&*whole]);
        }
        let spoken = at_once([&*before, "OK.", " ", "Next"]);
        assert_eq!(texts(&spoken), [format!("{before}OK."), "Next".into()]);
    }

    #[test]
    fn a_very_long_line_ends_at_a_comma_or_a_short_pause() {
        let with_comma = |letters| texts(&at_once([&*("あ".repeat(letters) + "、"), "い"])).len();
        assert_eq!((with_comma(118), with_comma(119)), (1, 2));
        let with_pause = |letters, ms: u64| {
            let next = word("い", 100 + ms, 200 + ms);
            lines(&[word(&"あ".repeat(letters), 0, 100), next]).len()
        };
        assert_eq!((with_pause(119, 300), with_pause(120, 300)), (1, 2));
        assert_eq!(with_pause(120, 299), 1);
    }

    #[test]
    fn no_line_has_more_than_two_hundred_letters() {
        // 28 words of 7 letters are 196, and the next one goes to the next line as a whole.
        let words = vec!["ひとつの言葉。"; 60].join("").replace('。', "は");
        let words: Vec<String> = words
            .chars()
            .collect::<Vec<_>>()
            .chunks(7)
            .map(|letters| letters.iter().collect())
            .collect();
        let found = texts(&at_once(words.iter().map(String::as_str)));
        let lengths: Vec<_> = found.iter().map(|line| line.chars().count()).collect();
        assert_eq!(lengths, [196, 196, 28]);
        assert_eq!(found.concat(), words.concat());
        // To the last letter.
        let with = |letters| texts(&at_once([&*"あ".repeat(190), &*"い".repeat(letters)])).len();
        assert_eq!((with(10), with(11)), (1, 2));
    }

    #[test]
    fn a_word_that_is_longer_than_a_line_is_cut() {
        for letters in ["あ", "👍あ", "あ👍", "aあ👍é"] {
            let long: String = letters.chars().cycle().take(1_000).collect();
            let found = lines(&[word(&long, 10_000, 20_000)]);
            let expected = (0..5).map(|n: usize| {
                let text = long.chars().skip(n * 200).take(200).collect::<String>();
                let start_ms = 10_000 + 2_000 * n as u64;
                line(&text, start_ms, start_ms + 2_000)
            });
            assert_eq!(found, expected.collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_sign_that_does_not_fit_goes_to_the_next_line_if_there_is_one() {
        let long = "あ".repeat(200);
        let with_sign = format!("{long}。");
        assert_eq!(texts(&at_once([&*with_sign, "い"])), [&*long, "。い"]);
        assert_eq!(texts(&at_once([&*with_sign])), [&*long]);
    }

    #[test]
    fn a_word_with_several_sentences_is_taken_apart() {
        let sentence =
            "きのうの夜は田んぼのカエルの声がとても大きくて、なかなか眠れなかったんですよ。";
        let count = sentence.chars().count() as u64;
        assert_eq!(count, 39);
        // 78 letters are enough after the second one, and the fourth ends the rest.
        let all = word(&sentence.repeat(4), 0, 4 * count * 100);
        let two = sentence.repeat(2);
        assert_eq!(
            lines(&[all]),
            [
                line(&two, 0, 2 * count * 100),
                line(&two, 2 * count * 100, 4 * count * 100)
            ]
        );
        let clause = "あ".repeat(59) + "、";
        let long = word(&clause.repeat(3), 0, 1_800);
        assert_eq!(
            lines(&[long]),
            [
                line(&clause.repeat(2), 0, 1_200),
                line(&clause, 1_200, 1_800)
            ]
        );
    }

    #[test]
    fn a_line_without_a_letter_is_none() {
        assert_eq!(lines(&[]), []);
        for signs in ["", " ", "。", "…、？", "♪♪", "👍"] {
            assert_eq!(texts(&at_once([signs])), [""; 0], "{signs}");
            // They stay where somebody has said something.
            let around = at_once([signs, "うん", signs]);
            let whole = format!("{signs}うん{signs}");
            assert_eq!(texts(&around), [whole.trim()]);
        }
        for letters in ["あ", "ー", "7", "７", "w", "笑"] {
            assert_eq!(texts(&at_once([letters])), [letters]);
        }
    }

    /// The database refuses a zero, and nothing would ever be written of such a transcript.
    #[test]
    fn there_are_no_line_breaks_and_no_zeros_in_a_line() {
        assert_eq!(texts(&at_once(["あ\0い\n", "\n", "う\r"])), ["あ い  う"]);
        assert_eq!(
            texts(&at_once(["あ\u{2028}い\u{2029}", "う"])),
            ["あ い う"]
        );
    }

    #[test]
    fn what_nobody_can_see_does_not_get_into_a_line() {
        let hidden = at_once(["\u{feff}参加者", "\u{202e}A\u{200b}", "\u{2060}です"]);
        assert_eq!(texts(&hidden), ["参加者Aです"]);
        // Unicode counts this one as a letter.
        assert!(lines(&at_once(["\u{3164}"])).is_empty());
        // These belong to the letters before them.
        let whole = "葛\u{e0100}飾と👩\u{200d}👧";
        assert_eq!(texts(&at_once([whole])), [whole]);
    }

    #[test]
    fn nobody_sees_what_was_said_in_debug_output() {
        assert_eq!(
            format!("{:?}", line("カエル", 100, 900)),
            "Line(100 to 900 ms)"
        );
    }

    #[test]
    fn nothing_is_taken_out_and_nothing_is_made_up() {
        let some = [
            "えーと",
            "、",
            "あの",
            "。",
            "👍",
            "カエル",
            "！？",
            "API",
            " ",
            "2.5",
            "「",
            "うん",
            "」",
            "…",
        ];
        let mut number = 7_u64;
        let mut at = 0;
        let words = (0..5_000).map(|_| {
            number = number
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let start = at + [0, 0, 0, 0, 100, 350, 1_200][(number >> 40) as usize % 7];
            at = start + 80;
            word(some[(number >> 33) as usize % some.len()], start, at)
        });
        let words: Vec<Placed> = words.collect();
        let lines = lines(&words);
        let letters = |text: &str| text.replace(' ', "");
        let said: String = words.iter().map(|word| letters(&word.text)).collect();
        let written: String = lines.iter().map(|line| letters(&line.text)).collect();
        assert!(said == written);
        assert!(lines.is_sorted_by(|one, next| one.end_ms <= next.start_ms));
        for line in &lines {
            assert!(line.start_ms <= line.end_ms);
            assert!((1..=LONGEST).contains(&line.text.chars().count()));
        }
    }

    /// What a service says about times may be wrong, but never so that a line ends before it begins or lies outside of
    /// what was sent.
    #[test]
    fn odd_times_do_no_harm() {
        // In the parcel from 0 to 2000 and from 2600 to 4600.
        let pieces = [(480_000, 576_000), (960_000, 1_056_000)].map(Piece::from);
        let said = [
            ("そう", 0, 500),
            // With an end before its start.
            ("です", 900, 200),
            // In the pause, nearer to the second piece.
            ("ね", 2_300, 2_500),
            ("はい", 2_600, 3_000),
            // Behind the end.
            ("では", 9_000, 9_500),
        ];
        let words = said.map(|(text, start_ms, end_ms)| Word {
            text: text.to_owned(),
            start_ms,
            end_ms,
        });
        assert_eq!(
            lines(&place(words.to_vec(), &pieces)),
            [
                line("そうです", 10_000, 10_900),
                line("ねはい", 20_000, 20_400),
                line("では", 22_000, 22_000),
            ]
        );
        // The same without `place`.
        let backwards = [word("そう", 900, 200), word("です", 100, 50)];
        assert_eq!(lines(&backwards), [line("そうです", 900, 900)]);
    }
}
