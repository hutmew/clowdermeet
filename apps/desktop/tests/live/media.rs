//! Cameras, screens and devices in a call with the real media server, and the sound of a recording that somebody plays
//! meanwhile. The pictures are drawn and the sounds are made up, so no device is opened.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clowdermeet_desktop::api::Api;
use clowdermeet_desktop::call::pixels::PixelBuffer;
use clowdermeet_desktop::call::synthetic::{
    Clock, SAMPLE_RATE, SyntheticScreen, Tone, amplitude_at, count_corners, devices, find_clock,
};
use clowdermeet_desktop::call::{
    self, AskForDevice, Call, CallError, CallState, Camera, Choices, Colour, Command, Connection,
    DeviceId, DeviceKind, Equipment, MediaFailure, Member, Microphone, Permissions, Refusal,
    VideoFeed, Voice,
};
use clowdermeet_desktop::permission::Permission;
use clowdermeet_desktop::playback::SoundSink;
use clowdermeet_protocol::{InviteToken, JoinResponse};
use futures_util::StreamExt as _;
use livekit::prelude::*;
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};

use super::support::stack::server;
use super::{Client, Way, alone, until_state, way_to};

const HD: (usize, usize) = (1280, 720);

fn camera_on() -> Choices {
    Choices {
        camera: true,
        ..Choices::default()
    }
}

async fn join(invite: &InviteToken, name: &str) -> JoinResponse {
    let api = Api::new(server().parse().unwrap()).unwrap();
    let (joined, _) = api.join(invite, name.into(), None).await.unwrap();
    joined
}

/// Somebody in the call. Dropping it leaves.
struct Person {
    call: Call,
    _leave: watch::Sender<()>,
}

impl Person {
    async fn come(invite: &InviteToken, name: &str, colour: Colour, choices: Choices) -> Self {
        let joined = join(invite, name).await;
        Self::enter(&joined, colour, choices, Permissions::granted()).await
    }

    async fn enter(
        joined: &JoinResponse,
        colour: Colour,
        choices: Choices,
        permissions: Permissions,
    ) -> Self {
        let leave = watch::Sender::new(());
        let equipment = Equipment::Synthetic(colour);
        let (_page, choices) = watch::channel(choices);
        let call = call::connect(joined, equipment, choices, permissions, leave.subscribe());
        Self {
            call: call.await.unwrap(),
            _leave: leave,
        }
    }

    fn send(&self, command: Command) {
        self.call.control.send(command);
    }

    async fn until(&mut self, what: &str, reached: impl FnMut(&CallState) -> bool) {
        until_state(&mut self.call.state, what, reached).await;
    }

    /// Waits until somebody shows something, and gives the pictures.
    async fn sees(
        &mut self,
        what: &str,
        find: impl Fn(&CallState) -> Option<VideoFeed>,
    ) -> VideoFeed {
        self.until(what, |state| find(state).is_some()).await;
        find(&self.call.state.borrow()).unwrap()
    }

    async fn leave(mut self) {
        self.send(Command::Leave);
        let over = |state: &CallState| matches!(state.connection, Connection::Ended(_));
        self.until("it is over", over).await;
    }
}

fn member<'a>(state: &'a CallState, name: &str) -> Option<&'a Member> {
    state.members.iter().find(|member| member.name == name)
}

fn camera_of(name: &str) -> impl Fn(&CallState) -> Option<VideoFeed> {
    move |state| member(state, name)?.camera.clone()
}

fn screen_of(name: &str) -> impl Fn(&CallState) -> Option<VideoFeed> {
    move |state| member(state, name)?.screen.clone()
}

