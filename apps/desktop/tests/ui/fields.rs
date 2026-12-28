//! The two fields for longer texts by themselves: one of several lines, and one line that wraps.

use clowdermeet_desktop::ui::button::{Button, Skin};
use clowdermeet_desktop::ui::field::{Changed, LineEvent, LinesField, LongLine};
use gpui_kit::component::input::{Enter, Escape, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{Bounds, ClipboardItem, Context, Pixels, TestAppContext, div};

use super::*;

/// Both, one below the other, and a button at the end.
struct Form {
    lines: Entity<LinesField>,
    line: Entity<LongLine>,
    /// What the fields say to whoever has made them, and which keys go on to what stands around them.
    heard: Vec<&'static str>,
}

const MOST: usize = 100;

impl Form {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let lines = LinesField::new("lines", "名前や用語", "1行に1つ", MOST, "", window, cx);
        let line = LongLine::new("line", "発言", "長い一行", MOST, "", window, cx);
        cx.subscribe(&lines, |this, _, _: &Changed, _| {
            this.heard.push("lines changed")
        })
        .detach();
        cx.subscribe(&line, |this, _, event, _| {
            this.heard.push(match event {
                LineEvent::Changed => "line changed",
                LineEvent::Send => "send",
                LineEvent::GiveUp => "give up",
            });
        })
        .detach();
        Self {
            lines,
            line,
            heard: Vec::new(),
        }
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .on_action(cx.listener(|this, _: &Enter, _, _| this.heard.push("return outside")))
            .on_action(cx.listener(|this, _: &Escape, _, _| this.heard.push("escape outside")))
            .child(self.lines.clone())
            .child(self.line.clone())
            .child(Button::new("after", "次へ", Skin::NORMAL).child("次へ"))
    }
}

struct Opened {
    window: AnyWindowHandle,
    form: Entity<Form>,
    lines: Entity<TextareaState>,
    line: Entity<TextareaState>,
}

/// 300 points wide, so that some 30 letters stand beside each other.
fn open_form(cx: &mut TestAppContext) -> Opened {
    let (window, form) = open(cx, |window, cx| cx.new(|cx| Form::new(window, cx)));
    cx.simulate_window_resize(window, size(px(300.), px(800.)));
    let (lines, line) = form.read_with(cx, |form, cx| {
        let (lines, line) = (form.lines.read(cx), form.line.read(cx));
        (lines.input().clone(), line.input().clone())
    });
    Opened {
        window,
        form,
        lines,
        line,
    }
}

fn heard(cx: &mut TestAppContext, form: &Entity<Form>) -> Vec<&'static str> {
    form.update(cx, |form, _| std::mem::take(&mut form.heard))
}

