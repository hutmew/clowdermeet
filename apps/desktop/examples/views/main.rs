//! Draws every view of the app into a file, without a window on the screen, a server or a call.
//!
//!     cargo run -p clowdermeet-desktop --example views -- DIRECTORY [--size WIDTHxHEIGHT] [--part PART] [NAME...]
//!
//! Each view gives `NAME.png` and `NAME.json` with the boxes that were painted, in points. Without names all of them are
//! drawn, or those of one part: `parts`, `pages`, `register`, `account`, `services`, `entry`, `records`, `transcript`
//! or `call`. Each part has a file, and for a new view that gets a line in its list. The names are those of the web
//! client where it has the same view.
//!
//! This file has what all parts share: what a view begins with, and what can happen in it before the picture is taken.

mod account;
mod call;
mod entry;
mod pages;
mod parts;
mod records;
mod register;
mod services;
mod transcript;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::call::pixels::{Copier, Plane, Planes};
use clowdermeet_desktop::call::{
    CallError, CallState, Camera, Colour, Connection, DeviceChoice, EndReason, Equipment, Member,
    Microphone, Picture, VideoFeed, Voice,
};
use clowdermeet_desktop::ui::account::{Kept, KeptLogin};
use clowdermeet_desktop::ui::outside::Outside;
use clowdermeet_desktop::ui::secret::Secrets;
use clowdermeet_desktop::ui::shared::Shared;
use clowdermeet_desktop::ui::{AppView, First, Prefill, theme};
use clowdermeet_protocol::{
    DeviceMark, ErrorCode, GuestEntry, LoginToken, ParticipantId, RecordingAccess, RecordingMode,
    RecordingState, Role, UnixMillis,
};
use gpui_kit::prelude::*;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyView, AnyWindowHandle, App, AsyncApp, Bounds, MouseButton, Pixels, Point, Size,
    TitlebarOptions, Window, WindowBounds, WindowOptions, WindowingRequest, point, px, size,
};
use serde_json::json;
use tokio::sync::watch;

#[path = "../../tests/support/mod.rs"]
mod support;
use support::devices::FakeDevices;
use support::fake::{FakeServer, LOGIN, MARK, Question, SERVER_CLOCK, link};
use support::player::FakePlayers;

const TITLE: &str = "プロダクトデザイン定例";
const OURSELVES: &str = "参加者A";

/// What a view starts with, and what its server and its Mac say.
struct View {
    name: &'static str,
    prefill: Prefill,
    /// In place of that, for the windows that begin with the way to an account.
    first: Option<First>,
    /// In place of the app, for what stands on no page by itself.
    alone: Option<fn(&mut Window, &mut App) -> AnyView>,
    /// 参加者A is logged in and the host of one meeting.
    server: Rc<FakeServer>,
    /// The one to which the link leads.
    call: CallState,
    devices: Rc<FakeDevices>,
    players: Rc<FakePlayers>,
    /// The folder for files that somebody saves. None: they do not want them after all.
    save_to: Option<PathBuf>,
    /// How passwords are typed.
    secrets: Secrets,
    /// For how long the Mac has slept.
    slept: Rc<Cell<Duration>>,
    /// What happens before the picture is taken, one after the other. After each the page has time to change.
    steps: Vec<Step>,
}

