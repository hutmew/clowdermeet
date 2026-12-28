//! Signs of Unicode that nobody can see. With some of them a text reads like another one, and in a file that goes by its
//! lines two of them begin a new line. The web client has the same rules for the terms, in `logic/transcript.ts`.

/// What Unicode calls Bidi_Control. With one of these a name can read like another one that has other letters.
pub fn turns_text_around(c: char) -> bool {
    matches!(
        c,
        '\u{61C}' | '\u{200E}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// What Unicode calls default ignorable, and the braille letter without a dot.
pub fn shows_nothing(c: char) -> bool {
    matches!(
        c,
        '\u{AD}'
            | '\u{34F}'
            | '\u{61C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// Whether somebody sees nothing where this text stands.
pub fn is_unseen(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() || shows_nothing(c))
}

/// Those that only turn a text around or stand between two letters, and the tags, with which a whole text can hide behind
/// a letter: without them the flags of England, Scotland and Wales are plain black ones. The others belong to a letter:
/// they join two of them, or choose one of its forms.
fn is_useless(c: char) -> bool {
    turns_text_around(c)
        || matches!(
            c,
            '\u{AD}'
                | '\u{200B}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

/// The text without them.
pub fn without_useless_signs(text: &str) -> String {
    text.chars().filter(|c| !is_useless(*c)).collect()
}

/// Whether a line can end here, for a program or for somebody who reads it. All control characters count.
pub fn breaks_a_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// The text without useless signs, and with one space where a line ends or a control character stands. Empty if nothing
/// is left that somebody could see.
pub fn on_one_line(text: &str) -> String {
    let text = without_useless_signs(text);
    let parts = text.split(breaks_a_line).map(str::trim);
    let parts: Vec<&str> = parts.filter(|part| !is_unseen(part)).collect();
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_on_one_line_reads_the_way_it_is_written() {
        for (text, expected) in [
            (" 参加者A ", "参加者A"),
            ("一\r\n\n 二\u{2028}\u{2029}三\u{0}四\t", "一 二 三 四"),
            ("\u{202E}B者加参\u{202C}", "B者加参"),
            ("参\u{200B}加\u{AD}者\u{2060}\u{FEFF}", "参加者"),
            // Tags, which say "AB" to a program alone.
            ("参加者\u{E0041}\u{E0042}", "参加者"),
            // These are seen by what they do to the letter before them.
            (
                "葛\u{E0100} 👩\u{200D}👧 ❤\u{FE0F}",
                "葛\u{E0100} 👩\u{200D}👧 ❤\u{FE0F}",
            ),
            ("می\u{200C}خواهم", "می\u{200C}خواهم"),
            ("", ""),
            ("\u{3164} \u{200B}\u{2028}\u{2800}\u{FE0F}\n", ""),
        ] {
            assert_eq!(on_one_line(text), expected, "{text:?}");
            assert_eq!(is_unseen(text), expected.is_empty(), "{text:?}");
        }
    }
}