/// Waits for a picture that fits. The first ones after a start are often small, until WebRTC knows what the network
/// can carry.
async fn until_picture(feed: &VideoFeed, what: &str, fits: impl Fn(&PixelBuffer) -> bool) {
    let mut pictures = feed.pictures.clone();
    let mut last = None;
    let fitting = async {
        loop {
            let picture = pictures.borrow_and_update().clone();
            if let Some(picture) = picture {
                if fits(&picture.pixels) {
                    return;
                }
                let clock = find_clock(&picture.pixels, false);
                last = Some((picture.number, picture.pixels.size(), clock));
            }
            if pictures.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    };
    let in_time = timeout(Duration::from_secs(20), fitting).await;
    assert!(in_time.is_ok(), "{what}: the last picture was {last:?}");
}

fn clock(picture: &PixelBuffer, colour: Colour) -> Option<Clock> {
    find_clock(picture, false).filter(|clock| clock.colour == colour && clock.time.is_some())
}

/// What a clock shows at this moment.
fn time_now() -> u16 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    (now.as_millis() / 10) as u16
}

/// The clock of somebody goes on in their pictures, and is less than a second behind.
async fn clock_goes_on(feed: &VideoFeed, colour: Colour) {
    let time = Mutex::new(None);
    until_picture(feed, "a clock", |picture| {
        let now = clock(picture, colour).and_then(|clock| clock.time);
        *time.lock().unwrap() = now;
        now.is_some()
    })
    .await;
    let first = time.into_inner().unwrap().unwrap();
    assert!(time_now().wrapping_sub(first) < 100);
    let start = Instant::now();
    until_picture(feed, "the clock goes on", |picture| {
        let now = clock(picture, colour).and_then(|clock| clock.time);
        // In steps of 10 ms, and it starts over now and then.
        now.is_some_and(|now| (50..1000).contains(&now.wrapping_sub(first)))
    })
    .await;
    assert!(start.elapsed() < Duration::from_secs(5));
}