fn bounds(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> Bounds<Pixels> {
    is_shown(cx, window, id);
    cx.update_window(window, |_, window, _| window.find(id).bounds())
        .unwrap()
}

/// `a` and then, as the letters come: `あ`, `あm`, `あま` and so on, up to the kana of the whole word. The space key makes
/// two clauses of it, and another candidate is taken for the second one.
fn compose(cx: &mut TestAppContext, window: AnyWindowHandle, input: &Entity<TextareaState>) {
    with_ime(cx, window, input, |ime, cx| {
        for kana in ["ず", "ずk", "ずか", "ずかん", "ずかんの", "ずかんのはなし"]
        {
            let end = kana.chars().count();
            ime.compose_text(None, kana, Some(end..end), cx);
        }
        ime.compose_text(None, "図鑑の話", Some(0..3), cx);
        ime.compose_text(None, "図鑑の話", Some(3..4), cx);
        ime.compose_text(None, "図鑑の放し", Some(3..5), cx);
        ime.compose_text(None, "図鑑の話", Some(3..4), cx);
        assert_eq!(ime.selected_text_range(cx).unwrap().range.len(), 1);
    });
}

#[gpui_kit::test]
fn a_word_is_composed_in_a_field_of_several_lines(cx: &mut TestAppContext) {
    let Opened {
        window,
        form,
        lines,
        ..
    } = open_form(cx);
    click(cx, window, "lines");
    assert!(has_focus(cx, window, "lines"));
    compose(cx, window, &lines);
    // Normally the input method keeps this Return to itself. This is one that it hands back.
    press(cx, window, "enter");
    assert_eq!(text(cx, &lines), "図鑑の話");
    assert_eq!(heard(cx, &form), [""; 0], "it is not finished");
    with_ime(cx, window, &lines, |ime, cx| {
        assert_eq!(ime.marked_text_range(cx), Some(0..4));
        ime.commit_text("図鑑の話", cx);
        assert_eq!(ime.marked_text_range(cx), None);
    });
    assert_eq!(text(cx, &lines), "図鑑の話");
    assert_eq!(heard(cx, &form), ["lines changed"]);

    // Now it is a Return, and the next word comes below.
    press(cx, window, "enter");
    compose(cx, window, &lines);
    with_ime(cx, window, &lines, |ime, cx| {
        assert_eq!(ime.marked_text_range(cx), Some(5..9));
        ime.commit_text("カエル", cx);
    });
    assert_eq!(value(cx, window, "lines"), "図鑑の話\nカエル");
    // Giving a word up leaves what stood there.
    with_ime(cx, window, &lines, |ime, cx| {
        ime.compose_text(None, "のこえ", Some(3..3), cx);
        ime.compose_text(None, "", None, cx);
    });
    assert_eq!(text(cx, &lines), "図鑑の話\nカエル");
    assert!(!heard(cx, &form).contains(&"return outside"));
}

#[gpui_kit::test]
fn a_word_is_composed_in_a_line_that_wraps(cx: &mut TestAppContext) {
    let Opened {
        window, form, line, ..
    } = open_form(cx);
    click(cx, window, "line");
    assert!(has_focus(cx, window, "line"));
    compose(cx, window, &line);
    for key in ["enter", "shift-enter", "cmd-enter"] {
        press(cx, window, key);
        assert_eq!(text(cx, &line), "図鑑の話", "{key}");
    }
    assert_eq!(heard(cx, &form), [""; 0], "it is not finished");
    with_ime(cx, window, &line, |ime, cx| {
        assert_eq!(ime.marked_text_range(cx), Some(0..4));
        ime.commit_text("図鑑の話", cx);
    });
    assert_eq!(heard(cx, &form), ["line changed"]);

    // There is no second line, whatever stands on the key.
    for key in ["enter", "shift-enter", "cmd-enter"] {
        press(cx, window, key);
        assert_eq!(heard(cx, &form), ["send"], "{key}");
    }
    assert_eq!(value(cx, window, "line"), "図鑑の話");
}

/// Within a sentence, as somebody corrects one.
#[gpui_kit::test]
fn a_word_in_the_middle_is_replaced(cx: &mut TestAppContext) {
    let Opened { window, line, .. } = open_form(cx);
    click(cx, window, "line");
    type_text(cx, window, "帰るの声が大きいです。");
    press(cx, window, "home");
    press(cx, window, "shift-right");
    press(cx, window, "shift-right");
    with_ime(cx, window, &line, |ime, cx| {
        ime.compose_text(None, "かえる", Some(3..3), cx);
        ime.compose_text(None, "カエル", Some(0..3), cx);
        assert_eq!(ime.marked_text_range(cx), Some(0..3));
        ime.commit_text("カエル", cx);
    });
    assert_eq!(text(cx, &line), "カエルの声が大きいです。");
}

/// Only the row in which it stands, also where the clause goes on in the next one.
#[gpui_kit::test]
fn the_clause_is_marked_in_each_row(cx: &mut TestAppContext) {
    let Opened { window, line, .. } = open_form(cx);
    click(cx, window, "line");
    let marks = |cx: &mut TestAppContext| -> Vec<Bounds<Pixels>> {
        is_shown(cx, window, "line");
        cx.update_window(window, |_, window, _| {
            let quads = window.painted_quads().into_iter();
            let scale = window.scale_factor();
            let bounds = quads.map(|quad| quad.bounds.map(|side| px(side.0 / scale)));
            bounds.filter(|one| one.size.height == px(2.)).collect()
        })
        .unwrap()
    };
    assert_eq!(marks(cx), []);
    // Half of the clause stands in the second row.
    let field = bounds(cx, window, "line");
    let letters = (0..MOST).find(|letters| {
        with_ime(cx, window, &line, |ime, cx| {
            ime.compose_text(None, &"あ".repeat(*letters), Some(0..0), cx);
        });
        bounds(cx, window, "line").size.height > field.size.height
    });
    let in_a_row = letters.expect("it wraps") - 1;
    with_ime(cx, window, &line, |ime, cx| {
        let clause = in_a_row - 2..in_a_row + 3;
        ime.compose_text(None, &"あ".repeat(in_a_row + 5), Some(clause), cx);
    });
    let marks = marks(cx);
    let [first, second] = &marks[..] else {
        panic!("{marks:?}");
    };
    let letter = second.size.width / 3.;
    assert!((first.size.width - letter * 2.).abs() < px(1.), "{marks:?}");
    assert!(second.left() < first.left() && second.top() > first.bottom());
    let field = bounds(cx, window, "line");
    assert!(first.right() <= field.right() && second.bottom() <= field.bottom());
}

#[gpui_kit::test]
fn a_line_break_that_was_pasted_becomes_a_space(cx: &mut TestAppContext) {
    let Opened {
        window,
        form,
        lines,
        line,
    } = open_form(cx);
    let copied = ClipboardItem::new_string("カエルの\n声が\r\n大きい".into());
    cx.write_to_clipboard(copied);
    click(cx, window, "line");
    type_text(cx, window, "です。");
    press(cx, window, "home");
    press(cx, window, "cmd-v");
    assert_eq!(text(cx, &line), "カエルの 声が 大きいです。");
    // The next letter comes right behind it.
    type_text(cx, window, "ん");
    assert_eq!(text(cx, &line), "カエルの 声が 大きいんです。");
    assert!(!heard(cx, &form).contains(&"send"));

    click(cx, window, "lines");
    press(cx, window, "cmd-v");
    assert_eq!(text(cx, &lines).lines().count(), 3);
}

#[gpui_kit::test]
fn a_line_is_not_longer_than_the_server_takes(cx: &mut TestAppContext) {
    let Opened { window, line, .. } = open_form(cx);
    click(cx, window, "line");
    type_text(cx, window, "声");
    press(cx, window, "home");
    type_text(cx, window, &"🐸".repeat(MOST + 5));
    // The end of what was typed goes, and not what stood there before.
    assert_eq!(text(cx, &line), "🐸".repeat(MOST - 1) + "声");
    // An unfinished word may be longer.
    with_ime(cx, window, &line, |ime, cx| {
        ime.compose_text(None, "かえる", Some(3..3), cx);
    });
    assert_eq!(text(cx, &line).chars().count(), MOST + 3);
    with_ime(cx, window, &line, |ime, cx| ime.commit_text("蛙", cx));
    assert_eq!(text(cx, &line).chars().count(), MOST);
}

/// A field takes very long for a text like a book, and nothing of it could be used.
#[gpui_kit::test]
fn what_has_no_room_is_not_pasted(cx: &mut TestAppContext) {
    let Opened {
        window,
        form,
        lines,
        line,
    } = open_form(cx);
    for (id, input) in [("line", &line), ("lines", &lines)] {
        type_into(cx, window, id, "カエルの声");
        press(cx, window, "home");
        press(cx, window, "shift-right");
        heard(cx, &form);
        let copied = ClipboardItem::new_string("🐸".repeat(200_000));
        cx.write_to_clipboard(copied);
        press(cx, window, "cmd-v");
        // What was selected makes room, and what stood around it stays.
        let full = "🐸".repeat(MOST - 4) + "エルの声";
        assert_eq!(text(cx, input), full, "{id}");
        assert_eq!(heard(cx, &form).len(), 1, "{id}");
        press(cx, window, "cmd-v");
        assert_eq!(text(cx, input), full, "{id}");
        press(cx, window, "cmd-z");
        assert_eq!(text(cx, input), "カエルの声", "{id}");
        // The next letter comes to the place where the last one was.
        press(cx, window, "cmd-shift-z");
        press(cx, window, "backspace");
        type_text(cx, window, "図図");
        let full = "🐸".repeat(MOST - 5) + "図エルの声";
        assert_eq!(text(cx, input), full, "{id}");
    }
}

#[gpui_kit::test]
fn escape_does_one_thing_at_a_time(cx: &mut TestAppContext) {
    let Opened {
        window,
        form,
        lines,
        line,
    } = open_form(cx);
    // The other one stands in a dialog, which closes.
    for (id, input, then) in [
        ("line", &line, "give up"),
        ("lines", &lines, "escape outside"),
    ] {
        type_into(cx, window, id, "図鑑");
        heard(cx, &form);
        super::compose(cx, window, input, "カエル");
        assert_eq!(text(cx, input), "図鑑カエル", "{id}");
        // It only gives up the word.
        press(cx, window, "escape");
        assert!(!is_composing(cx, window, input), "{id}");
        assert_eq!(text(cx, input), "図鑑", "{id}");
        assert_eq!(heard(cx, &form), [""; 0], "{id}");
        press(cx, window, "escape");
        assert_eq!(heard(cx, &form), [then], "{id}");
        assert_eq!(text(cx, input), "図鑑", "{id}");
    }
}

#[gpui_kit::test]
fn tab_leads_out_of_both(cx: &mut TestAppContext) {
    let Opened { window, lines, .. } = open_form(cx);
    click(cx, window, "lines");
    type_text(cx, window, "カエル");
    for id in ["line", "after"] {
        press(cx, window, "tab");
        assert!(has_focus(cx, window, id), "{id}");
    }
    for id in ["line", "lines"] {
        press(cx, window, "shift-tab");
        assert!(has_focus(cx, window, id), "{id}");
    }
    assert_eq!(text(cx, &lines), "カエル");
}

#[gpui_kit::test]
fn both_are_as_high_as_what_stands_in_them(cx: &mut TestAppContext) {
    let Opened { window, .. } = open_form(cx);
    let mut heights = |id: &'static str, typed: &str| {
        type_into(cx, window, id, typed);
        bounds(cx, window, id).size.height
    };
    let one = heights("line", "カエル");
    let two = heights("line", &"カエル".repeat(14));
    let more = heights("line", &"カエル".repeat(28));
    assert!(one < two && two < more, "{one} {two} {more}");
    assert_eq!(heights("line", "カエル"), one);

    let few = heights("lines", "カエル");
    assert_eq!(heights("lines", "1\n2\n3\n4\n5"), few);
    let six = heights("lines", "1\n2\n3\n4\n5\n6");
    assert_eq!(six - few, two - one, "a line more");
    let many = heights("lines", &"カエル\n".repeat(12));
    assert_eq!(heights("lines", &"カエル\n".repeat(50)), many);
}

