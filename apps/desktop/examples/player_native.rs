//! Plays recordings with the player of macOS, from a small server in here, and looks whether it does what our own code
//! relies on. The player is mute, no window is shown, and the app never becomes the active one.
//!
//!     cargo run -p clowdermeet-desktop --example player_native -- [--picture PICTURE.png] [FILE...]
//!
//! It makes a sound of its own, takes a video of Egress from the tests of the recorder, and plays the given WAV and MP4
//! files too: those in the folder of a recording, for instance. That takes about a minute for each.

use std::cell::RefCell;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as Part, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use clowdermeet_desktop::api::Api;
use clowdermeet_desktop::backend::{Backend, FileOf, Online};
use clowdermeet_desktop::call::pixels::PixelBuffer;
use clowdermeet_desktop::call::{Colour, Equipment};
use clowdermeet_desktop::playback::system::SystemPlayer;
use clowdermeet_desktop::playback::{Opening, PlayState, Playback, Player as _, SoundSink};
use clowdermeet_protocol::{RecordingFile, RecordingFileKind, RecordingId};
use futures_util::stream;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AsyncApp, Context, ObjectFit, Window, WindowOptions, WindowingRequest, div,
    surface,
};
use objc2_core_video::{CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;

const RATE: u32 = 48_000;
/// Our own sound. Long enough that the player must not have all of it.
const MINUTES: u32 = 10;

fn main() {
    let mut files = Vec::new();
    let mut picture = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--picture" => picture = arguments.next().map(PathBuf::from),
            _ => files.push(PathBuf::from(argument)),
        }
    }
    let egress = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/recorder/tests/data/egress.mp4"
    );
    let mut recordings = vec![Recording::of_our_own(), Recording::read(Path::new(egress))];
    recordings.extend(files.iter().map(|file| Recording::read(file)));

    let runtime = Runtime::new().unwrap();
    let server = Server::start(&runtime);
    let api = Api::new(format!("http://{}", server.address).parse().unwrap()).unwrap();
    let equipment = Equipment::Synthetic(Colour::Red);
    let backend: Rc<dyn Backend> = Rc::new(Online::new(runtime.handle().clone(), api, equipment));

    let application = gpui_kit::application().with_windowing(WindowingRequest::Headless);
    application.run(move |cx| {
        gpui_kit::init(cx);
        let screen = Screen::default();
        let hidden = WindowOptions {
            show: false,
            focus: false,
            ..Default::default()
        };
        let shown = screen.clone();
        let opening = gpui_kit::open_window(hidden, cx, |_, cx| cx.new(|_| shown));
        cx.spawn(async move |cx| {
            let (window, _) = opening.await.expect("the window opens");
            for recording in recordings {
                println!("\n{}", recording.file.name);
                let stage = Stage {
                    server: &server,
                    backend: &backend,
                    recording,
                    cx: cx.clone(),
                };
                stage.check(window, &screen, picture.as_deref()).await;
            }
            println!("\nall checks passed");
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

struct Recording {
    file: RecordingFile,
    bytes: Arc<Vec<u8>>,
    is_our_own: bool,
}

impl Recording {
    fn read(path: &Path) -> Self {
        let bytes = std::fs::read(path).expect("the file can be read");
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let kind = match name.ends_with(".wav") {
            true => RecordingFileKind::MixedAudio,
            false => RecordingFileKind::CompositeVideo,
        };
        Self::new(name, kind, bytes)
    }

    /// Quiet, but for one loud sample at the beginning of each second.
    fn of_our_own() -> Self {
        let length = MINUTES * 60 * RATE * 2;
        let mut bytes = Vec::with_capacity(length as usize + 44);
        bytes.extend(b"RIFF");
        bytes.extend((length + 36).to_le_bytes());
        bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        bytes.extend(RATE.to_le_bytes());
        bytes.extend((RATE * 2).to_le_bytes());
        bytes.extend(b"\x02\0\x10\0data");
        bytes.extend(length.to_le_bytes());
        for sample in 0..MINUTES * 60 * RATE {
            let value: i16 = if sample % RATE == 0 { 20_000 } else { 100 };
            bytes.extend(value.to_le_bytes());
        }
        let own = Self::new("own.wav".into(), RecordingFileKind::MixedAudio, bytes);
        Self {
            is_our_own: true,
            ..own
        }
    }

    fn new(name: String, kind: RecordingFileKind, bytes: Vec<u8>) -> Self {
        let size_bytes = bytes.len() as u64;
        Self {
            file: RecordingFile {
                name,
                size_bytes,
                kind,
            },
            bytes: Arc::new(bytes),
            is_our_own: false,
        }
    }

    fn has_pictures(&self) -> bool {
        self.file.kind == RecordingFileKind::CompositeVideo
    }
}

/// The part of our server that gives out files.
struct Server {
    address: SocketAddr,
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    bytes: Mutex<Arc<Vec<u8>>>,
    /// Answers that somebody still reads.
    open: AtomicUsize,
    questions: AtomicUsize,
    sent: AtomicU64,
    breaks_off: AtomicBool,
    /// How long each piece takes, in milliseconds.
    delay: AtomicU64,
}

impl Server {
    fn start(runtime: &Runtime) -> Self {
        let shared = Arc::new(Shared::default());
        let route = get(file).with_state(shared.clone());
        let router = Router::new().route("/api/recordings/{id}/files/{name}", route);
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let address = listener.local_addr().unwrap();
        runtime.spawn(async move { axum::serve(listener, router).await });
        Self { address, shared }
    }

    fn open(&self) -> usize {
        self.shared.open.load(Ordering::SeqCst)
    }
}

struct Answering(Arc<Shared>);

impl Drop for Answering {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn file(
    State(shared): State<Arc<Shared>>,
    Part(_): Part<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let bytes = shared.bytes.lock().unwrap().clone();
    let range = headers[header::RANGE].to_str().unwrap();
    let (first, last) = range
        .strip_prefix("bytes=")
        .unwrap()
        .split_once('-')
        .unwrap();
    let (first, last): (usize, usize) = (first.parse().unwrap(), last.parse().unwrap());
    let told = format!("bytes {first}-{last}/{}", bytes.len());
    shared.open.fetch_add(1, Ordering::SeqCst);
    shared.questions.fetch_add(1, Ordering::SeqCst);
    let answering = Answering(shared);
    let pieces = stream::unfold((answering, first), move |(answering, at)| {
        let bytes = bytes.clone();
        async move {
            let shared = &answering.0;
            tokio::time::sleep(Duration::from_millis(shared.delay.load(Ordering::SeqCst))).await;
            if shared.breaks_off.load(Ordering::SeqCst) {
                return Some((Err("it breaks off"), (answering, at)));
            }
            let end = (at + 16 * 1024).min(last + 1);
            let piece = (at < end).then(|| bytes[at..end].to_vec())?;
            shared.sent.fetch_add(piece.len() as u64, Ordering::SeqCst);
            Some((Ok(piece), (answering, end)))
        }
    });
    let headers = [(header::CONTENT_RANGE, told)];
    (
        StatusCode::PARTIAL_CONTENT,
        headers,
        Body::from_stream(pieces),
    )
        .into_response()
}

/// In place of the call.
#[derive(Default)]
struct Heard {
    samples: AtomicUsize,
    channels: AtomicUsize,
    rate: AtomicUsize,
    loudest: AtomicUsize,
    /// When each loud sample came.
    marks: Mutex<Vec<Instant>>,
}

impl SoundSink for Heard {
    fn push(&self, samples: &[i16], rate: u32, channels: u32) {
        let now = Instant::now();
        let loud = samples.iter().position(|sample| *sample > 10_000);
        if let Some(place) = loud {
            let into = Duration::from_secs(1) * place as u32 / (rate * channels);
            self.marks.lock().unwrap().push(now + into);
        }
        let loudest = samples.iter().map(|sample| sample.unsigned_abs()).max();
        self.loudest
            .fetch_max(loudest.unwrap_or(0).into(), Ordering::SeqCst);
        self.samples.fetch_add(samples.len(), Ordering::SeqCst);
        self.rate.store(rate as usize, Ordering::SeqCst);
        self.channels.store(channels as usize, Ordering::SeqCst);
    }
}

impl Heard {
    fn seconds(&self) -> f64 {
        let channels = self.channels.load(Ordering::SeqCst).max(1);
        let rate = self.rate.load(Ordering::SeqCst).max(1);
        self.samples.load(Ordering::SeqCst) as f64 / (channels * rate) as f64
    }
}

/// Where the pictures are drawn.
#[derive(Clone, Default)]
struct Screen(Rc<RefCell<Option<PixelBuffer>>>);

impl Render for Screen {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(self.0.borrow().as_ref().map(|picture| {
                surface(picture.for_drawing())
                    .object_fit(ObjectFit::Contain)
                    .size_full()
            }))
    }
}

struct Stage<'a> {
    server: &'a Server,
    backend: &'a Rc<dyn Backend>,
    recording: Recording,
    cx: AsyncApp,
}

/// What was seen while something played.
struct Seen {
    end: Playback,
    /// Seconds that it has got on.
    played: f64,
    took: Duration,
    /// The longest time for which it stood still.
    stop: Duration,
    ahead: f64,
    pictures: Vec<PixelBuffer>,
    /// The place at each moment.
    places: Vec<(Instant, f64)>,
}

impl Stage<'_> {
    /// As during a call if there is somewhere for the sound to go. The player itself never makes one.
    fn open(&self, sound: Option<Arc<Heard>>) -> SystemPlayer {
        *self.server.shared.bytes.lock().unwrap() = self.recording.bytes.clone();
        let opening = Opening {
            backend: self.backend.clone(),
            of: FileOf {
                recording: RecordingId("recording".into()),
                name: self.recording.file.name.clone(),
                session: None,
            },
            file: self.recording.file.clone(),
            seconds: 60.,
            sound: sound.map(|sound| sound as Arc<dyn SoundSink>),
            mute: true,
            app: self.cx.clone(),
        };
        let player = SystemPlayer::open(opening);
        assert!(player.is_mute());
        player
    }

    async fn sleep(&self, time: Duration) {
        self.cx.background_executor().timer(time).await;
    }

    /// Looks as often as a window would draw.
    async fn watch(
        &self,
        player: &SystemPlayer,
        longest: f64,
        mut until: impl FnMut(Playback) -> bool,
    ) -> Seen {
        let playback = player.watch();
        let (start, begin) = (Instant::now(), playback.borrow().at);
        let (mut last, mut moved) = (begin, start);
        let mut seen = Seen {
            end: *playback.borrow(),
            played: 0.,
            took: Duration::ZERO,
            stop: Duration::ZERO,
            ahead: 0.,
            pictures: Vec::new(),
            places: Vec::new(),
        };
        loop {
            self.sleep(Duration::from_millis(8)).await;
            seen.pictures.extend(player.picture());
            seen.end = *playback.borrow();
            seen.ahead = seen.ahead.max(player.ahead());
            seen.places.push((Instant::now(), player.place()));
            if seen.end.at != last {
                (last, moved) = (seen.end.at, Instant::now());
            }
            seen.stop = seen.stop.max(moved.elapsed());
            seen.took = start.elapsed();
            seen.played = seen.end.at - begin;
            if until(seen.end) || seen.took.as_secs_f64() > longest {
                return seen;
            }
        }
    }

    async fn check(&self, window: AnyWindowHandle, screen: &Screen, save_to: Option<&Path>) {
        let has_pictures = self.recording.has_pictures();
        let shared = &self.server.shared;

        let player = self.open(None);
        let opened = self
            .watch(&player, 5., |now| now.state == PlayState::Playing)
            .await;
        println!("plays after {:?}", opened.took);
        assert_eq!(opened.end.state, PlayState::Playing);
        let seen = self.watch(&player, 4., |_| false).await;
        let length = seen.end.length.expect("the file has told its length");
        println!("{length:.2} s long; {}", seen.told());
        assert!(
            (3.8..4.2).contains(&seen.played),
            "it plays as fast as time goes"
        );
        self.fits(&seen, has_pictures);
        if let Some(picture) = seen.pictures.last() {
            let picture = picture.for_drawing();
            let size = (
                CVPixelBufferGetWidth(&picture),
                CVPixelBufferGetHeight(&picture),
            );
            println!("pictures of {size:?}");
            screen.0.replace(seen.pictures.last().cloned());
            window
                .update(&mut self.cx.clone(), |_, window, cx| {
                    window.render_frame(cx);
                    let image = window
                        .render_to_image()
                        .expect("a picture of our own window");
                    if let Some(place) = save_to {
                        image.save(place).expect("the picture is saved");
                    }
                })
                .unwrap();
        }

        player.pause();
        self.sleep(Duration::from_millis(300)).await;
        let paused = player.watch().borrow().at;
        for share in [0.5, 0.2, 0.8] {
            let place = length * share;
            player.go_to(place);
            let seen = self.watch(&player, 1.5, |_| false).await;
            assert_eq!(seen.end.state, PlayState::Paused);
            assert!(
                (seen.end.at - place).abs() < 0.05,
                "{place}: {:?}",
                seen.end
            );
            assert_eq!(
                !seen.pictures.is_empty(),
                has_pictures,
                "also shown while it is paused"
            );
            println!(
                "paused at {paused:.2} s, went to {place:.2} s, {:.2} s ahead",
                seen.ahead
            );
        }
        drop(player);
        self.is_over().await;

        // This one has nothing yet of what comes later. It is sent to a place before it is open.
        let player = self.open(None);
        player.go_to(length * 0.4);
        let seen = self.watch(&player, 3., |_| false).await;
        println!("from {:.2} s on: {}", length * 0.4, seen.told());
        assert!((2.5..3.1).contains(&seen.played));
        self.fits(&seen, has_pictures);

        if length > 40. {
            player.pause();
            self.sleep(Duration::from_secs(6)).await;
            println!(
                "after a pause of 6 s {} answers are open",
                self.server.open()
            );
            assert_eq!(self.server.open(), 0);
            player.play();
            let seen = self.watch(&player, 14., |_| false).await;
            println!("after the pause: {}", seen.told());
            assert!(seen.played > 13.5);
            self.fits(&seen, has_pictures);

            shared.delay.store(4_000, Ordering::SeqCst);
            player.go_to(length * 0.6);
            self.sleep(Duration::from_secs(3)).await;
            shared.delay.store(0, Ordering::SeqCst);
            let seen = self.watch(&player, 6., |_| false).await;
            println!("after a server that was slow for 3 s: {}", seen.told());
            assert!(seen.played > 3.);
        }

        player.go_to(length - 1.);
        let seen = self
            .watch(&player, 4., |now| now.state == PlayState::Ended)
            .await;
        println!("ends {:?} after going to the last second", seen.took);
        assert_eq!(seen.end.state, PlayState::Ended);
        assert!(length - seen.end.at < 0.3, "{:?}", seen.end);
        player.play();
        let seen = self.watch(&player, 2., |_| false).await;
        assert_eq!(seen.end.state, PlayState::Playing);
        println!(
            "again from the beginning, and is at {:.2} s after 2 s",
            seen.end.at
        );
        assert!((1.0..2.1).contains(&seen.end.at));
        // Somebody chooses a place after the end. It goes on from there, and not from the beginning.
        player.go_to(length - 1.);
        self.watch(&player, 4., |now| now.state == PlayState::Ended)
            .await;
        let place = length * 0.3;
        player.go_to(place);
        assert_eq!(player.watch().borrow().state, PlayState::Paused);
        player.play();
        let seen = self.watch(&player, 2., |_| false).await;
        println!("from its end it went to {place:.2} s: {}", seen.told());
        assert_eq!(seen.end.state, PlayState::Playing);
        assert!((1.0..2.1).contains(&(seen.end.at - place)));
        drop(player);
        self.is_over().await;

        self.check_sound().await;
        self.check_the_end_of_the_right(length).await;
    }

    fn fits(&self, seen: &Seen, has_pictures: bool) {
        assert!(
            seen.stop < Duration::from_millis(400),
            "it never stands still"
        );
        assert!(seen.ahead < 10.5, "it has too much");
        let expected = if has_pictures {
            seen.took.as_secs_f64() * 25.
        } else {
            0.
        };
        assert!(seen.pictures.len() as f64 >= expected);
    }

    async fn is_over(&self) {
        self.sleep(Duration::from_millis(100)).await;
        let sent = self.server.shared.sent.load(Ordering::SeqCst);
        self.sleep(Duration::from_millis(500)).await;
        assert_eq!(self.server.shared.sent.load(Ordering::SeqCst), sent);
        assert_eq!(
            self.server.open(),
            0,
            "nothing is read for a player that is gone"
        );
    }

    async fn check_sound(&self) {
        let heard = Arc::new(Heard::default());
        let player = self.open(Some(heard.clone()));
        let seen = self.watch(&player, 5., |_| false).await;
        assert_eq!(seen.end.state, PlayState::Playing);
        println!(
            "during a call: {}; {:.2} s of sound arrived at {} Hz with {} channels, the loudest is {}",
            seen.told(),
            heard.seconds(),
            heard.rate.load(Ordering::SeqCst),
            heard.channels.load(Ordering::SeqCst),
            heard.loudest.load(Ordering::SeqCst),
        );
        if self.recording.is_our_own {
            let marks = heard.marks.lock().unwrap().clone();
            let early = marks.iter().enumerate().filter_map(|(second, mark)| {
                let (_, place) = seen.places.iter().find(|(moment, _)| moment >= mark)?;
                Some(((second as f64 - place) * 1000.).round())
            });
            println!(
                "each second came so many ms before the place: {:?}",
                early.collect::<Vec<_>>()
            );
            assert_eq!(heard.loudest.load(Ordering::SeqCst), 20_000);
        }
        if !self.recording.has_pictures() {
            assert!((heard.seconds() - seen.played).abs() < 1.);
        }
        drop(player);
        let before = heard.samples.load(Ordering::SeqCst);
        self.sleep(Duration::from_secs(1)).await;
        assert_eq!(
            heard.samples.load(Ordering::SeqCst),
            before,
            "the sound ends with the player"
        );
        self.is_over().await;
    }

    async fn check_the_end_of_the_right(&self, length: f64) {
        let shared = &self.server.shared;
        let player = self.open(None);
        self.watch(&player, 2., |_| false).await;
        shared.breaks_off.store(true, Ordering::SeqCst);
        player.go_to(length * 0.7);
        let seen = self
            .watch(&player, 5., |now| now.state == PlayState::Failed)
            .await;
        println!(
            "after the bytes have broken off: {:?} after {:?}",
            seen.end.state, seen.took
        );
        shared.breaks_off.store(false, Ordering::SeqCst);
        if length > 20. {
            assert_eq!(seen.end.state, PlayState::Failed);
        }
        drop(player);
        self.is_over().await;
    }
}

impl Seen {
    fn told(&self) -> String {
        let Self {
            played,
            took,
            stop,
            ahead,
            pictures,
            ..
        } = self;
        let pictures = pictures.len();
        format!(
            "{played:.2} s in {took:.2?}, stood still for {stop:.2?} at most, {ahead:.2} s ahead, {pictures} pictures"
        )
    }
}