enum Step {
    /// Somebody does this with the button or field of this id. If it is out of sight, the window becomes larger for a
    /// moment.
    With(&'static str, Gesture),
    /// Somebody does this in the window.
    Do(fn(&mut Window, &mut App)),
    /// The server, a device or a player does this.
    Happens(Box<dyn FnOnce()>),
    /// Nothing happens for so long.
    Wait(Duration),
}

#[derive(Clone, Copy)]
enum Gesture {
    /// The pointer goes away afterwards, and nothing has the keyboard.
    Press,
    /// The keyboard stays there.
    Focus,
    Hover,
    /// Presses it and does not let go.
    Hold,
}

type Change = fn(&mut View);

/// The views of one file.
struct Part {
    /// What each of them begins with.
    start: fn() -> View,
    /// What is different in each.
    views: Vec<(&'static str, Change)>,
}

fn parts() -> [(&'static str, Part); 10] {
    [
        ("parts", parts::part()),
        ("pages", pages::part()),
        ("register", register::part()),
        ("account", account::part()),
        ("services", services::part()),
        ("entry", entry::part()),
        ("records", records::part()),
        ("transcript", transcript::part()),
        ("call", call::part()),
        ("call", call::designed()),
    ]
}

impl View {
    fn new(prefill: Prefill) -> Self {
        let server = FakeServer::new(Role::Host);
        server.set_title(TITLE);
        Self {
            name: "",
            prefill,
            first: None,
            alone: None,
            server,
            call: call(),
            devices: FakeDevices::new(),
            players: FakePlayers::new(),
            save_to: None,
            secrets: Secrets::Drawn,
            slept: Rc::default(),
            steps: Vec::new(),
        }
    }

    fn press(&mut self, ids: &[&'static str]) {
        let steps = ids.iter().map(|id| Step::With(id, Gesture::Press));
        self.steps.extend(steps);
    }

    fn focus(&mut self, id: &'static str) {
        self.steps.push(Step::With(id, Gesture::Focus));
    }

    fn hover(&mut self, id: &'static str) {
        self.steps.push(Step::With(id, Gesture::Hover));
    }

    fn hold(&mut self, id: &'static str) {
        self.steps.push(Step::With(id, Gesture::Hold));
    }

    /// For the keyboard, with which nothing has to be in sight.
    fn act(&mut self, act: fn(&mut Window, &mut App)) {
        self.steps.push(Step::Do(act));
    }

    fn happens(&mut self, happens: impl FnOnce() + 'static) {
        self.steps.push(Step::Happens(Box::new(happens)));
    }

    fn wait(&mut self, time: Duration) {
        self.steps.push(Step::Wait(time));
    }

    /// Ends the call in which they are.
    fn end(&mut self, reason: EndReason) {
        let server = self.server.clone();
        self.happens(move || server.end_call(reason));
    }
}

/// The page before joining, or with `join_when_ready` the call itself.
fn with_link() -> Prefill {
    Prefill {
        link: link("room"),
        name: Some(OURSELVES.into()),
        ..Prefill::default()
    }
}

/// A guest whom everybody sees as 参加者E.
fn as_guest(view: &mut View) {
    view.server.is_logged_in.set(false);
    let members = &mut view.call.members;
    members[0].name = "参加者E".into();
    members[1].role = Role::Host;
}

fn not_found() -> Failure {
    Failure::Refused(ErrorCode::NotFound)
}

/// For 18 minutes and 42 seconds.
fn recording(mode: RecordingMode, has_video: bool) -> RecordingState {
    let started_at = UnixMillis(SERVER_CLOCK.now().0 - 1_120_900);
    RecordingState::Recording {
        mode,
        started_at,
        video_started_at: has_video.then_some(started_at),
        video_lost: false,
    }
}

/// A camera that shows nothing but grey.
fn camera(track: &str) -> VideoFeed {
    const WIDTH: usize = 64;
    const HEIGHT: usize = 36;
    let bright = [80; WIDTH * HEIGHT];
    let colors = [128; WIDTH * HEIGHT / 4];
    let color = || Plane {
        bytes: &colors,
        stride: WIDTH / 2,
    };
    let planes = Planes {
        width: WIDTH,
        height: HEIGHT,
        y: Plane {
            bytes: &bright,
            stride: WIDTH,
        },
        u: color(),
        v: color(),
    };
    let picture = Picture {
        pixels: Copier::default().copy(&planes).expect("a small picture"),
        number: 1,
    };
    VideoFeed {
        track: track.into(),
        is_screen: false,
        pictures: watch::channel(Some(picture)).1,
        meter: Arc::default(),
    }
}

/// The call that the views begin with. Whoever is in it has joined before.
fn call() -> CallState {
    let member = |name: &str, role, voice| Member {
        id: ParticipantId(name.into()),
        name: name.into(),
        role,
        is_self: name == OURSELVES,
        voice,
        camera: (name != OURSELVES).then(|| camera(name)),
        screen: None,
    };
    CallState {
        connection: Connection::Online,
        microphone: Microphone::On,
        members: vec![
            member(OURSELVES, Role::Host, Voice::Quiet),
            member("参加者C", Role::Guest, Voice::Speaking),
            member("参加者B", Role::CoHost, Voice::Quiet),
            member("参加者D", Role::Guest, Voice::Muted),
        ],
        recording: Some(recording(RecordingMode::Video, true)),
        guest_entry: GuestEntry::Open,
        recording_access: RecordingAccess::Hosts,
        text_services: None,
        camera: Camera::Off,
        sharing: false,
        signal: 4,
        devices: DeviceChoice::default(),
        microphone_failure: None,
        refused: None,
    }
}

/// The window that the design is drawn for.
const DESIGN: Size<Pixels> = size(px(1440.), px(900.));

struct Wanted {
    directory: String,
    size: Size<Pixels>,
    part: Option<String>,
    names: Vec<String>,
}

impl Wanted {
    fn parse() -> Self {
        let mut arguments = std::env::args().skip(1);
        let mut wanted = Self {
            directory: arguments.next().expect("a directory for the pictures"),
            size: DESIGN,
            part: None,
            names: Vec::new(),
        };
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--size" => {
                    let given = arguments.next().expect("a size");
                    let (width, height) = given.split_once('x').expect("WIDTHxHEIGHT");
                    let points = |text: &str| px(text.parse().expect("a number of points"));
                    wanted.size = size(points(width), points(height));
                }
                "--part" => wanted.part = Some(arguments.next().expect("the name of a part")),
                _ => wanted.names.push(argument),
            }
        }
        wanted
    }

