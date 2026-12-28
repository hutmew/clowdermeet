//! The UI in headless windows against a backend that only remembers what it was asked. This file has what all parts
//! share: how a window is opened, and how somebody looks and acts in it.

mod call;
mod entry;
mod fake_texts;
mod fields;
mod forms;
mod login;
mod pages;
mod player;
mod records;
#[path = "../support/mod.rs"]
mod support;
mod transcript;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_desktop::ui::assistant::Assistant;
use clowdermeet_desktop::ui::prejoin::Prejoin;
use clowdermeet_desktop::ui::shared::Shared;
use clowdermeet_desktop::ui::{AppView, Prefill};
use clowdermeet_protocol::{GuestEntry, RecordingMode, RecordingState, UnixMillis};
use futures_util::FutureExt as _;
use gpui_kit::base::input::{InputBaseState, InputModeKind};
use gpui_kit::test::{ElementSnapshot, TestInput, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, ElementInputHandler, Entity, Focusable as _, Modifiers,
    Render, Role as Aria, TestAppContext, VisualTestContext, WeakEntity, Window, WindowOptions,
    point, px, size,
};
use support::fake::{FakeServer, link};
use support::mac::Mac;

pub fn open<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    cx.update(gpui_kit::init);
    let opening = cx.update(|cx| gpui_kit::open_window(WindowOptions::default(), cx, build));
    cx.run_until_parked();
    let opened = opening.now_or_never().expect("the window is open").unwrap();
    cx.run_until_parked();
    opened
}

/// Of an app that has just started.
pub fn shared(server: &Rc<FakeServer>, mac: &Mac, cx: &mut App) -> Shared {
    Shared::new(server.clone(), mac.outside.clone(), cx)
}

/// The page before joining by itself. Nobody has logged in on this Mac.
pub fn open_prejoin(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
) -> (AnyWindowHandle, Entity<Prejoin>) {
    open_prejoin_with(cx, server, with_link())
}

pub fn open_prejoin_with(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    prefill: Prefill,
) -> (AnyWindowHandle, Entity<Prejoin>) {
    let (server, mac) = (server.clone(), Mac::new(cx));
    let opened = open(cx, move |window, cx| {
        let shared = shared(&server, &mac, cx);
        cx.new(|cx| Prejoin::new(prefill, shared, window, cx))
    });
    cx.run_until_parked();
    opened
}

/// 参加者E in the call, without a login.
pub fn open_room(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
) -> (AnyWindowHandle, Entity<AppView>) {
    open_room_with(cx, server, None)
}

pub fn open_room_with(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    assistant: Option<Assistant>,
) -> (AnyWindowHandle, Entity<AppView>) {
    let mac = Mac::new(cx);
    let prefill = Prefill {
        name: Some("参加者E".into()),
        join_when_ready: true,
        assistant,
        ..with_link()
    };
    let opened = open_app_view(cx, server, &mac, prefill);
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
    opened
}

fn open_app_view(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    mac: &Mac,
    start: Prefill,
) -> (AnyWindowHandle, Entity<AppView>) {
    let shared = cx.update(|cx| shared(server, mac, cx));
    let opened = open(cx, |window, cx| {
        cx.new(|cx| AppView::new(shared, start, window, cx))
    });
    cx.run_until_parked();
    opened
}

/// The whole app, in a large window.
pub fn open_app(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    mac: &Mac,
    start: Prefill,
) -> AnyWindowHandle {
    let (window, _app) = open_app_view(cx, server, mac, start);
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    window
}

pub fn open_home(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let mac = Mac::with_login(cx);
    let window = open_app(cx, server, &mac, Prefill::default());
    assert!(is_shown(cx, window, "home-page"));
    (window, mac)
}

pub fn with_link() -> Prefill {
    Prefill {
        link: link("room"),
        ..Default::default()
    }
}

/// 参加者A in the call, with a login.
pub fn open_call(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let mac = Mac::with_login(cx);
    let prefill = Prefill {
        join_when_ready: true,
        ..with_link()
    };
    let window = open_app(cx, server, &mac, prefill);
    assert!(is_shown(cx, window, "leave"));
    (window, mac)
}

/// 参加者E has the link and no account, and the host wants to be asked.
pub fn open_for_asking(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> AnyWindowHandle {
    server.set_guest_entry(GuestEntry::Ask);
    let prefill = Prefill {
        name: Some("参加者E".into()),
        ..with_link()
    };
    open_app(cx, server, &Mac::new(cx), prefill)
}

/// Presses the button that opens the browser, on the page or in the dialog, and does what has to be done there.
pub fn log_in_by_browser(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    server: &Rc<FakeServer>,
) {
    click(cx, window, "login-browser");
    server.browser_logs_in();
    cx.run_until_parked();
}

pub fn wait(cx: &mut TestAppContext, seconds: u64) {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
}

/// Into whatever has the keyboard.
pub fn type_text(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    cx.update_window(window, |_, window, cx| window.input(text, cx))
        .unwrap();
    cx.run_until_parked();
}

/// Replaces what is in the field.
pub fn type_into(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str, text: &str) {
    click(cx, window, id);
    press(cx, window, "cmd-a");
    type_text(cx, window, text);
}

/// What is in it, as a screen reader hears it.
pub fn value(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> String {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        find(window, id).value().unwrap_or_default().to_owned()
    })
    .unwrap()
}

