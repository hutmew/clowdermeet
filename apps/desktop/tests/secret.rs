//! The field for passwords as far as it can be tried without macOS: who gets which one, what gets in, what the keys mean
//! and when other programs miss their keys. `examples/password_native` goes through the real one.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use clowdermeet_desktop::call::{Colour, Equipment};
use clowdermeet_desktop::ui::outside::Outside;
use clowdermeet_desktop::ui::secret::input::{SecureInput, Signal};
use clowdermeet_desktop::ui::secret::system::{Answer, answer};
use clowdermeet_desktop::ui::secret::{Secrets, Word, without_control};
use reqwest::Url;

/// The other tests always have the field that gpui draws, so nothing else would tell.
#[test]
fn whoever_sits_in_front_of_the_app_never_gets_the_drawn_field() {
    let server = Url::parse("https://meet.example.com").unwrap();
    let quiet = Equipment::Synthetic(Colour::default());
    let mac = Outside::of_this_mac(&server, quiet, None);
    assert!(matches!(
        mac.secrets,
        Secrets::System | Secrets::InTheBrowser
    ));
    let nobody = Outside::in_background(quiet, None);
    assert_eq!(nobody.secrets, Secrets::Drawn);
}

const SIGNALS: [Signal; 7] = [
    Signal::Editor(true),
    Signal::Editor(false),
    Signal::Window(true),
    Signal::Window(false),
    Signal::App(true),
    Signal::App(false),
    Signal::Closing,
];

/// Everything that can happen to a field, in every order, the same twice and news about what is so already included.
#[test]
fn other_programs_miss_their_keys_only_while_somebody_types_into_the_field() {
    const STEPS: u32 = 6;
    for order in 0..SIGNALS.len().pow(STEPS) {
        let mut rest = order;
        let signals: Vec<_> = (0..STEPS)
            .map(|_| {
                let signal = SIGNALS[rest % SIGNALS.len()];
                rest /= SIGNALS.len();
                signal
            })
            .collect();

        let switched = Rc::new(RefCell::new(Vec::new()));
        let mut input = SecureInput::new({
            let switched = switched.clone();
            move |on| switched.borrow_mut().push(on)
        });
        let (mut editor, mut window, mut app) = (false, false, false);
        for signal in &signals {
            input.hear(*signal);
            match *signal {
                Signal::Editor(has_keys) => editor = has_keys,
                Signal::Window(has_keys) => window = has_keys,
                Signal::App(has_keys) => app = has_keys,
                Signal::Closing => (editor, window) = (false, false),
            }
            let is_on = switched.borrow().last() == Some(&true);
            assert_eq!(is_on, editor && window && app, "{signals:?}");
        }
        drop(input);
        // macOS counts, so on and off have to come in turn, and off has the last word.
        let switched = switched.borrow();
        let in_turn = switched.chunks(2).all(|pair| pair == [true, false]);
        assert!(in_turn, "{signals:?}: {switched:?}");
    }
}

#[test]
fn nothing_gets_in_that_nobody_can_see_in_a_line() {
    let lines = ['\u{2028}', '\u{2029}'];
    for letter in ('\0'..='\u{ffff}').filter(|letter| letter.is_control() || lines.contains(letter))
    {
        assert_eq!(without_control(&format!("a{letter}b{letter}")), "ab");
    }
    assert_eq!(without_control("from a terminal\r\n"), "from a terminal");
    // Everything else is a password that works on the web too.
    for kept in ["", " a b ", "合言葉　ー", "e\u{301}", "\u{200b}"] {
        assert!(matches!(without_control(kept), Cow::Borrowed(same) if same == kept));
    }
}

/// The names are those that macOS gives to its commands. A key can have another one on every Mac.
#[test]
fn the_field_never_hears_of_a_command_that_would_end_the_typing() {
    let meanings = [
        ("insertNewline:", Word::Send),
        ("insertLineBreak:", Word::Send),
        ("insertNewlineIgnoringFieldEditor:", Word::Send),
        ("insertTab:", Word::Next),
        ("selectNextKeyView:", Word::Next),
        ("insertBacktab:", Word::Previous),
        ("selectPreviousKeyView:", Word::Previous),
        ("cancelOperation:", Word::Leave),
    ];
    for (command, word) in meanings {
        assert_eq!(answer(command), Answer::Means(word), "{command}");
    }
    for command in [
        "insertTabIgnoringFieldEditor:",
        "insertParagraphSeparator:",
        "insertContainerBreak:",
        "complete:",
    ] {
        assert_eq!(answer(command), Answer::Nothing, "{command}");
    }
    for command in [
        "deleteBackward:",
        "deleteWordBackward:",
        "moveLeft:",
        "moveToEndOfLineAndModifySelection:",
        "selectAll:",
        "transpose:",
    ] {
        assert_eq!(answer(command), Answer::TheField, "{command}");
    }
}
