//! Does to the real window what a Japanese input method does: calls the NSTextInputClient methods of
//! gpui's view and sends a real Return key event. No input method is involved, so this shows that
//! gpui and our form keep to the protocol, not how a particular input method behaves.
//!
//! Like `clowdermeet-desktop --background` it never shows its window and never becomes the active app. The
//! picture is drawn for the file only.
//!
//!     cargo run -p clowdermeet-desktop --example ime_native -- PICTURE.png

use std::time::Duration;

use clowdermeet_desktop::call::{Colour, Equipment};
use clowdermeet_desktop::ui::Prefill;
use clowdermeet_desktop::ui::outside::Outside;
use clowdermeet_desktop::ui::prejoin::Prejoin;
use clowdermeet_desktop::ui::shared::Shared;
use clowdermeet_desktop::ui::theme;
use clowdermeet_protocol::Role;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AsyncApp, Entity, EntityInputHandler as _, Pixels, WindowOptions,
    WindowingRequest, px,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSWindow};
use objc2_foundation::{NSNotFound, NSPoint, NSRange, NSRect, NSString};

#[path = "../tests/support/mod.rs"]
mod support;
use support::fake::{FakeServer, Question, link};

fn main() {
    let picture = std::env::args().nth(1).expect("where to save the picture");
    let application = gpui_kit::application().with_windowing(WindowingRequest::Headless);
    application.run(move |cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        let backend = FakeServer::new(Role::Host);
        backend.never_answers(Question::Join);
        let outside = Outside::in_background(Equipment::Synthetic(Colour::Red), None);
        let shared = Shared::new(backend.clone(), outside, cx);
        let hidden = WindowOptions {
            show: false,
            focus: false,
            ..Default::default()
        };
        let opening = gpui_kit::open_window(hidden, cx, |window, cx| {
            let prefill = Prefill {
                link: link("room"),
                ..Default::default()
            };
            cx.new(|cx| Prejoin::new(prefill, shared, window, cx))
        });
        cx.spawn(async move |cx| {
            let (window, prejoin) = opening.await.expect("the window opens");
            check(window, prejoin, &backend, &picture, cx).await;
            println!("all checks passed");
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

/// Nothing here runs inside a gpui update, just as when AppKit calls.
async fn check(
    window: AnyWindowHandle,
    prejoin: Entity<Prejoin>,
    backend: &FakeServer,
    picture: &str,
    cx: &mut AsyncApp,
) {
    let name = prejoin.read_with(cx, |prejoin, _| prejoin.name_input().clone());
    window
        .update(cx, |_, window, cx| {
            name.update(cx, |name, cx| name.focus(window, cx));
        })
        .unwrap();
    next_frame(window, cx).await;

    let client = TextClient::of_our_window();
    let value = |cx: &mut AsyncApp| name.read_with(cx, |name, _| name.value().to_string());

    // Typing, then the space key, which makes two clauses.
    for kana in ["さ", "さん", "さんか", "さんかしゃ"] {
        let end = kana.chars().count();
        client.mark(kana, end..end);
        next_frame(window, cx).await;
    }
    assert_eq!(client.marked(), Some(0..5));
    client.mark("参加社", 0..2);
    next_frame(window, cx).await;
    assert_eq!((client.marked(), client.selected()), (Some(0..3), 0..2));

    // Where the input method would put its candidates, on the screen.
    let first = client.place_on_screen(0..2);
    client.mark("参加社", 2..3);
    next_frame(window, cx).await;
    let second = client.place_on_screen(2..3);
    let field = name.read_with(cx, |name, _| name.input_bounds());
    let frame = client.window.frame();
    let left = frame.origin.x + f64::from(field.left().as_f32());
    let right = frame.origin.x + f64::from(field.right().as_f32());
    println!("first clause {first:?}\nsecond clause {second:?}\nfield from x {left} to {right}");
    assert!(first.origin.x >= left - 1.0 && first.size.width > 10.0);
    assert!(second.origin.x >= first.origin.x + first.size.width - 1.0);
    assert!(second.origin.x + second.size.width <= right);
    assert_eq!(first.origin.y, second.origin.y);
    assert!(first.origin.y > frame.origin.y);
    assert!(first.origin.y < frame.origin.y + frame.size.height);

    // Only the second clause has the thick line at its lower edge.
    let line_under = |cx: &mut AsyncApp, clause| {
        window
            .update(cx, |_, window, cx| {
                let clause = name.update(cx, |name, cx| {
                    let text = name.text_bounds().expect("the input was drawn");
                    name.bounds_for_range(clause, text, window, cx)
                });
                let image = window
                    .render_to_image()
                    .expect("a picture of our own window");
                image.save(picture).expect("the picture is saved");
                let scale = image.width() as f32 / window.viewport_size().width.as_f32();
                let clause = clause.expect("the clause is shown");
                let at = |length: Pixels| (length.as_f32() * scale) as u32;
                let row = at(clause.bottom() - px(1.));
                let light = |x: &u32| image.get_pixel(*x, row).0[..3].iter().all(|c| *c > 150);
                let columns = at(clause.left()) + 1..at(clause.right()) - 1;
                columns.clone().filter(light).count() as f32 / columns.len() as f32
            })
            .unwrap()
    };
    let (first, second) = (line_under(cx, 0..2), line_under(cx, 2..3));
    println!("line under the first clause {first}, under the second {second}");
    assert!(first < 0.1 && second > 0.9);

    // Return with unfinished text. Whatever keyboard is selected on this Mac gets it first and,
    // knowing nothing of our composition, hands it back.
    client.press_return();
    next_frame(window, cx).await;
    println!(
        "after Return while composing: joins {}, text {:?}",
        backend.joined_as.borrow().len(),
        value(cx)
    );
    assert_eq!(backend.joined_as.borrow().len(), 0);

    client.mark("参加者", 2..3);
    client.commit("参加者");
    next_frame(window, cx).await;
    assert_eq!(client.marked(), None);
    assert_eq!(value(cx), "参加者");

    // Escape until everything is gone: the input method marks an empty text.
    client.mark("さん", 2..2);
    client.mark("", 0..0);
    next_frame(window, cx).await;
    assert_eq!((client.marked(), value(cx).as_str()), (None, "参加者"));
    assert_eq!(backend.joined_as.borrow().len(), 0);

    client.press_return();
    next_frame(window, cx).await;
    println!(
        "after Return with finished text: joins {}",
        backend.joined_as.borrow().len()
    );
    assert_eq!(backend.joined_as.borrow().len(), 1);
}

/// A hidden window draws nothing by itself.
async fn next_frame(window: AnyWindowHandle, cx: &mut AsyncApp) {
    cx.background_executor()
        .timer(Duration::from_millis(400))
        .await;
    window
        .update(cx, |_, window, cx| window.render_frame(cx))
        .unwrap();
}

struct TextClient {
    window: Retained<NSWindow>,
    view: Retained<AnyObject>,
}

impl TextClient {
    fn of_our_window() -> Self {
        let main_thread = MainThreadMarker::new().expect("gpui runs us on the main thread");
        let windows = NSApplication::sharedApplication(main_thread).windows();
        let window = windows
            .iter()
            .find(|window| window.firstResponder().is_some())
            .expect("our window is open");
        let view = window.firstResponder().expect("checked just above");
        let view: Retained<AnyObject> = view.into_super().into();
        Self { window, view }
    }

    fn mark(&self, text: &str, selected: std::ops::Range<usize>) {
        let text = NSString::from_str(text);
        let selected = NSRange::from(selected);
        // SAFETY: the signature of NSTextInputClient's method.
        unsafe {
            msg_send![&*self.view, setMarkedText: &*text, selectedRange: selected, replacementRange: nowhere()]
        }
    }

    fn commit(&self, text: &str) {
        let text = NSString::from_str(text);
        // SAFETY: as above.
        unsafe { msg_send![&*self.view, insertText: &*text, replacementRange: nowhere()] }
    }

    fn marked(&self) -> Option<std::ops::Range<usize>> {
        // SAFETY: as above.
        let has: Bool = unsafe { msg_send![&*self.view, hasMarkedText] };
        // SAFETY: as above.
        let range: NSRange = unsafe { msg_send![&*self.view, markedRange] };
        has.as_bool()
            .then(|| range.location..range.location + range.length)
    }

    fn selected(&self) -> std::ops::Range<usize> {
        // SAFETY: as above.
        let range: NSRange = unsafe { msg_send![&*self.view, selectedRange] };
        range.location..range.location + range.length
    }

    fn place_on_screen(&self, clause: std::ops::Range<usize>) -> NSRect {
        let clause = NSRange::from(clause);
        let actual = std::ptr::null_mut::<NSRange>();
        // SAFETY: as above. The method allows a null pointer.
        unsafe { msg_send![&*self.view, firstRectForCharacterRange: clause, actualRange: actual] }
    }

    fn press_return(&self) {
        let key = NSString::from_str("\r");
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown,
            NSPoint::ZERO,
            NSEventModifierFlags::empty(),
            0.0,
            self.window.windowNumber(),
            None,
            &key,
            &key,
            false,
            36,
        )
        .expect("a valid key event");
        self.window.sendEvent(&event);
    }
}

fn nowhere() -> NSRange {
    NSRange::new(NSNotFound as usize, 0)
}
