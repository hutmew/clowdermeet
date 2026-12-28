//! The player by itself, for whoever wants something played from a certain second. `records.rs` has the one in the list.

use clowdermeet_desktop::backend::FileOf;
use clowdermeet_desktop::playback::PlayState;
use clowdermeet_desktop::ui::player::{HasPlayer, PlayerView, Source, stop_others};
use clowdermeet_protocol::{RecordingFile, RecordingFileKind, RecordingId, Role};
use gpui_kit::prelude::*;
use gpui_kit::{Context, FocusHandle, TestAppContext, div};

use super::support::fake::{FakeServer, recorded};
use super::support::player::{FakePlayer, FakePlayers};
use super::*;

/// Something else than the list that has a player.
struct Reader {
    shared: Shared,
    opener: FocusHandle,
    player: Option<Entity<PlayerView>>,
}

impl HasPlayer for Reader {
    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.player = None;
        cx.notify();
    }
}

impl Reader {
    fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
        Self {
            shared,
            opener: cx.focus_handle(),
            player: None,
        }
    }

    fn play(&mut self, name: &str, begin: f64, window: &mut Window, cx: &mut Context<Self>) {
        stop_others(cx);
        let source = Source {
            of: FileOf {
                recording: RecordingId("last".into()),
                name: name.into(),
                session: None,
            },
            file: RecordingFile {
                name: name.into(),
                size_bytes: 1000,
                kind: RecordingFileKind::MixedAudio,
            },
            label: "全員の音声（ミックス）".into(),
            seconds: 1080.,
        };
        let (opener, shared) = (self.opener.clone(), self.shared.clone());
        self.player = Some(cx.new(|cx| PlayerView::new(source, begin, opener, shared, window, cx)));
        cx.notify();
    }
}

impl Render for Reader {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().children(self.player.clone())
    }
}

struct Opened {
    window: AnyWindowHandle,
    reader: Entity<Reader>,
}

impl Opened {
    fn new(cx: &mut TestAppContext, shared: &Shared) -> Self {
        let shared = shared.clone();
        let (window, reader) = open(cx, |_, cx| cx.new(|cx| Reader::new(shared, cx)));
        Self { window, reader }
    }

    fn play(&self, cx: &mut TestAppContext, name: &'static str, begin: f64) {
        let reader = self.reader.clone();
        cx.update_window(self.window, |_, window, cx| {
            reader.update(cx, |reader, cx| reader.play(name, begin, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn view(&self, cx: &mut TestAppContext) -> Entity<PlayerView> {
        self.reader
            .read_with(cx, |reader, _| reader.player.clone())
            .expect("it has a player")
    }
}

/// An app with nothing open yet, and the players of its Mac.
fn app(cx: &mut TestAppContext) -> (Shared, Rc<FakePlayers>) {
    cx.update(gpui_kit::init);
    let (server, mac) = (FakeServer::new(Role::Host), Mac::with_login(cx));
    let shared = cx.update(|cx| shared(&server, &mac, cx));
    (shared, mac.players)
}

fn present(players: &FakePlayers) -> Rc<FakePlayer> {
    players.present().expect("something plays")
}

fn place(player: &FakePlayer) -> (PlayState, f64) {
    let playback = player.playback.borrow();
    (playback.state, playback.at)
}

#[gpui_kit::test]
fn it_begins_at_the_second_that_was_asked_for(cx: &mut TestAppContext) {
    let (shared, players) = app(cx);
    let one = Opened::new(cx, &shared);
    one.play(cx, "mixed.wav", 72.4);
    let player = present(&players);
    assert_eq!(player.places.take(), [72.4]);
    assert_eq!(place(&player), (PlayState::Playing, 72.4));
    // Nothing had to be played for that.
    let time = |cx: &mut TestAppContext| value(cx, one.window, "player-line");
    assert_eq!(time(cx), "1:12 / 18:00");

    one.play(cx, "mixed.wav", 0.);
    assert_eq!(present(&players).places.take(), [0_f64; 0], "it is there");
}

#[gpui_kit::test]
fn it_goes_exactly_to_another_second(cx: &mut TestAppContext) {
    let (shared, players) = app(cx);
    let one = Opened::new(cx, &shared);
    one.play(cx, "mixed.wav", 0.);
    let (player, view) = (present(&players), one.view(cx));
    view.update(cx, |view, cx| view.go_to(65.25, cx));
    assert_eq!(place(&player), (PlayState::Playing, 65.25));
    // It stands still if it did before, until somebody wants it to play.
    click(cx, one.window, "player-toggle");
    view.update(cx, |view, cx| view.go_to(3.5, cx));
    assert_eq!(place(&player), (PlayState::Paused, 3.5));
    view.update(cx, |view, cx| view.play(cx));
    assert_eq!(place(&player), (PlayState::Playing, 3.5));
    view.update(cx, |view, cx| view.play(cx));
    assert_eq!(place(&player), (PlayState::Playing, 3.5), "no toggle");

    // After the end it goes on from that place, and not from the beginning.
    player.play_until(1080.);
    player.set_state(PlayState::Ended);
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        view.go_to(40., cx);
        view.play(cx);
    });
    assert_eq!(place(&player), (PlayState::Playing, 40.));
    assert_eq!(players.opened.borrow().len(), 1);
}

/// Whoever has it: another window, or the list of the recordings.
#[gpui_kit::test]
fn only_one_of_all_plays(cx: &mut TestAppContext) {
    let (shared, players) = app(cx);
    let [one, other] = [(); 2].map(|()| Opened::new(cx, &shared));
    let count = |players: &FakePlayers| {
        let opened = players.opened.borrow();
        opened.iter().filter(|player| player.is_there()).count()
    };
    one.play(cx, "a.wav", 10.);
    other.play(cx, "b.wav", 20.);
    assert_eq!(count(&players), 1);
    assert_eq!(present(&players).of.name, "b.wav");
    assert!(!is_shown(cx, one.window, "player") && is_shown(cx, other.window, "player"));
    one.play(cx, "a.wav", 30.);
    assert_eq!(count(&players), 1);
    assert!(is_shown(cx, one.window, "player") && !is_shown(cx, other.window, "player"));
    // Another one in the same place takes nothing from itself.
    one.play(cx, "b.wav", 0.);
    assert_eq!(count(&players), 1);
    assert!(is_shown(cx, one.window, "player"));

    // A window that is closed has nothing to let go of any more.
    cx.update_window(one.window, |_, window, _| window.remove_window())
        .unwrap();
    drop(one);
    // What nobody holds any more goes away after something has happened.
    cx.update(|_| ());
    assert_eq!(count(&players), 0);
    other.play(cx, "a.wav", 0.);
    assert_eq!(count(&players), 1);
}

#[gpui_kit::test]
fn the_list_and_somebody_else_do_not_play_together(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server
        .recordings
        .replace(vec![recorded("last", UnixMillis(1_797_915_600_000))]);
    let (window, mac) = open_home(cx, &server);
    click(cx, window, "recordings-room");
    let reader = {
        let shared = cx.update(|cx| shared(&server, &mac, cx));
        Opened::new(cx, &shared)
    };
    reader.play(cx, "a.wav", 10.);
    let from_there = present(&mac.players);
    click(cx, window, "play-last-last-mixed.wav");
    assert!(!from_there.is_there() && !is_shown(cx, reader.window, "player"));
    assert!(is_shown(cx, window, "player"));
    let from_the_list = present(&mac.players);
    reader.play(cx, "a.wav", 10.);
    assert!(!from_the_list.is_there() && !is_shown(cx, window, "player"));
}