    /// Each view is made when its turn comes, so that a recording has always lasted equally long.
    fn views(self) -> impl Iterator<Item = View> {
        let parts = parts().into_iter();
        let part = self.part;
        let parts: Vec<_> = parts
            .filter(|(name, _)| part.as_ref().is_none_or(|part| part == name))
            .collect();
        assert!(!parts.is_empty(), "there is no such part");
        let is_there = |name: &String| {
            let mut views = parts.iter().flat_map(|(_, part)| &part.views);
            views.any(|(view, _)| view == name)
        };
        for name in &self.names {
            assert!(is_there(name), "there is no view {name}");
        }
        let names = self.names;
        parts
            .into_iter()
            .flat_map(|(_, Part { start, views })| {
                views
                    .into_iter()
                    .map(move |(name, change)| (name, start, change))
            })
            .filter(move |(name, ..)| names.is_empty() || names.iter().any(|one| one == name))
            .map(|(name, start, change)| {
                let mut view = View { name, ..start() };
                change(&mut view);
                view
            })
    }
}

fn main() {
    let wanted = Wanted::parse();
    let directory = wanted.directory.clone();
    std::fs::create_dir_all(&directory).expect("the directory can be made");
    let page = wanted.size;
    // The loop of the app would go on for ever after a panic in it.
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        report(panic);
        std::process::exit(101);
    }));

    let application = gpui_kit::application().with_windowing(WindowingRequest::Headless);
    application.run(move |cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        cx.set_reduce_motion(true);
        cx.spawn(async move |cx| {
            for view in wanted.views() {
                let name = view.name;
                draw(view, page, Path::new(&directory), cx).await;
                println!("{name}");
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

async fn draw(view: View, page: Size<Pixels>, directory: &Path, cx: &mut AsyncApp) {
    let View {
        name,
        prefill,
        first,
        alone,
        server,
        call,
        devices,
        players,
        save_to,
        secrets,
        slept,
        steps,
    } = view;
    let first = first.unwrap_or_else(|| prefill.into());
    let (guest_entry, access) = (call.guest_entry, call.recording_access);
    server.set_text_services(call.text_services.clone());
    server.call.send_replace(call);
    // The meeting and its link follow the call, so that a view has to set it in one place only.
    server.set_guest_entry(guest_entry);
    server.set_recording_access(access);
    let outside = Outside {
        devices,
        players: players.make(),
        secrets,
        now: Rc::new(move || SystemTime::now() + slept.get()),
        ..Outside::in_background(Equipment::Synthetic(Colour::Red), save_to)
    };
    if server.is_logged_in.get() {
        let kept = Kept {
            login: Some(KeptLogin {
                token: LoginToken(LOGIN.into()),
                name: OURSELVES.into(),
            }),
            mark: Some(DeviceMark(MARK.into())),
        };
        let written = cx.update(|cx| outside.logins.write(&kept, cx));
        written.await.expect("it is only kept in memory");
    }
    let hidden = cx.update(|cx| {
        let bounds = Bounds::centered(None, page, cx);
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Leaves the whole window to the page.
            titlebar: Some(TitlebarOptions {
                appears_transparent: true,
                ..TitlebarOptions::default()
            }),
            show: false,
            focus: false,
            ..WindowOptions::default()
        }
    });
    let window = match alone {
        Some(part) => {
            let opening = cx.update(|cx| {
                gpui_kit::open_window(hidden, cx, move |window, cx| {
                    let part = part(window, cx);
                    cx.new(|_| parts::Alone(part))
                })
            });
            opening.await.map(|(window, _view)| window)
        }
        None => {
            let opening = cx.update(|cx| {
                let shared = Shared::new(server, outside, cx);
                gpui_kit::open_window(hidden, cx, |window, cx| {
                    cx.new(|cx| AppView::new(shared, first, window, cx))
                })
            });
            opening.await.map(|(window, _view)| window)
        }
    };
    let window = window.expect("the window opens");
    window
        // AppKit gives a new window a point more than it was asked for.
        .update(cx, |_, window, _| window.resize(page))
        .expect("the window is open");
    // A hidden window draws nothing by itself.
    settle(window, cx).await;
    window
        .update(cx, |_, window, cx| {
            // The design shows nothing with the keyboard in it.
            window.blur(cx);
            // Nor under the pointer. Without this it is where that of the Mac happens to be.
            window.pointer_move(point(px(1.), px(1.)), None, cx);
            window.render_frame(cx);
        })
        .expect("the window is still open");
    settle(window, cx).await;
    for step in steps {
        match step {
            Step::With(id, gesture) => perform(id, gesture, window, page, cx).await,
            Step::Do(act) => window
                .update(cx, |_, window, cx| act(window, cx))
                .expect("the window is still open"),
            Step::Happens(happens) => happens(),
            Step::Wait(time) => cx.background_executor().timer(time).await,
        }
        settle(window, cx).await;
    }
    window
        .update(cx, |_, window, _| {
            assert_eq!(window.viewport_size(), page);
            save(window, &directory.join(name));
            window.remove_window();
        })
        .expect("the window is still open");
}

async fn perform(
    id: &'static str,
    gesture: Gesture,
    window: AnyWindowHandle,
    page: Size<Pixels>,
    cx: &mut AsyncApp,
) {
    // Some things go away when the window becomes small, or narrow, so it only becomes larger if it has to.
    for larger in [
        size(page.width, page.height.max(DESIGN.height)),
        size(page.width, DESIGN.height * 2.),
        page.max(&DESIGN),
    ] {
        if !is_in_sight(id, window, cx) {
            resize(window, larger, cx).await;
        }
    }
    assert!(is_in_sight(id, window, cx), "nobody can see {id}");
    window
        .update(cx, |_, window, cx| match gesture {
            Gesture::Press => {
                window.click(id, cx);
                window.pointer_move(point(px(1.), px(1.)), None, cx);
                window.blur(cx);
            }
            Gesture::Focus => window.click(id, cx),
            Gesture::Hover => window.hover(id, cx),
            Gesture::Hold => {
                let middle = window.find(id).bounds().center();
                window.pointer_move(middle, None, cx);
                window.pointer_down(middle, MouseButton::Left, cx);
            }
        })
        .expect("the window is still open");
    settle(window, cx).await;
    resize(window, page, cx).await;
}

/// Its middle, where somebody presses it.
fn is_in_sight(id: &'static str, window: AnyWindowHandle, cx: &mut AsyncApp) -> bool {
    let looking = window.update(cx, |_, window, _| {
        let sight = Bounds::from_corners(Point::default(), window.viewport_size().into());
        let one = window.try_find(id);
        one.is_some_and(|one| one.visible() && sight.contains(&one.bounds().center()))
    });
    looking.expect("the window is still open")
}

async fn resize(window: AnyWindowHandle, to: Size<Pixels>, cx: &mut AsyncApp) {
    let is_new = window
        .update(cx, |_, window, _| {
            let is_new = window.viewport_size() != to;
            window.resize(to);
            is_new
        })
        .expect("the window is still open");
    if is_new {
        settle(window, cx).await;
    }
}

async fn settle(window: AnyWindowHandle, cx: &mut AsyncApp) {
    for _ in 0..5 {
        cx.background_executor()
            .timer(Duration::from_millis(150))
            .await;
        window
            .update(cx, |_, window, cx| window.render_frame(cx))
            .expect("the window is still open");
    }
}

fn save(window: &Window, path: &Path) {
    let picture = window.render_to_image().expect("a picture of our window");
    picture
        .save(path.with_extension("png"))
        .expect("the picture is saved");
    let scale = window.scale_factor();
    let points = |length: f32| (length / scale * 100.).round() / 100.;
    let boxes: Vec<_> = window
        .painted_quads()
        .into_iter()
        .map(|quad| {
            let Bounds { origin, size } = quad.bounds;
            let sides = [origin.x, origin.y, size.width, size.height];
            json!({
                "box": sides.map(|side| points(side.0)).to_vec(),
                "border": points(quad.border_widths.top.0),
                "radius": points(quad.corner_radii.top_left.0),
            })
        })
        .collect();
    let json = serde_json::to_string(&boxes).expect("plain values");
    std::fs::write(path.with_extension("json"), json).expect("the boxes are saved");
}
