//! Goes through the password field of macOS in the real window: `PasswordField` with `Secrets::System`, as the app has it.
//! The tests cannot do this, because the window of a test shows nothing of macOS.
//!
//! The window stays hidden and the app never becomes the active one, so nobody's keys go there. The clipboard is
//! replaced by one of its own. For a moment the program pretends to have the keys of the Mac, to see that secure event
//! input goes on and off. That it goes on for the hidden password, and what a real input method does, only somebody in
//! front of the app can see.
//!
//!     cargo run -p clowdermeet-desktop --example password_native -- [FOLDER FOR PICTURES]

mod person;
mod picture;
mod pretend;

use std::path::{Path, PathBuf};
use std::time::Duration;

use clowdermeet_desktop::ui::button::{Button, Skin};
use clowdermeet_desktop::ui::secret::{PasswordEvent, PasswordField, Secrets, input};
use clowdermeet_desktop::ui::theme;
use gpui_kit::base::{Dialog, DialogPopup};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AsyncApp, Bounds, Context, Entity, FocusHandle, Pixels, Point, ScrollHandle,
    Subscription, TestSupportExt as _, Window, WindowBounds, WindowOptions, WindowingRequest, div,
    point, px, size,
};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol as _};
use objc2_app_kit::{
    NSAccessibility as _, NSAllRomanInputSourcesLocaleIdentifier, NSApplication, NSEventType,
    NSPasteboardTypeString, NSTextInputTraitType, NSWindow, NSWritingToolsBehavior,
};
use objc2_foundation::{NSRange, NSSize};
use person::{
    COMMAND, CONTROL, ENTER, ESCAPE, F5, NONE, OPTION, RETURN, SHIFT, TAB, allowed_input_sources,
    holder_of_secure_input, is_secure_for_macos, key, own_number, spoken,
};
use picture::Picture;

/// What is typed into the fields.
const TYPED: &str = "abc";