#[gpui_kit::test]
fn a_problem_stands_at_its_field(cx: &mut TestAppContext) {
    let Opened { window, form, .. } = open_form(cx);
    let (lines, line) = form.read_with(cx, |form, _| (form.lines.clone(), form.line.clone()));
    lines.update(cx, |lines, cx| {
        lines.show_problem(Some("多すぎます。".into()), cx)
    });
    line.update(cx, |line, cx| {
        line.show_problem(Some("先に直しました。".into()), cx)
    });
    for (id, of, words) in [
        ("lines-problem", "lines", "多すぎます。"),
        ("line-problem", "line", "先に直しました。"),
    ] {
        assert_eq!(label(cx, window, id).as_deref(), Some(words));
        let (problem, field) = (bounds(cx, window, id), bounds(cx, window, of));
        // Below what is wrong, and above what is typed instead of it.
        assert_eq!(problem.top() > field.top(), of == "lines", "{of}");
    }
    let hint = label(cx, window, "lines-hint");
    assert_eq!(hint.as_deref(), Some("1行に1つ"));
    assert!(bounds(cx, window, "lines-hint").top() > bounds(cx, window, "lines-problem").top());
    line.update(cx, |line, cx| line.show_problem(None, cx));
    assert!(!is_shown(cx, window, "line-problem"));
}

/// Whoever goes on with a text writes at its end.
#[gpui_kit::test]
fn the_keyboard_goes_behind_what_stands_there(cx: &mut TestAppContext) {
    let (window, line) = open(cx, |window, cx| {
        LongLine::new("line", "発言", "", MOST, "カエル", window, cx)
    });
    cx.update_window(window, |_, window, cx| {
        line.update(cx, |line, cx| line.focus(window, cx));
    })
    .unwrap();
    type_text(cx, window, "の声");
    assert_eq!(value(cx, window, "line"), "カエルの声");
}