/// The whole camera of somebody in full size.
fn is_whole_camera(picture: &PixelBuffer, colour: Colour, size: (usize, usize)) -> bool {
    let is_left = |clock: Clock| (24..=28).contains(&clock.left);
    picture.size() == size
        && count_corners(picture) == 4
        && clock(picture, colour).is_some_and(is_left)
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn people_see_each_other_and_a_camera_goes_off_and_on_again() {
    let _alone = alone();
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        // One comes with the camera on, and the other switches it on later.
        let mut red = Person::come(&invite, "参加者A", Colour::Red, camera_on()).await;
        let mut blue = Person::come(&invite, "参加者B", Colour::Blue, Choices::default()).await;
        assert_eq!(blue.call.state.borrow().camera, Camera::Off);
        blue.send(Command::SetCamera(true));
        blue.until("the camera is on", |state| state.camera == Camera::On)
            .await;
        for (person, other, colour) in [
            (&mut red, "参加者B", Colour::Blue),
            (&mut blue, "参加者A", Colour::Red),
        ] {
            let feed = person.sees("the other camera", camera_of(other)).await;
            assert!(!feed.is_screen);
            until_picture(&feed, "the whole camera", |picture| {
                is_whole_camera(picture, colour, HD)
            })
            .await;
            clock_goes_on(&feed, colour).await;
        }

        // We see ourselves in a mirror, and it costs the others nothing.
        let own = red.sees("the own camera", camera_of("参加者A")).await;
        until_picture(&own, "the own camera in the mirror", |picture| {
            let mirrored = find_clock(picture, true);
            picture.size() == HD && mirrored.is_some_and(|clock| clock.time.is_some())
        })
        .await;

        red.send(Command::SetCamera(false));
        red.until("the camera is off", |state| state.camera == Camera::Off)
            .await;
        assert_eq!(camera_of("参加者A")(&red.call.state.borrow()), None);
        blue.until("the camera is gone", |state| {
            camera_of("参加者A")(state).is_none()
        })
        .await;
        sleep(Duration::from_millis(500)).await;
        red.send(Command::SetCamera(true));
        let again = blue.sees("the camera is back", camera_of("参加者A")).await;
        clock_goes_on(&again, Colour::Red).await;
        blue.leave().await;
        red.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_screen_is_beside_the_camera_and_two_can_be_shared_at_once() {
    let _alone = alone();
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        let mut red = Person::come(&invite, "参加者A", Colour::Red, camera_on()).await;
        let mut blue = Person::come(&invite, "参加者B", Colour::Blue, Choices::default()).await;
        let is_whole_screen = |picture: &PixelBuffer, colour| {
            let is_left = |clock: Clock| (4..=6).contains(&clock.left);
            picture.size() == SyntheticScreen::SIZE && clock(picture, colour).is_some_and(is_left)
        };
        red.send(Command::Share);
        // While the chooser is open this does nothing.
        red.send(Command::Share);
        red.until("the screen is shared", |state| state.sharing)
            .await;
        let screen = blue.sees("the screen", screen_of("参加者A")).await;
        assert!(screen.is_screen);
        until_picture(&screen, "the whole screen", |picture| {
            is_whole_screen(picture, Colour::Red)
        })
        .await;
        clock_goes_on(&screen, Colour::Red).await;
        let camera = blue.sees("the camera", camera_of("参加者A")).await;
        until_picture(&camera, "the camera beside it", |picture| {
            is_whole_camera(picture, Colour::Red, HD)
        })
        .await;
        // Nobody has to read their own screen in a mirror.
        let own = red.sees("the own screen", screen_of("参加者A")).await;
        until_picture(&own, "the own screen", |picture| {
            is_whole_screen(picture, Colour::Red)
        })
        .await;

        blue.send(Command::Share);
        let other = red.sees("the other screen", screen_of("参加者B")).await;
        until_picture(&other, "the other screen", |picture| {
            is_whole_screen(picture, Colour::Blue)
        })
        .await;
        clock_goes_on(&screen, Colour::Red).await;

        red.send(Command::StopSharing);
        red.until("nothing is shared", |state| !state.sharing).await;
        blue.until("the screen is gone", |state| {
            screen_of("参加者A")(state).is_none()
        })
        .await;
        assert!(camera_of("参加者A")(&blue.call.state.borrow()).is_some());
        assert!(blue.call.state.borrow().sharing);
        red.send(Command::Share);
        let again = blue.sees("another screen", screen_of("参加者A")).await;
        assert_ne!(again, screen);
        clock_goes_on(&again, Colour::Red).await;
        assert_eq!(red.call.state.borrow().refused, None);
        blue.leave().await;
        red.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_small_place_gets_small_pictures() {
    let _alone = alone();
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        let red = Person::come(&invite, "参加者A", Colour::Red, camera_on()).await;
        red.send(Command::Share);
        let mut blue = Person::come(&invite, "参加者B", Colour::Blue, Choices::default()).await;
        let camera = blue.sees("the camera", camera_of("参加者A")).await;
        let screen = blue.sees("the screen", screen_of("参加者A")).await;
        let (width, height) = SyntheticScreen::SIZE;
        let half = (width / 2, height / 2);
        let steps = [
            (&camera, HD, HD),
            (&camera, (320, 180), (320, 180)),
            (&camera, (600, 338), (640, 360)),
            // Cut at the sides, so it needs more than the width of its place.
            (&camera, (400, 720), HD),
            (&screen, SyntheticScreen::SIZE, SyntheticScreen::SIZE),
            (&screen, (400, 250), half),
            // With bars at the sides.
            (&screen, (1600, 500), half),
            (&screen, (1600, 900), SyntheticScreen::SIZE),
        ];
        for (feed, place, size) in steps {
            let what = format!("{size:?} for a place of {place:?}");
            // As the window does whenever it paints.
            let paint = async {
                loop {
                    feed.meter.seen(place.0 as u32, place.1 as u32);
                    sleep(Duration::from_millis(50)).await;
                }
            };
            let start = Instant::now();
            tokio::select! {
                () = until_picture(feed, &what, |picture| picture.size() == size) => {}
                () = paint => {}
            }
            println!("{what} after {:?}", start.elapsed());
        }
        blue.leave().await;
        red.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn the_meter_moves_with_the_own_microphone() {
    let _alone = alone();
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        let red = Person::come(&invite, "参加者A", Colour::Red, Choices::default()).await;
        let mut level = red.call.control.level();
        let mut until_level = async |what: &str, fits: fn(&f32) -> bool| {
            let level = timeout(Duration::from_secs(5), level.wait_for(fits)).await;
            println!("{what}: {:?}", *level.expect(what).unwrap());
        };
        until_level("the tone", |level| *level > 0.3).await;
        red.send(Command::SetMuted(true));
        until_level("nothing", |level| *level == 0.).await;
        red.send(Command::SetMuted(false));
        until_level("the tone again", |level| *level > 0.3).await;
        red.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn another_device_takes_over_and_one_that_is_gone_does_not() {
    let _alone = alone();
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        let mut red = Person::come(&invite, "参加者A", Colour::Red, camera_on()).await;
        let mut blue = Person::come(&invite, "参加者B", Colour::Blue, Choices::default()).await;
        let camera = blue.sees("the camera", camera_of("参加者A")).await;
        until_picture(&camera, "the first camera", |picture| {
            is_whole_camera(picture, Colour::Red, HD)
        })
        .await;
        let kinds = [
            DeviceKind::Camera,
            DeviceKind::Microphone,
            DeviceKind::Speaker,
        ];
        for kind in kinds {
            let second = devices(kind)[1].id.clone();
            red.send(Command::Choose(kind, second.clone()));
            red.until("the second device", |state| {
                *state.devices.get(kind) == second
            })
            .await;
        }
        assert_eq!(red.call.state.borrow().refused, None);
        // It has smaller pictures.
        until_picture(&camera, "the second camera", |picture| {
            is_whole_camera(picture, Colour::Red, (960, 540))
        })
        .await;

        let gone = DeviceId::Lasting("unplugged".into());
        for (number, kind) in (1..).zip(kinds) {
            red.send(Command::Choose(kind, gone.clone()));
            red.until("it is said", |state| {
                state.refused.is_some_and(|refused| {
                    refused.number == number
                        && refused.what == Refusal::Device(kind, MediaFailure::NotFound)
                })
            })
            .await;
            let state = red.call.state.borrow();
            assert_eq!(*state.devices.get(kind), devices(kind)[1].id);
        }
        assert_eq!(red.call.state.borrow().camera, Camera::On);
        clock_goes_on(&camera, Colour::Red).await;
        blue.leave().await;
        red.leave().await;
    });
}

/// macOS keeps to its answer until the person changes it in the settings.
fn answered(answer: &Arc<Mutex<Permission>>) -> AskForDevice {
    let answer = answer.clone();
    Arc::new(move || watch::Sender::new(*answer.lock().unwrap()).subscribe())
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn what_macos_does_not_allow_is_said_each_time_and_works_once_it_is_allowed() {
    let _alone = alone();
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        let joined = join(&invite, "参加者A").await;
        let answer = Arc::new(Mutex::new(Permission::Refused));
        let permissions = Permissions {
            microphone: answered(&answer),
            camera: answered(&answer),
        };
        let mut red = Person::enter(&joined, Colour::Red, camera_on(), permissions).await;
        let refused = |number, what| {
            move |state: &CallState| {
                let last = state.refused;
                last.is_some_and(|last| last.number == number && last.what == what)
            }
        };
        let camera = Refusal::Camera(MediaFailure::Denied);
        let microphone = Refusal::Microphone(MediaFailure::Denied);
        // Whoever comes in with a microphone that is not allowed sees it, and has not tried anything yet.
        red.until("the camera at the door", refused(1, camera))
            .await;
        assert_eq!(red.call.state.borrow().camera, Camera::Refused);
        assert_eq!(red.call.state.borrow().microphone, Microphone::Refused);
        red.send(Command::SetCamera(true));
        red.until("the camera", refused(2, camera)).await;
        red.send(Command::TryMicrophone);
        red.until("the microphone", refused(3, microphone)).await;
        assert_eq!(red.call.state.borrow().microphone, Microphone::Refused);
        red.send(Command::SetCamera(false));
        red.until("no camera is wanted", |state| state.camera == Camera::Off)
            .await;
        red.send(Command::OnlyListen);
        red.until("only listening", |state| {
            state.microphone == Microphone::Muted
        })
        .await;

        *answer.lock().unwrap() = Permission::Granted;
        red.send(Command::SetCamera(true));
        red.send(Command::TryMicrophone);
        red.until("both are on", |state| {
            (state.camera, state.microphone) == (Camera::On, Microphone::On)
        })
        .await;
        assert_eq!(red.call.state.borrow().refused.unwrap().number, 3);
        red.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn the_camera_comes_back_after_the_media_server_was_away() {
    let _alone = alone();
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        let mut joined = join(&invite, "参加者A").await;
        let (url, way) = way_to(&joined.livekit_url).await;
        joined.livekit_url = url;
        let granted = Permissions::granted();
        let mut red = Person::enter(&joined, Colour::Red, camera_on(), granted).await;
        let mut blue = Person::come(&invite, "参加者B", Colour::Blue, Choices::default()).await;
        red.send(Command::Share);
        let camera = blue.sees("the camera", camera_of("参加者A")).await;
        clock_goes_on(&camera, Colour::Red).await;
        assert!(red.call.state.borrow().signal > 0);

        way.send_replace(Way::Closed);
        red.until("reconnecting", |state| {
            state.connection == Connection::Reconnecting && state.signal == 0
        })
        .await;
        // What somebody wants meanwhile happens as soon as it can.
        red.send(Command::StopSharing);
        assert_eq!(red.call.state.borrow().camera, Camera::On);
        sleep(Duration::from_secs(1)).await;
        way.send_replace(Way::Open);
        red.until("online", |state| {
            state.connection == Connection::Online && state.signal > 0
        })
        .await;
        // If livekit had to begin anew, these are other pictures, and for a moment the old ones are still there.
        let since = Instant::now();
        let is_back = async {
            loop {
                sleep(Duration::from_millis(20)).await;
                let feed = camera_of("参加者A")(&blue.call.state.borrow());
                let picture = feed.and_then(|feed| feed.pictures.borrow().clone());
                let clock = picture.and_then(|picture| clock(&picture.pixels, Colour::Red));
                let drawn = clock.and_then(|clock| clock.time);
                if drawn.is_some_and(|drawn| time_now().wrapping_sub(drawn) < 100)
                    && since.elapsed() > Duration::from_secs(2)
                {
                    return;
                }
            }
        };
        timeout(Duration::from_secs(20), is_back)
            .await
            .expect("the camera is back");
        println!("the camera is back after {:?}", since.elapsed());
        let camera = blue.sees("the camera again", camera_of("参加者A")).await;
        clock_goes_on(&camera, Colour::Red).await;
        blue.until("the screen is gone", |state| {
            screen_of("参加者A")(state).is_none()
        })
        .await;
        blue.leave().await;
        red.leave().await;
    });
}

/// What the app reports instead of playing it: who, and which tone.
static HEARD: Mutex<Vec<(String, u64, u64)>> = Mutex::new(Vec::new());

struct Ears;

#[derive(Default)]
struct Report {
    from: Option<String>,
    hertz: u64,
    amplitude: u64,
}

impl Visit for Report {
    fn record_u64(&mut self, field: &Field, value: u64) {
        match field.name() {
            "heard.hertz" => self.hertz = value,
            "heard.amplitude" => self.amplitude = value,
            _ => {}
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "from" {
            self.from = Some(value.into());
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
}

impl<S: tracing::Subscriber> Layer<S> for Ears {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let mut report = Report::default();
        event.record(&mut report);
        if let Some(from) = report.from {
            let mut heard = HEARD.lock().unwrap();
            heard.push((from, report.hertz, report.amplitude));
        }
    }
}

/// Somebody without our app, and what they hear of the first one who sends any audio.
async fn ear(joined: &JoinResponse) -> (Room, tokio::task::JoinHandle<NativeAudioStream>) {
    let token = &joined.livekit_token.0;
    let entered = Room::connect(&joined.livekit_url, token, RoomOptions::default());
    let (room, mut events) = entered.await.unwrap();
    let hears = tokio::spawn(async move {
        let track = loop {
            if let Some(RoomEvent::TrackSubscribed {
                track: RemoteTrack::Audio(track),
                ..
            }) = events.recv().await
            {
                break track;
            }
        };
        NativeAudioStream::new(track.rtc_track(), SAMPLE_RATE as i32, 1)
    });
    (room, hears)
}

async fn hear(frames: &mut NativeAudioStream, seconds: usize) -> Vec<i16> {
    let mut samples = Vec::new();
    while samples.len() < SAMPLE_RATE as usize * seconds {
        samples.extend_from_slice(&frames.next().await.unwrap().data);
    }
    samples
}

/// As a player does: 4096 samples at a time in one channel.
async fn play(sound: &dyn SoundSink, hertz: u32, length: Duration) {
    let mut tone = Tone::new(hertz);
    let start = Instant::now();
    let mut played = Duration::ZERO;
    let mut samples: Vec<i16> = Vec::new();
    while played < length {
        while samples.len() < 4096 {
            samples.extend(tone.next_step());
        }
        let piece: Vec<_> = samples.drain(..4096).collect();
        sound.push(&piece, SAMPLE_RATE, 1);
        played += Duration::from_secs(1) * 4096 / SAMPLE_RATE;
        tokio::time::sleep_until(start + played).await;
    }
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_recording_is_heard_by_whoever_plays_it_and_by_nobody_else() {
    static LISTEN: Once = Once::new();
    let _alone = alone();
    LISTEN.call_once(|| {
        let ours = tracing_subscriber::filter::Targets::new()
            .with_target("clowdermeet_desktop", tracing::Level::INFO);
        let ears = tracing_subscriber::registry().with(Ears.with_filter(ours));
        tracing::subscriber::set_global_default(ears).unwrap();
    });
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        let red = Person::come(&invite, "参加者A", Colour::Red, Choices::default()).await;
        let other = join(&invite, "参加者B").await;
        let (room, hears) = ear(&other).await;
        let heard = tokio::spawn(async move { hear(&mut hears.await.unwrap(), 6).await });
        let sound = red.call.control.sound().expect("a call has a place for it");
        play(&*sound, 600, Duration::from_secs(8)).await;

        let samples = timeout(Duration::from_secs(5), heard)
            .await
            .unwrap()
            .unwrap();
        let (seconds, _) = samples.as_chunks::<{ SAMPLE_RATE as usize }>();
        for second in &seconds[1..] {
            let at = |hertz| amplitude_at(hertz, second);
            println!(
                "the other one hears {} at 440 Hz, {} at 600 Hz",
                at(440),
                at(600)
            );
            assert!(at(440) > Tone::AMPLITUDE / 2.);
            assert!(at(600) < Tone::AMPLITUDE / 100.);
        }
        let mut reports = HEARD.lock().unwrap().clone();
        reports.retain(|(from, ..)| from == "recording");
        println!("{reports:?}");
        let is_tone = |(_, hertz, amplitude): &&(String, u64, u64)| {
            *hertz == 600 && *amplitude > Tone::AMPLITUDE as u64 / 2
        };
        // The connection takes a moment, and the last second is not over.
        assert!(reports.iter().filter(is_tone).count() >= 5);
        room.close().await.unwrap();
        red.leave().await;
        // The call is over, and pushing does no harm.
        play(&*sound, 600, Duration::from_millis(100)).await;
    });
}

/// What the others hear counts, and not what the media server says about it.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn whoever_comes_in_muted_is_not_heard_before_they_want_it() {
    let _alone = alone();
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        let muted = || Choices {
            microphone: false,
            ..Choices::default()
        };
        // On the page before joining, and while it connects.
        for first in [muted(), Choices::default()] {
            let (room, hears) = ear(&join(&invite, "参加者B").await).await;
            let joined = join(&invite, "参加者A").await;
            let (page, choices) = watch::channel(first);
            let (leave, permissions) = (watch::Sender::new(()), Permissions::granted());
            let red = Equipment::Synthetic(Colour::Red);
            let call = call::connect(&joined, red, choices, permissions, leave.subscribe());
            let muting = async { page.send_replace(muted()) };
            let (call, _) = tokio::join!(call, muting);
            let mut red = Person {
                call: call.unwrap(),
                _leave: leave,
            };
            assert_eq!(red.call.state.borrow().microphone, Microphone::Muted);
            let hears = timeout(Duration::from_secs(5), hears).await;
            let mut hears = hears.expect("there is a track").unwrap();
            let mut tone = async |seconds| {
                let samples = timeout(Duration::from_secs(5), hear(&mut hears, seconds)).await;
                amplitude_at(440, &samples.expect("silence is audio too"))
            };
            // From the first moment on.
            let at_first = tone(2).await;
            red.send(Command::SetMuted(false));
            red.until("it is on", |state| state.microphone == Microphone::On)
                .await;
            tone(1).await;
            let afterwards = tone(1).await;
            println!("{at_first} at 440 Hz, and {afterwards} when it is on");
            assert!(at_first < Tone::AMPLITUDE / 100.);
            assert!(afterwards > Tone::AMPLITUDE / 2.);

            // The page is still there for a moment.
            page.send_replace(Choices::default());
            sleep(Duration::from_millis(100)).await;
            page.send_replace(muted());
            red.until("the page has muted it", |state| {
                state.microphone == Microphone::Muted
            })
            .await;
            red.leave().await;
            room.close().await.unwrap();
        }
    });
}

/// They have closed the page before joining, or do not want to come back.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn whoever_gives_up_while_it_connects_opens_no_device() {
    let _alone = alone();
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        let mut red = Person::come(&invite, "参加者A", Colour::Red, Choices::default()).await;
        let mut seen = red.call.state.clone();
        let (all, mut voices) = tokio::sync::mpsc::unbounded_channel();
        let watching = tokio::spawn(async move {
            while seen.changed().await.is_ok() {
                let voice = member(&seen.borrow_and_update(), "参加者B").map(|other| other.voice);
                let _ = all.send(voice);
            }
        });
        for after in [0, 100, 200, 400] {
            let joined = join(&invite, "参加者B").await;
            let (page, choices) = watch::channel(camera_on());
            let (leave, asked) = (watch::Sender::new(()), Arc::new(AtomicUsize::new(0)));
            let ask: AskForDevice = {
                let asked = asked.clone();
                Arc::new(move || {
                    asked.fetch_add(1, Ordering::Relaxed);
                    watch::Sender::new(Permission::Granted).subscribe()
                })
            };
            let permissions = Permissions {
                microphone: ask.clone(),
                camera: ask,
            };
            let blue = Equipment::Synthetic(Colour::Blue);
            let call = call::connect(&joined, blue, choices, permissions, leave.subscribe());
            let giving_up = async {
                sleep(Duration::from_millis(after)).await;
                drop(page);
            };
            let (call, ()) = tokio::join!(call, giving_up);
            println!("after {after} ms: {:?}", call.as_ref().err());
            if after == 0 {
                assert_eq!(call.as_ref().err(), Some(&CallError::Other));
                assert_eq!(asked.load(Ordering::Relaxed), 0);
                // They came and went, and never had a voice.
                red.until("nobody else is there", |state| state.members.len() == 1)
                    .await;
                sleep(Duration::from_millis(500)).await;
                let mut voices = std::iter::from_fn(|| voices.try_recv().ok());
                let heard = voices.find(|voice| voice.is_some_and(|voice| voice != Voice::Absent));
                assert_eq!(heard, None);
            }
            // It may stand by then, and whoever gets it does not want it any more.
            drop(call);
            red.until("nobody else is there", |state| state.members.len() == 1)
                .await;
            let left = timeout(Duration::from_secs(5), leave.closed()).await;
            assert!(left.is_ok(), "after {after} ms");
        }
        watching.abort();
        red.leave().await;
    });
}