fn main() {
    let pictures = std::env::args().nth(1).map(PathBuf::from);
    // A key that AppKit and gpui pass to each other for ever would keep the program, and what it has switched on.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(300));
        eprintln!("it does not end");
        std::process::exit(1);
    });
    let application = gpui_kit::application().with_windowing(WindowingRequest::Headless);
    application.run(move |cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        pretend::prepare();
        let place = Bounds::new(point(px(0.), px(0.)), size(px(700.), px(300.)));
        let hidden = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(place)),
            show: false,
            focus: false,
            // Nobody has to wait for the frames of a window that is not the active one.
            inactive_frame_interval: None,
            ..Default::default()
        };
        let opening =
            gpui_kit::open_window(hidden, cx, |window, cx| cx.new(|cx| Page::new(window, cx)));
        cx.spawn(async move |cx| {
            let (window, page) = opening.await.expect("the window opens");
            let mut check = Check::new(window, page, cx.clone());
            check.everything(pictures.as_deref()).await;
            println!("all checks passed");
            // This does not come back: AppKit ends the program.
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

/// A form with a password, in something that scrolls.
struct Page {
    before: Entity<InputState>,
    password: Option<Entity<PasswordField>>,
    scroll: ScrollHandle,
    dialog: Option<FocusHandle>,
    /// What the field has told the form.
    said: Vec<&'static str>,
    _events: Subscription,
}

impl Page {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password = PasswordField::new(
            "password",
            "パスワード",
            Secrets::System,
            theme::PAPER,
            window,
            cx,
        );
        let password = password.expect("macOS has a field for passwords");
        let events = cx.subscribe(&password, |this, _, event, _| {
            this.said.push(match event {
                PasswordEvent::Changed => "changed",
                PasswordEvent::Send => "send",
                PasswordEvent::Leave => "leave",
            });
        });
        Self {
            before: cx.new(|cx| InputState::new(window, cx)),
            password: Some(password),
            scroll: ScrollHandle::new(),
            dialog: None,
            said: Vec::new(),
            _events: events,
        }
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = div()
            .id("form")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(px(30.))
            .child(
                div()
                    .h(px(1200.))
                    .w(px(400.))
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(
                        div()
                            .h(px(40.))
                            .child(Input::new(&self.before).id("before")),
                    )
                    .children(
                        self.password
                            .clone()
                            .map(|password| div().id("place").test_support().child(password)),
                    )
                    .child(Button::new("after", "after", Skin::NORMAL).child("after")),
            );
        div()
            .size_full()
            .bg(theme::PAPER)
            .text_color(theme::TEXT)
            .child(form)
            // Built as the dialogs of the app, which are not public.
            .children(self.dialog.as_ref().map(|focus| {
                Dialog::new(cx)
                    .open(true)
                    .focus_handle(focus.clone())
                    .accessibility_label("dialog")
                    .backdrop(div().absolute().inset_0().bg(theme::VEIL))
                    .popup(
                        DialogPopup::new().absolute().right_0().bottom_0().child(
                            div()
                                .id("paper")
                                .test_support()
                                .size(px(100.))
                                .bg(theme::FLOAT),
                        ),
                    )
            }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Hidden,
    Shown,
}

struct Check {
    window: AnyWindowHandle,
    page: Entity<Page>,
    cx: AsyncApp,
    native: Retained<NSWindow>,
    /// The view that gpui draws in.
    canvas: Retained<AnyObject>,
}

impl Check {
    fn new(window: AnyWindowHandle, page: Entity<Page>, cx: AsyncApp) -> Self {
        let main_thread = MainThreadMarker::new().expect("gpui runs us on the main thread");
        let windows = NSApplication::sharedApplication(main_thread).windows();
        let native = windows
            .iter()
            .find(|window| window.firstResponder().is_some())
            .expect("our window is open");
        let canvas = native.firstResponder().expect("checked just above");
        Self {
            window,
            page,
            cx,
            canvas: canvas.into_super().into(),
            native,
        }
    }

    async fn everything(&mut self, pictures: Option<&Path>) {
        println!("secure event input before: {:?}", holder_of_secure_input());
        self.settle().await;

        for kind in [Kind::Hidden, Kind::Shown] {
            println!("\n{kind:?}");
            if kind == Kind::Shown {
                self.press_the_eye().await;
            }
            self.focus().await;
            self.stands_in_its_place(kind);
            self.takes_what_is_typed(kind).await;
            self.shortcuts(kind).await;
            self.what_is_pasted().await;
            self.every_way_out().await;
            self.goes_through_the_form().await;
            self.input_methods_stay_off(kind).await;
            self.a_click().await;
            self.scrolls().await;
            self.below_a_dialog(kind, pictures).await;
            self.another_size().await;
        }
        println!();
        self.no_ways_out_for_the_text();
        self.the_eye_keeps_the_text().await;
        self.keeps_the_keys_from_others().await;
        self.goes_away().await;
        self.the_window_closes().await;
        pretend::end();

        let (on, off) = input::times_switched();
        println!("secure event input switched on {on} times and off {off} times");
        assert!(on > 0 && on == off);
        let holder = holder_of_secure_input();
        println!("secure event input after: {holder:?}");
        assert_ne!(holder, Some(own_number()));
    }

    fn stands_in_its_place(&mut self, kind: Kind) {
        let there = self.there();
        let frame = self.on_the_page(&there);
        let (place, eye) = self.with_window(|window, _| {
            (
                window.find("place").bounds(),
                window.find("password-eye").bounds(),
            )
        });
        println!("the field stands at {frame:?}, the whole of it at {place:?}, the eye at {eye:?}");
        let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(0.6);
        // Behind the border and the round corner, before the eye, and in the middle of the same line.
        assert!(near(frame.left(), place.left() + px(12.)));
        assert!(near(frame.right(), place.right() - px(46.)));
        assert!(near(frame.bottom(), place.bottom() - px(1.)));
        assert!(near(frame.size.height, px(44.4)));
        assert!(near(frame.center().y, eye.center().y));
        // What is typed stands in the middle too.
        let editor = self.editor();
        let line = self.on_the_page(&editor);
        println!("the line that somebody types into is at {line:?}");
        assert!(near(line.center().y, eye.center().y) && line.size.height < px(24.));
        assert_eq!(
            there.accessibilityLabel().unwrap().to_string(),
            "パスワード"
        );
        assert_eq!(self.is_there(Kind::Hidden), kind == Kind::Hidden);
        assert_eq!(self.is_there(Kind::Shown), kind == Kind::Shown);
    }

    async fn takes_what_is_typed(&mut self, kind: Kind) {
        self.empty().await;
        self.type_text().await;
        assert_eq!(self.text(), TYPED);
        assert_eq!(self.said(), ["changed"; TYPED.len()]);
        let read = self.page.read_with(&self.cx, |page, cx| {
            let password = page.password.as_ref().unwrap().read(cx);
            (password.read(cx).0.clone(), password.is_empty(cx))
        });
        assert_eq!(read, (TYPED.into(), false));
        // Emptied while somebody is in it, as after a login, and the typing goes on.
        self.empty().await;
        assert!(self.has_keys());
        self.press(key('d'), NONE).await;
        assert_eq!(self.text(), "d");
        println!("a screen reader gets {:?}", spoken(&self.there()));
        match kind {
            Kind::Hidden => assert_ne!(spoken(&self.there()), "d"),
            Kind::Shown => assert_eq!(spoken(&self.there()), "d"),
        }
    }

    async fn shortcuts(&mut self, kind: Kind) {
        self.fill().await;
        pretend::clipboard("before");
        self.press(key('a'), COMMAND).await;
        assert_eq!(self.editor().selectedRange(), NSRange::new(0, TYPED.len()));
        self.press(key('c'), COMMAND).await;
        let copied = pretend::on_clipboard();
        self.press(key('x'), COMMAND).await;
        println!("Command+C {copied:?}, Command+X leaves {:?}", self.text());
        match kind {
            Kind::Hidden => {
                assert_eq!((copied.as_str(), self.text().as_str()), ("before", TYPED));
                assert_eq!(pretend::on_clipboard(), "before");
            }
            Kind::Shown => {
                assert_eq!((copied.as_str(), self.text().as_str()), (TYPED, ""));
                assert_eq!(pretend::on_clipboard(), TYPED);
                self.press(key('z'), COMMAND).await;
                assert_eq!(self.text(), TYPED);
                self.press(key('z'), COMMAND | SHIFT).await;
                assert_eq!(self.text(), "");
                self.press(key('z'), COMMAND).await;
            }
        }
        pretend::clipboard("pasted");
        self.press(key('a'), COMMAND).await;
        self.press(key('v'), COMMAND).await;
        assert_eq!(self.text(), "pasted");
        self.press(key('z'), COMMAND).await;
        println!("Command+Z leaves {:?}", self.text());
        assert_eq!(self.text(), TYPED);
        // What was typed cannot be brought back once the field was emptied.
        self.empty().await;
        self.press(key('z'), COMMAND).await;
        assert_eq!(self.text(), "");
    }

    async fn what_is_pasted(&mut self) {
        for (pasted, kept) in [
            ("from a terminal\n", "from a terminal"),
            (
                "a\u{0}b\tc\r\nd\u{2028}e\u{2029}f\u{7f}g\u{85}h",
                "abcdefgh",
            ),
            ("\n\t", ""),
            ("合言葉　ー", "合言葉　ー"),
        ] {
            self.empty().await;
            pretend::clipboard(pasted);
            self.press(key('v'), COMMAND).await;
            assert_eq!(self.text(), kept);
        }
        // In the middle of what is there.
        self.fill().await;
        self.editor().setSelectedRange(NSRange::new(1, 1));
        pretend::clipboard("1\n2");
        self.press(key('v'), COMMAND).await;
        self.press(key('d'), NONE).await;
        assert_eq!(self.text(), "a12dc");
    }

    /// The keys that would end the typing in a field that is not ours, with everything that can be held with them.
    async fn every_way_out(&mut self) {
        for (name, key) in [
            ("Return", RETURN),
            ("Enter", ENTER),
            ("Tab", TAB),
            ("Escape", ESCAPE),
            ("F5", F5),
        ] {
            let mut does = Vec::new();
            for held in 0..16 {
                let held: Vec<_> = [
                    ("Shift", SHIFT),
                    ("Option", OPTION),
                    ("Control", CONTROL),
                    ("Command", COMMAND),
                ]
                .into_iter()
                .enumerate()
                .filter(|(place, _)| held & (1 << place) != 0)
                .map(|(_, one)| one)
                .collect();
                let names: Vec<_> = held.iter().map(|(name, _)| *name).collect();
                let flags = held.iter().fold(NONE, |all, (_, one)| all | *one);

                self.focus().await;
                self.fill().await;
                self.press(key, flags).await;
                assert_eq!(self.text(), TYPED);
                let said = self.said();
                let does_it = match (self.has_keys(), self.is_before(), self.is_on_eye()) {
                    (true, false, false) if said.is_empty() => None,
                    (true, false, false) => Some(said.join(" ")),
                    (false, true, false) if said.is_empty() => Some("back".into()),
                    (false, false, true) if said.is_empty() => Some("on".into()),
                    other => panic!("{name} with {names:?}: {said:?}, {other:?}"),
                };
                // With something held it does the same or nothing. Which of the two is up to macOS.
                let means = match (name, names.as_slice()) {
                    ("Return" | "Enter", _) => Some("send"),
                    ("Tab", ["Shift", ..]) => Some("back"),
                    ("Tab", _) => Some("on"),
                    ("Escape", _) => Some("leave"),
                    _ => None,
                };
                let has_to = names.is_empty() || (name, names.as_slice()) == ("Tab", &["Shift"]);
                assert!(
                    does_it.as_deref() == means || !has_to && does_it.is_none(),
                    "{name} with {names:?}: {does_it:?}"
                );
                if let Some(does_it) = does_it {
                    let with = match names.is_empty() {
                        true => "alone".into(),
                        false => format!("with {}", names.join("+")),
                    };
                    does.push(format!("{with} {does_it}"));
                }
            }
            if does.is_empty() {
                does.push("nothing".into());
            }
            println!("{name}: {}", does.join(", "));
        }
    }

    async fn goes_through_the_form(&mut self) {
        self.focus().await;
        self.press(TAB, SHIFT).await;
        assert!(self.is_before());
        self.press(TAB, NONE).await;
        assert!(self.has_keys());
        self.press(TAB, NONE).await;
        assert!(self.is_on_eye());
        self.press(TAB, SHIFT).await;
        assert!(self.has_keys());
    }

    async fn input_methods_stay_off(&mut self, kind: Kind) {
        // SAFETY: a name that AppKit gives.
        let latin = unsafe { NSAllRomanInputSourcesLocaleIdentifier }.to_string();
        for _ in 0..2 {
            self.focus().await;
            let allowed = allowed_input_sources(&self.editor());
            assert_eq!(allowed, Some(vec![latin.clone()]));
            // By this macOS knows for which text it has to keep the keys from others, as soon as the app has them.
            if let Some(is_secure) = is_secure_for_macos(&self.editor()) {
                assert_eq!(is_secure, kind == Kind::Hidden);
            }
            self.elsewhere().await;
        }
    }

    /// Anywhere between the borders, also above the text. Where the caret goes is only right in a window on the screen.
    async fn a_click(&mut self) {
        self.focus().await;
        self.fill().await;
        self.elsewhere().await;
        let frame = self.on_the_page(&self.there());
        self.click(point(frame.right() - px(8.), frame.top() + px(3.)));
        self.settle().await;
        assert!(self.has_keys());
        self.press(key('d'), NONE).await;
        assert!(self.text().contains('d'));
        // Somebody who types already keeps the keyboard and the text.
        self.fill().await;
        self.click(point(frame.right() - px(8.), frame.top() + px(3.)));
        self.settle().await;
        assert!(self.has_keys());
        assert_eq!(self.text(), TYPED);
        println!("a click gives it the keyboard");
        // Nor does it matter who else gives the keyboard to the one that has it.
        self.native.makeFirstResponder(Some(&self.there()));
        self.settle().await;
        assert!(self.has_keys());
        assert_eq!(self.text(), TYPED);
    }

    async fn scrolls(&mut self) {
        self.focus().await;
        self.fill().await;
        let whole = self.on_the_page(&self.there());
        self.scroll(whole.center().y).await;
        // SAFETY: gpui has put it into a view of its own.
        let clip = unsafe { self.there().superview() }.unwrap().frame();
        println!(
            "half scrolled out, {} of {} are left",
            clip.size.height, whole.size.height
        );
        assert!((clip.size.height - f64::from(whole.size.height.as_f32()) / 2.).abs() < 1.);
        assert!(self.has_keys());

        self.scroll(whole.bottom() + px(50.)).await;
        assert!(!self.is_there(Kind::Hidden) && !self.is_there(Kind::Shown));
        assert!(!self.has_keys());
        self.scroll(px(0.)).await;
        assert!(self.has_keys());
        assert_eq!(self.text(), TYPED);
        assert_eq!(self.on_the_page(&self.there()), whole);
    }

    async fn below_a_dialog(&mut self, kind: Kind, pictures: Option<&Path>) {
        self.focus().await;
        self.fill().await;
        let save_as = |name: &str| {
            let name = format!("{kind:?}-{name}.png").to_lowercase();
            pictures.map(|folder| folder.join(name))
        };
        let before = self.picture(save_as("typing"));
        let cx = &mut self.cx;
        self.window
            .update(cx, |_, window, cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                self.page.update(cx, |page, cx| {
                    page.dialog = Some(focus);
                    cx.notify();
                });
            })
            .unwrap();
        self.settle().await;
        assert!(!self.has_keys());
        assert_eq!(self.text(), TYPED);
        // The mouse does not reach it either.
        let frame = self.on_the_page(&self.there());
        self.click(point(frame.left() + px(20.), frame.center().y));
        self.settle().await;
        assert!(!self.has_keys());

        let veiled = self.picture(save_as("below-a-dialog"));
        // Where there is nothing but the field, and right beside it, where gpui draws alone.
        let inside = point(frame.right() - px(20.), frame.top() + px(6.));
        let beside = point(frame.right() + px(2.), frame.top() + px(6.));
        let scale = self.with_window(|window, _| window.scale_factor());
        let colour = |picture: &Picture, at: Point<Pixels>| {
            let pixel = |length: Pixels| (length.as_f32() * scale) as u32;
            picture.at(pixel(at.x), pixel(at.y))
        };
        println!(
            "without the veil {:?} inside and {:?} beside, with it {:?} and {:?}",
            colour(&before, inside),
            colour(&before, beside),
            colour(&veiled, inside),
            colour(&veiled, beside),
        );
        for picture in [&before, &veiled] {
            let (inside, beside) = (colour(picture, inside), colour(picture, beside));
            assert!(inside.iter().zip(beside).all(|(a, b)| a.abs_diff(b) <= 2));
        }
        assert!(colour(&veiled, inside)[2] + 10 < colour(&before, inside)[2]);

        let page = self.page.clone();
        page.update(&mut self.cx, |page, cx| {
            page.dialog = None;
            cx.notify();
        });
        self.focus().await;
        assert_eq!(self.text(), TYPED);
    }

    /// The letters are larger in a narrow window.
    async fn another_size(&mut self) {
        self.focus().await;
        self.fill().await;
        let before = self.with_window(|window, _| window.viewport_size());
        let points = |check: &Self| check.there().font().unwrap().pointSize();
        assert_eq!(points(self), 14.);
        self.resize(size(px(640.), px(480.))).await;
        assert_eq!(points(self), 16.);
        assert_eq!(self.editor().font().unwrap().pointSize(), 16.);
        let (field, line) = (
            self.on_the_page(&self.there()),
            self.on_the_page(&self.editor()),
        );
        println!("in a narrow window the line is at {line:?} in {field:?}");
        assert!(
            (line.center().y - field.center().y).abs() <= px(1.) && line.size.height >= px(19.)
        );
        assert!(self.has_keys());
        assert_eq!(self.text(), TYPED);
        self.resize(before).await;
        assert_eq!(points(self), 14.);
        assert_eq!(self.text(), TYPED);
    }

    /// The one that takes the keys for the shown password.
    fn no_ways_out_for_the_text(&mut self) {
        let editor = self.editor();
        let ours = AnyClass::get(c"ClowdermeetShownPasswordEditor").unwrap();
        assert!(editor.isKindOfClass(ours));
        let ways = [
            ("spelling", editor.isContinuousSpellCheckingEnabled()),
            ("grammar", editor.isGrammarCheckingEnabled()),
            ("correction", editor.isAutomaticSpellingCorrectionEnabled()),
            ("replacement", editor.isAutomaticTextReplacementEnabled()),
            ("quotes", editor.isAutomaticQuoteSubstitutionEnabled()),
            ("dashes", editor.isAutomaticDashSubstitutionEnabled()),
            ("links", editor.isAutomaticLinkDetectionEnabled()),
            ("data", editor.isAutomaticDataDetectionEnabled()),
            ("completion", editor.isAutomaticTextCompletionEnabled()),
            ("checks", editor.enabledTextCheckingTypes() != 0),
            ("spaces", editor.smartInsertDeleteEnabled()),
        ];
        let open: Vec<_> = ways.iter().filter(|(_, is_open)| *is_open).collect();
        assert!(open.is_empty(), "{open:?}");
        assert_eq!(editor.inlinePredictionType(), NSTextInputTraitType::No);
        assert_eq!(
            editor.mathExpressionCompletionType(),
            NSTextInputTraitType::No
        );
        assert_eq!(editor.writingToolsBehavior(), NSWritingToolsBehavior::None);
        // SAFETY: a name that AppKit gives.
        let text = unsafe { NSPasteboardTypeString };
        assert!(
            editor
                .validRequestorForSendType_returnType(Some(text), None)
                .is_none()
        );
        let click = self.mouse(NSEventType::RightMouseDown, point(px(0.), px(0.)));
        assert!(editor.menuForEvent(&click).is_none());
        assert!(!editor.dragSelectionWithEvent_offset_slideBack(&click, NSSize::ZERO, false));
        let hard = AnyClass::get(c"NSImmediateActionGestureRecognizer").unwrap();
        let recognizers = editor.gestureRecognizers();
        let mut looks_up = recognizers.iter().filter(|one| one.isKindOfClass(hard));
        assert!(looks_up.all(|one| !one.isEnabled()));
        println!("nothing reads or offers the shown password");
    }

    async fn the_eye_keeps_the_text(&mut self) {
        self.focus().await;
        self.fill().await;
        for text in ["abcd", "abcdd", "abcddd"] {
            self.press_the_eye().await;
            assert!(self.has_keys());
            self.press(key('d'), NONE).await;
            assert_eq!(self.text(), text);
            // The other one has nothing any more.
            let texts: Vec<_> = self
                .fields()
                .iter()
                .map(|field| field.stringValue().to_string())
                .collect();
            assert!(texts.contains(&String::new()), "both fields have a text");
        }
        // Three times: it ends hidden.
        assert!(self.is_there(Kind::Hidden));
        println!("the eye changes the field and keeps the text");
    }

    async fn keeps_the_keys_from_others(&mut self) {
        let on = || {
            let (on, off) = input::times_switched();
            on - off == 1
        };
        self.press_the_eye().await;
        assert!(self.is_there(Kind::Shown) && self.has_keys() && !on());

        pretend::has_keys(&self.native, true);
        assert!(!on(), "the app is not the active one");
        pretend::is_active(true);
        assert!(on());
        let now = holder_of_secure_input();
        println!(
            "with the password shown, secure event input belongs to {now:?}, and this is {}",
            own_number()
        );
        // While the screen is locked, macOS names the program that locks it instead of this one.
        assert!(now.is_some());

        // Another app, and back.
        pretend::is_active(false);
        assert!(!on());
        pretend::is_active(true);
        assert!(on());
        // Another window of this one, and back.
        pretend::has_keys(&self.native, false);
        assert!(!on());
        pretend::has_keys(&self.native, true);
        assert!(on());
        // Another field, and back.
        self.elsewhere().await;
        assert!(!on());
        self.focus().await;
        assert!(on());
        // Out of sight, and back.
        self.scroll(px(400.)).await;
        assert!(!on());
        self.scroll(px(0.)).await;
        assert!(on());
        // Hidden: from here on it is the work of macOS.
        self.press_the_eye().await;
        assert!(self.is_there(Kind::Hidden) && self.has_keys() && !on());
        println!(
            "with the password hidden it belongs to {:?}",
            holder_of_secure_input()
        );
        self.press_the_eye().await;
        assert!(on());
    }

    /// With the password shown, and with the keys of the Mac.
    async fn goes_away(&mut self) {
        let fields = self.fields();
        let password = self.page.update(&mut self.cx, |page, cx| {
            cx.notify();
            page.password.take()
        });
        drop(password);
        self.settle().await;
        assert!(self.fields().is_empty());
        for field in fields {
            // SAFETY: only asks whether there is one.
            assert!(unsafe { field.superview() }.is_none());
            assert_eq!(field.stringValue().to_string(), "");
        }
        let (on, off) = input::times_switched();
        assert_eq!(on, off);
        println!("the field goes away with its text");
    }

    async fn the_window_closes(&mut self) {
        let page = self.page.clone();
        let (window, cx) = (self.window, &mut self.cx);
        window
            .update(cx, |_, window, cx| {
                page.update(cx, |page, cx| *page = Page::new(window, cx));
            })
            .unwrap();
        self.settle().await;
        self.press_the_eye().await;
        self.type_text().await;
        let (on, off) = input::times_switched();
        assert_eq!((on - off, self.has_keys()), (1, true));
        // The page stays alive here, so only the window says that it is over.
        self.native.close();
        self.pause().await;
        let (on, off) = input::times_switched();
        assert_eq!(on, off);
        println!("the window closes with somebody typing into it");
        pretend::is_active(false);
    }
}
