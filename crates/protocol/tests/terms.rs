//! The rules for names and special words. The web client has the same rules, and its tests the same cases.

use clowdermeet_protocol::*;

fn clean(typed: &[&str]) -> Result<Vec<String>, TermsProblem> {
    let typed: Vec<String> = typed.iter().map(|term| (*term).to_owned()).collect();
    clean_terms(&typed)
}

#[test]
fn terms_are_trimmed_and_each_is_there_once() {
    for (typed, expected) in [
        (&[][..], &[][..]),
        (&["", "  ", "\u{3000}", "\t"], &[]),
        (&[" 参加者A ", "\u{3000}図鑑\u{3000}"], &["参加者A", "図鑑"]),
        // In the order in which they were typed. Letters of another size are another term.
        (&["b", "a", " b", "B"], &["b", "a", "B"]),
        // Whatever stands between two words, also a line break.
        (
            &["a  b", "a\tb", "a\nb", "a\u{3000}b", "a\r\nc"],
            &["a b", "a c"],
        ),
    ] {
        assert_eq!(clean(typed).unwrap(), expected, "{typed:?}");
    }
}

/// Otherwise somebody would have two terms that look the same, or one that nobody sees.
#[test]
fn what_nobody_can_see_is_no_part_of_a_term() {
    for (typed, expected) in [
        (&["田\u{200b}んぼ", "田んぼ"][..], &["田んぼ"][..]),
        (
            &["\u{202e}gnp.exe", "\u{feff}図\u{ad}鑑"],
            &["gnp.exe", "図鑑"],
        ),
        (&["A\u{e0041}\u{e0042}"], &["A"]),
        (&["\u{200b}\u{200d}", "\u{3164}", "\u{fe0f}"], &[]),
        (&["図鑑\u{2028}", "a\u{2029}b"], &["図鑑", "a b"]),
        // These belong to the letters before them.
        (
            &["葛\u{e0100}飾", "👩\u{200d}👧"],
            &["葛\u{e0100}飾", "👩\u{200d}👧"],
        ),
    ] {
        assert_eq!(clean(typed).unwrap(), expected, "{typed:?}");
    }
    // Nor do they count.
    let long = "あ".repeat(50) + "\u{200b}";
    assert_eq!(clean(&[&long]).unwrap(), ["あ".repeat(50)]);
}

#[test]
fn up_to_80_terms() {
    let terms = |count| (0..count).map(|n| format!("用語{n}")).collect::<Vec<_>>();
    assert_eq!(clean_terms(&terms(80)).unwrap(), terms(80));
    assert_eq!(clean_terms(&terms(81)), Err(TermsProblem::TooMany));
    // Those that are left out do not count.
    let mut typed = terms(80);
    typed.extend(terms(80));
    typed.push(" ".to_owned());
    assert_eq!(clean_terms(&typed).unwrap(), terms(80));
}

/// Letters and not bytes: a Japanese one has three.
#[test]
fn a_term_has_up_to_50_letters() {
    for letter in ["a", "あ", "𠮷", "🐸"] {
        let term = letter.repeat(50);
        assert_eq!(clean(&[&term]).unwrap(), [term.as_str()]);
        assert_eq!(clean(&[&format!(" {term} ")]).unwrap(), [term.as_str()]);
        let long = letter.repeat(51);
        assert_eq!(clean(&["a", &long]), Err(TermsProblem::TooLong), "{letter}");
    }
}

#[test]
fn a_term_has_up_to_five_words() {
    assert_eq!(clean(&["a b c d e"]).unwrap(), ["a b c d e"]);
    assert_eq!(clean(&["a b c d e f"]), Err(TermsProblem::TooManyWords));
    let wide = "あ\u{3000}い\u{3000}う\u{3000}え\u{3000}お\u{3000}か";
    assert_eq!(clean(&[wide]), Err(TermsProblem::TooManyWords));
}

#[test]
fn some_signs_cannot_be_in_a_term() {
    for sign in ["<", ">", "{", "}", "[", "]", "\\", "\0", "\u{1b}", "\u{7f}"] {
        for term in [sign.to_owned(), format!("a{sign}b")] {
            let cleaned = clean(&["a", &term]);
            assert_eq!(cleaned, Err(TermsProblem::WrongSign), "{term:?}");
        }
    }
    let others = [
        "C++",
        "a&b",
        "(仮)",
        "「題名」",
        "＜全角＞",
        "a/b",
        "\"a\"",
        "#1",
    ];
    assert_eq!(clean(&others).unwrap(), others);
}

/// A client says one thing at a time, and the server the same one.
#[test]
fn the_first_problem_counts() {
    let long = "a ".repeat(60) + "<";
    let mut typed: Vec<String> = (0..80).map(|n| n.to_string()).collect();
    typed.push(long);
    assert_eq!(clean_terms(&typed), Err(TermsProblem::TooMany));
    assert_eq!(clean_terms(&typed[1..]), Err(TermsProblem::TooLong));
    assert_eq!(clean(&["a b c d e <"]), Err(TermsProblem::TooManyWords));
}

/// They stand in answers of the server, for whoever looks into a client.
#[test]
fn a_problem_says_what_the_rule_is() {
    for (problem, said) in [
        (TermsProblem::TooMany, "there can be 80 terms at most"),
        (TermsProblem::TooLong, "a term has 50 letters at most"),
        (TermsProblem::TooManyWords, "a term has 5 words at most"),
        (
            TermsProblem::WrongSign,
            "a term cannot have < > { } [ ] \\ in it",
        ),
    ] {
        assert_eq!(problem.to_string(), said);
    }
}