/// In a field for longer texts only the frame has the id, and a screen reader hears of what is in it.
fn find(window: &Window, id: &'static str) -> ElementSnapshot {
    let found = window.find(id);
    if found.role().is_some() {
        return found;
    }
    let mut texts = window.elements().into_iter().filter(|element| {
        element.role() == Some(Aria::MultilineTextInput) && element.path().contains(&id.into())
    });
    texts.next().unwrap_or(found)
}

pub fn is_visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).visible()
    })
    .unwrap()
}

/// Speaks to an input the way gpui's macOS window does for the input method.
pub fn with_ime<Kind: InputModeKind, R>(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    input: &Entity<InputBaseState<Kind>>,
    act: impl FnOnce(&mut TestInput, &mut App) -> R,
) -> R {
    let input = input.clone();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let bounds = input.read(cx).text_bounds().expect("the input was drawn");
        act(
            &mut TestInput::new(ElementInputHandler::new(bounds, input), window),
            cx,
        )
    })
    .unwrap()
}

/// The fields of a page that keeps them to itself, for `with_ime`. It has to be there before they are made.
pub struct Fields<Kind: InputModeKind>(Rc<RefCell<Vec<WeakEntity<InputBaseState<Kind>>>>>);

impl<Kind: InputModeKind> Fields<Kind> {
    pub fn watch(cx: &mut TestAppContext) -> Self {
        let made = Rc::new(RefCell::new(Vec::new()));
        let fields = Self(made.clone());
        cx.update(|cx| {
            cx.observe_new(move |_: &mut InputBaseState<Kind>, _, cx| {
                made.borrow_mut().push(cx.weak_entity());
            })
            .detach();
        });
        fields
    }

    /// The one that has the keyboard.
    pub fn in_use(
        &self,
        cx: &mut TestAppContext,
        window: AnyWindowHandle,
    ) -> Entity<InputBaseState<Kind>> {
        let fields: Vec<_> = self
            .0
            .borrow()
            .iter()
            .filter_map(WeakEntity::upgrade)
            .collect();
        let found = cx.update_window(window, |_, window, cx| {
            let mut fields = fields.into_iter();
            fields.find(|field| field.focus_handle(cx).is_focused(window))
        });
        found.unwrap().expect("one of them has the keyboard")
    }
}

/// A word that is not finished yet, in place of what is selected.
pub fn compose<Kind: InputModeKind>(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    input: &Entity<InputBaseState<Kind>>,
    word: &str,
) {
    let end = word.chars().count();
    with_ime(cx, window, input, |ime, cx| {
        ime.compose_text(None, word, Some(end..end), cx);
        assert!(ime.marked_text_range(cx).is_some());
    });
    cx.run_until_parked();
}

pub fn is_composing<Kind: InputModeKind>(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    input: &Entity<InputBaseState<Kind>>,
) -> bool {
    with_ime(cx, window, input, |ime, cx| {
        ime.marked_text_range(cx).is_some()
    })
}

pub fn press(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    cx.update_window(window, |_, window, cx| window.press(key, cx))
        .unwrap();
    cx.run_until_parked();
}

pub fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// In the corner of the window, where no dialog is.
pub fn click_beside(cx: &mut TestAppContext, window: AnyWindowHandle) {
    is_shown(cx, window, "a frame is drawn");
    let mut cx = VisualTestContext::from_window(window, cx);
    cx.simulate_click(point(px(5.), px(5.)), Modifiers::default());
    cx.run_until_parked();
}

pub fn is_shown(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

/// What a screen reader says for it.
pub fn label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> Option<String> {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        Some(window.try_find(id)?.label()?.to_string())
    })
    .unwrap()
}

/// For buttons that stay pressed.
pub fn is_on(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).checked() == Some(true)
    })
    .unwrap()
}

pub fn has_focus(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        find(window, id).focused() == Some(true)
    })
    .unwrap()
}

/// Goes on from button to button, and says which one has the keyboard after each key.
pub fn walk(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &[&str]) -> Vec<String> {
    let mut reached = Vec::new();
    for key in keys {
        press(cx, window, key);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let has_keyboard = window.elements().into_iter().filter(|element| {
                matches!(element.role(), Some(Aria::Button | Aria::MenuItem))
                    && element.focused() == Some(true)
            });
            let ids: Vec<_> = has_keyboard
                .filter_map(|element| Some(element.path().last()?.to_string()))
                .collect();
            reached.push(ids.join(" "));
        })
        .unwrap();
    }
    reached
}

/// Whether this name is on the stage and not among the small pictures beside it.
pub fn is_large(cx: &mut TestAppContext, window: AnyWindowHandle, name: &'static str) -> bool {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("others").is_some(), "nobody is large");
        !window.find(name).path().contains(&"others".into())
    })
    .unwrap()
}

pub fn recording(mode: RecordingMode, video_started_at: Option<UnixMillis>) -> RecordingState {
    RecordingState::Recording {
        mode,
        started_at: UnixMillis(0),
        video_started_at,
        video_lost: false,
    }
}

pub fn text<Kind: InputModeKind>(
    cx: &mut TestAppContext,
    input: &Entity<InputBaseState<Kind>>,
) -> String {
    input.read_with(cx, |input, _| input.value().to_string())
}
