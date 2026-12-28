//! Desktop clients in one process against the real server and media stack, without a window and
//! without any audio device. Here is the call itself. `live/` has who may do what in it, cameras and
//! screens, and the recordings.
//!
//!     scripts/with-stack.sh --server cargo test -p clowdermeet-desktop -- --ignored

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use clowdermeet_desktop::api::Api;
use clowdermeet_desktop::backend::{
    Backend as _, Joined, LostCall, Online, RecordingRequest, RoomAccess,
};
use clowdermeet_desktop::call::synthetic::Tone;
use clowdermeet_desktop::call::{
    self, Call, CallError, CallState, Choices, Colour, Command, Connection, EndReason, Equipment,
    Microphone, Permissions, Voice,
};
use clowdermeet_desktop::permission::Permission;
use clowdermeet_desktop::ui::shared::GOODBYE;
use clowdermeet_protocol::{
    AudioTrack, InviteToken, InvitedAddress, JoinResponse, LivekitToken, ParticipantId,
    RecordingManifest, RecordingMode, RecordingState, Role, RoomId, UnixMillis,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, copy, copy_bidirectional};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep, sleep_until, timeout};

#[path = "live/accounts.rs"]
mod accounts;
#[path = "live/files.rs"]
mod files;
#[path = "live/media.rs"]
mod media;
mod support;
use support::stack::{create_meeting, log_in, server};

const SYNTHETIC: Equipment = Equipment::Synthetic(Colour::Red);

/// Into the call without the backend, with what people have on at first.
async fn connect(
    joined: &JoinResponse,
    permissions: Permissions,
    leave: watch::Receiver<()>,
) -> Result<Call, CallError> {
    let (_page, choices) = watch::channel(Choices::default());
    call::connect(joined, SYNTHETIC, choices, permissions, leave).await
}

fn microphone_off() -> Choices {
    Choices {
        microphone: false,
        ..Choices::default()
    }
}

/// One client, and a guest until it logs in. Its own runtime stands for its own process.
struct Client {
    runtime: Runtime,
    backend: Online,
}

impl Client {
    fn new() -> Self {
        Self::of(&server())
    }

    fn of(server: &str) -> Self {
        let runtime = Runtime::new().unwrap();
        let api = Api::new(server.parse().unwrap()).unwrap();
        let backend = Online::new(runtime.handle().clone(), api, SYNTHETIC);
        Self { runtime, backend }
    }

    /// With an account that nobody has used before.
    async fn log_in(&self, co_host: bool) -> InvitedAddress {
        let login = log_in().await;
        let account = self.backend.resume_login(login.login_token).await;
        InvitedAddress {
            email: account.unwrap().email,
            co_host,
        }
    }

    /// Logs in and makes a meeting that everybody can enter. Returns its link.
    async fn host(&self) -> InviteToken {
        self.host_with(Vec::new()).await
    }

    async fn host_with(&self, invited: Vec<InvitedAddress>) -> InviteToken {
        let login = log_in().await.login_token;
        self.backend.resume_login(login.clone()).await.unwrap();
        let meeting = create_meeting(&login, invited).await;
        InviteToken::from_link(&meeting.url).unwrap()
    }

    async fn join(&self, invite: &InviteToken, name: &str) -> Joined {
        let (invite, choices) = (invite.clone(), Choices::default());
        let joined = self
            .backend
            .join(invite, name.into(), None, choices, true)
            .await;
        joined.map_err(|not_joined| not_joined.failure).unwrap()
    }

    async fn record(&self, access: &RoomAccess, request: RecordingRequest) -> RecordingState {
        let state = self.backend.record(access.clone(), request).await;
        state.map_err(|failure| failure.to_string()).unwrap()
    }
}

/// The only recording of a room, once it has been stopped.
struct Recorded {
    folder: PathBuf,
    manifest: RecordingManifest,
}

impl Recorded {
    fn of(room: &RoomId) -> Self {
        let folders = std::env::var("RECORDINGS_DIR").expect("run this with scripts/with-stack.sh");
        let found = std::fs::read_dir(folders).unwrap().find_map(|folder| {
            let folder = folder.unwrap().path();
            // Another test may just be starting its recording.
            let manifest = std::fs::read(folder.join("manifest.json")).ok()?;
            let manifest: RecordingManifest = serde_json::from_slice(&manifest).unwrap();
            (manifest.room_id == *room).then_some(Self { folder, manifest })
        });
        found.expect("the room was recorded")
    }

    /// The only file of the person with this name.
    fn track(&self, name: &str) -> &AudioTrack {
        let tracks = self.manifest.participants.iter();
        let tracks: Vec<_> = tracks.filter(|track| track.display_name == name).collect();
        let [track] = tracks[..] else {
            panic!("{tracks:?}");
        };
        track
    }

    /// Each sample with the tone of somebody in it, by its place in their file.
    fn heard(&self, name: &str) -> impl Iterator<Item = usize> {
        let file = self.folder.join(&self.track(name).file);
        let samples = hound::WavReader::open(file).unwrap().into_samples::<i16>();
        let loud = samples.enumerate().filter(|(_, sample)| {
            f64::from(sample.as_ref().unwrap().unsigned_abs()) > Tone::AMPLITUDE / 4.0
        });
        loud.map(|(place, _)| place)
    }

    fn length_of(&self, samples: usize) -> Duration {
        Duration::from_secs(1) * samples as u32 / self.manifest.sample_rate
    }

    /// When the tone of somebody was heard for the last time.
    fn last_heard(&self, name: &str) -> UnixMillis {
        let last = self.heard(name).last().expect("the person was heard");
        UnixMillis(self.manifest.started_at.0 + self.length_of(last).as_millis() as u64)
    }

    /// Between two moments at which somebody was heard.
    fn longest_silence(&self, name: &str) -> Duration {
        let mut heard = self.heard(name);
        let mut before = heard.next().expect("the person was heard");
        let pauses = heard.map(|now| now - std::mem::replace(&mut before, now));
        self.length_of(pauses.max().unwrap_or_default())
    }
}

/// Everybody who joins makes all the others in this process look for ways to the media server again.
/// With all tests at once somebody ends up with hundreds, more than the server takes, and is not heard.
fn alone() -> MutexGuard<'static, ()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    // A test that failed has no say in the next one.
    let turn = ONE_AT_A_TIME.lock();
    turn.unwrap_or_else(PoisonError::into_inner)
}

async fn until(joined: &mut Joined, what: &str, reached: impl FnMut(&CallState) -> bool) {
    until_state(&mut joined.call.state, what, reached).await;
}

async fn until_state(
    state: &mut watch::Receiver<CallState>,
    what: &str,
    reached: impl FnMut(&CallState) -> bool,
) {
    let reached = matches!(
        timeout(Duration::from_secs(5), state.wait_for(reached)).await,
        Ok(Ok(_))
    );
    assert!(reached, "{what}: {:?}", state.borrow());
}

/// The other one is there and sends audio.
fn hears_somebody(state: &CallState) -> bool {
    matches!(state.members.as_slice(), [_, other] if other.voice != Voice::Absent)
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn the_others_see_that_we_left_even_if_the_process_ends_right_after() {
    let _alone = alone();
    let (host, guest) = (Client::new(), Client::new());
    let mut hosts_view = host.runtime.block_on(async {
        let invite = host.host().await;
        let mut hosts_view = host.join(&invite, "参加者A").await;
        let guests_view = guest.join(&invite, "参加者D").await;
        until(&mut hosts_view, "the guest came", hears_somebody).await;

        // As when the window is closed: first the call loses its owner, then the app quits.
        drop(guests_view);
        guest.backend.leave().await;
        hosts_view
    });
    guest.runtime.shutdown_background();
    host.runtime
        .block_on(until(&mut hosts_view, "the guest left", |state| {
            state.members.len() == 1
        }));
    host.runtime.block_on(host.backend.leave());
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn coming_and_going_leaves_nothing_running() {
    let _alone = alone();
    let (host, guest) = (Client::new(), Client::new());
    host.runtime.block_on(async {
        let invite = host.host().await;
        let _hosts_view = host.join(&invite, "参加者A").await;
        let mut running = Vec::new();
        for _ in 0..4 {
            let mut guests_view = guest.join(&invite, "参加者D").await;
            until(&mut guests_view, "the host is there", hears_somebody).await;
            // The host's audio itself comes a little later, and only then is it listened to.
            sleep(Duration::from_secs(1)).await;
            guest.backend.leave().await;
            sleep(Duration::from_secs(1)).await;
            running.push(guest.runtime.metrics().num_alive_tasks());
        }
        // The first call opens the connection to the server, which is kept for the next ones.
        assert!(
            running.iter().all(|tasks| *tasks == running[0]),
            "{running:?}"
        );
        host.backend.leave().await;
    });
}

#[derive(Clone, Copy)]
enum Way {
    Open,
    /// Every connection breaks.
    Closed,
    /// The media server does not take the token any more, as after a long sleep of the Mac.
    Refused,
}

async fn way_to(url: &str) -> (String, watch::Sender<Way>) {
    let server = url.strip_prefix("ws://").unwrap().to_owned();
    let entrance = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = entrance.local_addr().unwrap();
    let (control, way) = watch::channel(Way::Open);
    tokio::spawn(async move {
        while let Ok((mut client, _)) = entrance.accept().await {
            let (server, mut way) = (server.clone(), way.clone());
            tokio::spawn(async move {
                let now = *way.borrow_and_update();
                match now {
                    Way::Open => {
                        let mut server = TcpStream::connect(server).await.unwrap();
                        tokio::select! {
                            _ = copy_bidirectional(&mut client, &mut server) => {}
                            _ = way.changed() => {}
                        }
                    }
                    Way::Closed => {}
                    Way::Refused => {
                        let _ = client.read(&mut [0; 4096]).await;
                        let refusal = b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n";
                        let _ = client.write_all(refusal).await;
                    }
                }
            });
        }
    });
    (format!("ws://{address}"), control)
}

/// A way to the media server on which every byte takes 200 ms.
async fn slow_way_to(url: &str) -> String {
    let server = url.strip_prefix("ws://").unwrap().to_owned();
    let entrance = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = entrance.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((client, _)) = entrance.accept().await {
            let server = TcpStream::connect(&server).await.unwrap();
            let (from_client, to_client) = client.into_split();
            let (from_server, to_server) = server.into_split();
            tokio::spawn(carry_slowly(from_client, to_server));
            tokio::spawn(carry_slowly(from_server, to_client));
        }
    });
    format!("ws://{address}")
}

async fn carry_slowly(mut from: OwnedReadHalf, mut to: OwnedWriteHalf) {
    let (sender, mut under_way) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some((arrival, bytes)) = under_way.recv().await {
            sleep_until(arrival).await;
            let bytes: Vec<u8> = bytes;
            if to.write_all(&bytes).await.is_err() {
                return;
            }
        }
    });
    let mut buffer = vec![0; 64 * 1024];
    while let Ok(length @ 1..) = from.read(&mut buffer).await {
        let arrival = Instant::now() + Duration::from_millis(200);
        let _ = sender.send((arrival, buffer[..length].to_vec()));
    }
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn quitting_during_a_slow_join_leaves_nobody_behind() {
    let _alone = alone();
    let host = Client::new();
    host.runtime.block_on(async {
        let invite = host.host().await;
        let mut hosts_view = host.join(&invite, "参加者A").await;
        let api = Api::new(server().parse().unwrap()).unwrap();
        // Joining takes about a second this way. This hits all of its steps.
        for delay in (0..1200).step_by(80) {
            let guest = api.join(&invite, "参加者D".into(), None).await;
            let (mut joined, _) = guest.unwrap();
            joined.livekit_url = slow_way_to(&joined.livekit_url).await;
            let leave = watch::Sender::new(());
            let leaving = leave.subscribe();
            let guest = Runtime::new().unwrap();
            guest.spawn(async move {
                let _call = connect(&joined, Permissions::granted(), leaving).await;
                // Dropping the call would leave the room too.
                std::future::pending::<()>().await;
            });
            sleep(Duration::from_millis(delay)).await;
            leave.send_replace(());
            // The app does not wait any longer than this either.
            let _ = timeout(GOODBYE, leave.closed()).await;
            guest.shutdown_background();
        }
        // Somebody whose process ends without a goodbye is shown for about 20 s.
        sleep(Duration::from_secs(1)).await;
        until(&mut hosts_view, "nobody else is there", |state| {
            state.members.len() == 1
        })
        .await;
        host.backend.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn everybody_sees_the_roles_of_the_others() {
    let _alone = alone();
    let [host, co_host, invited, guest] = std::array::from_fn(|_| Client::new());
    host.runtime.block_on(async {
        let list = vec![co_host.log_in(true).await, invited.log_in(false).await];
        let invite = host.host_with(list).await;
        let mut views = [
            host.join(&invite, "参加者A").await,
            co_host.join(&invite, "参加者B").await,
            invited.join(&invite, "参加者C").await,
            guest.join(&invite, "参加者D").await,
        ];
        let expected = [
            ("参加者A", Role::Host),
            ("参加者B", Role::CoHost),
            ("参加者C", Role::Invited),
            ("参加者D", Role::Guest),
        ];
        for view in &mut views {
            until(view, "four people with their roles", |state| {
                expected.iter().all(|(name, role)| {
                    let mut members = state.members.iter();
                    members.any(|member| member.name == *name && member.role == *role)
                })
            })
            .await;
        }
        for client in [&host, &co_host, &invited, &guest] {
            client.backend.leave().await;
        }
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn whoever_comes_in_during_a_recording_is_told() {
    let _alone = alone();
    let (host, guest) = (Client::new(), Client::new());
    host.runtime.block_on(async {
        let invite = host.host().await;
        let hosts_view = host.join(&invite, "参加者A").await;
        let start = RecordingRequest::Start(RecordingMode::Audio);
        host.record(&hosts_view.access, start).await;
        let mut guests_view = guest.join(&invite, "参加者D").await;
        until(&mut guests_view, "the guest is told", |state| {
            matches!(state.recording, Some(RecordingState::Recording { .. }))
        })
        .await;
        let stopped = host.record(&hosts_view.access, RecordingRequest::Stop);
        assert_eq!(stopped.await, RecordingState::Idle);
        guest.backend.leave().await;
        host.backend.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_lost_connection_does_not_make_somebody_another_participant() {
    let _alone = alone();
    let (client, whoever_was_lost) = (Client::new(), Client::new());
    client.runtime.block_on(async {
        let invite = client.host().await;
        let mut hosts_view = client.join(&invite, "参加者A").await;
        let api = Api::new(server().parse().unwrap()).unwrap();
        let guest = api.join(&invite, "参加者D".into(), None).await;
        let (mut joined, _) = guest.unwrap();
        let (url, way) = way_to(&joined.livekit_url).await;
        joined.livekit_url = url;
        let leave = watch::Sender::new(());
        let guest = connect(&joined, Permissions::granted(), leave.subscribe());
        let mut guest = guest.await.unwrap();
        let start = RecordingRequest::Start(RecordingMode::Audio);
        client.record(&hosts_view.access, start).await;
        let ourselves = joined.participant_id.clone();
        let guest_is = |voice: fn(Voice) -> bool| {
            let id = ourselves.clone();
            move |state: &CallState| matches!(state.members.as_slice(), [_, guest] if guest.id == id && voice(guest.voice))
        };
        let speaking = guest_is(|voice| voice == Voice::Speaking);
        until(&mut hosts_view, "the guest is heard", &speaking).await;
        let somebody_speaks = |state: &CallState| {
            let mut voices = state.members.iter().map(|member| member.voice);
            voices.any(|voice| voice == Voice::Speaking)
        };
        until_state(&mut guest.state, "somebody is heard", somebody_speaks).await;

        // Short enough for livekit to come back by itself, with a new connection.
        way.send_replace(Way::Closed);
        until_state(&mut guest.state, "reconnecting", |state| {
            state.connection == Connection::Reconnecting
        })
        .await;
        assert!(!somebody_speaks(&guest.state.borrow()));
        sleep(Duration::from_secs(1)).await;
        way.send_replace(Way::Open);
        until_state(&mut guest.state, "online", |state| {
            state.connection == Connection::Online
        })
        .await;
        until(&mut hosts_view, "the guest is heard again", &speaking).await;
        guest.control.send(Command::SetMuted(true));
        let muted = guest_is(|voice| voice == Voice::Muted);
        until(&mut hosts_view, "the guest is muted", &muted).await;

        way.send_replace(Way::Refused);
        until_state(&mut guest.state, "the connection is lost", |state| {
            state.connection == Connection::Ended(EndReason::ConnectionLost)
        })
        .await;
        assert_eq!(guest.state.borrow().microphone, Microphone::Muted);
        let access = RoomAccess {
            room: joined.room_id.clone(),
            session: joined.session_token.clone(),
        };
        let lost = LostCall {
            access,
            choices: microphone_off(),
            stay: None,
        };
        let back = whoever_was_lost.backend.rejoin(lost, true).await;
        let mut back = back.map_err(|not_joined| not_joined.failure).unwrap();
        assert_eq!(back.call.state.borrow().microphone, Microphone::Muted);
        until(&mut back, "the host is there", hears_somebody).await;
        until(&mut hosts_view, "the guest is back and muted", &muted).await;
        back.call.control.send(Command::SetMuted(false));
        until(&mut hosts_view, "the guest is heard once more", &speaking).await;
        let heard = UnixMillis::from(SystemTime::now());
        sleep(Duration::from_secs(1)).await;

        client.record(&hosts_view.access, RecordingRequest::Stop).await;
        let recorded = Recorded::of(&hosts_view.access.room);
        println!("{:?}", recorded.track("参加者D"));
        assert_eq!(recorded.track("参加者D").participant_id, ourselves);
        assert!(recorded.last_heard("参加者D") >= heard);
        whoever_was_lost.backend.leave().await;
        client.backend.leave().await;
    });
}

/// On a poor network they arrive later than the news that we are gone. So we stay for a moment.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn the_last_words_before_leaving_have_time_to_arrive() {
    let _alone = alone();
    let [host, leaver, quitter] = [Client::new(), Client::new(), Client::new()];
    host.runtime.block_on(async {
        let invite = host.host().await;
        let hosts_view = host.join(&invite, "参加者A").await;
        let mut leavers_view = leaver.join(&invite, "参加者D").await;
        let _quitters_view = quitter.join(&invite, "参加者C").await;
        let access = &hosts_view.access;
        let start = RecordingRequest::Start(RecordingMode::Audio);
        host.record(access, start).await;
        sleep(Duration::from_secs(4)).await;

        let now = || UnixMillis::from(SystemTime::now());
        let pressed = now();
        leavers_view.call.control.send(Command::Leave);
        until(&mut leavers_view, "it is over", |state| {
            state.connection == Connection::Ended(EndReason::WeLeft)
        })
        .await;
        let left = now();
        quitter.backend.leave().await;
        let quit = now();
        sleep(Duration::from_secs(1)).await;
        host.record(access, RecordingRequest::Stop).await;

        let recorded = Recorded::of(&access.room);
        for (name, asked, gone) in [("参加者D", pressed, left), ("参加者C", left, quit)] {
            assert!(
                gone.0 - asked.0 >= 300,
                "gone after {} ms",
                gone.0 - asked.0
            );
            // Nothing that is said after the click may be sent.
            let after = recorded.last_heard(name).0 as i64 - asked.0 as i64;
            assert!(
                (-100..=100).contains(&after),
                "heard until {after} ms after the click"
            );
        }
        host.backend.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn nothing_is_sent_until_macos_allows_the_microphone() {
    let _alone = alone();
    let client = Client::new();
    client.runtime.block_on(async {
        let invite = client.host().await;
        let mut hosts_view = client.join(&invite, "参加者A").await;
        let api = Api::new(server().parse().unwrap()).unwrap();
        let guest = api.join(&invite, "参加者D".into(), None).await;
        let (joined, _) = guest.unwrap();
        let macos = watch::Sender::new(Permission::Undecided);
        let leave = watch::Sender::new(());
        let permissions = Permissions::for_microphone(macos.subscribe());
        let guest = connect(&joined, permissions, leave.subscribe());
        let mut guest = guest.await.unwrap();
        let voice_is = |voice: fn(Voice) -> bool| {
            move |state: &CallState| matches!(state.members.as_slice(), [_, guest] if voice(guest.voice))
        };
        let absent = voice_is(|voice| voice == Voice::Absent);
        assert_eq!(guest.state.borrow().microphone, Microphone::Undecided);
        until(&mut hosts_view, "the guest is there without a voice", absent).await;

        macos.send_replace(Permission::Refused);
        until_state(&mut guest.state, "refused", |state| {
            state.microphone == Microphone::Refused
        })
        .await;
        sleep(Duration::from_secs(1)).await;
        assert!(absent(&hosts_view.call.state.borrow()));

        macos.send_replace(Permission::Granted);
        until_state(&mut guest.state, "granted", |state| {
            state.microphone == Microphone::On
        })
        .await;
        let present = voice_is(|voice| voice != Voice::Absent);
        until(&mut hosts_view, "the guest sends audio", present).await;

        leave.send_replace(());
        leave.closed().await;
        client.backend.leave().await;
    });
}

/// A way to the media server that can hold back everything we say to it. What it says still arrives.
async fn way_with_a_brake_to(url: &str) -> (String, watch::Sender<bool>) {
    let server = url.strip_prefix("ws://").unwrap().to_owned();
    let entrance = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = entrance.local_addr().unwrap();
    let (brake, held) = watch::channel(false);
    tokio::spawn(async move {
        while let Ok((client, _)) = entrance.accept().await {
            let server = TcpStream::connect(&server).await.unwrap();
            let (mut from_client, mut to_client) = client.into_split();
            let (mut from_server, mut to_server) = server.into_split();
            tokio::spawn(async move { copy(&mut from_server, &mut to_client).await });
            let mut held = held.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0; 64 * 1024];
                while let Ok(length @ 1..) = from_client.read(&mut buffer).await {
                    let free = held.wait_for(|held| !held).await.is_ok();
                    if !free || to_server.write_all(&buffer[..length]).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (format!("ws://{address}"), brake)
}

/// A guest whose microphone the media server does not take, because it does not hear of it.
async fn guest_who_is_not_taken(
    invite: &InviteToken,
    leave: &watch::Sender<()>,
) -> (Call, watch::Sender<bool>) {
    let api = Api::new(server().parse().unwrap()).unwrap();
    let (mut joined, _) = api.join(invite, "参加者D".into(), None).await.unwrap();
    let (url, brake) = way_with_a_brake_to(&joined.livekit_url).await;
    joined.livekit_url = url;
    let macos = watch::Sender::new(Permission::Undecided);
    let permissions = Permissions::for_microphone(macos.subscribe());
    let guest = connect(&joined, permissions, leave.subscribe()).await;
    let mut guest = guest.unwrap();
    brake.send_replace(true);
    macos.send_replace(Permission::Granted);
    microphone_is(&mut guest, Microphone::Unsent { muted: false }).await;
    (guest, brake)
}

async fn microphone_is(call: &mut Call, microphone: Microphone) {
    until_state(&mut call.state, &format!("{microphone:?}"), |state| {
        state.microphone == microphone
    })
    .await;
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_microphone_that_is_not_taken_is_sent_again() {
    let _alone = alone();
    let client = Client::new();
    client.runtime.block_on(async {
        let invite = client.host().await;
        let mut hosts_view = client.join(&invite, "参加者A").await;
        let leave = watch::Sender::new(());
        let (mut guest, brake) = guest_who_is_not_taken(&invite, &leave).await;
        // The call goes on meanwhile.
        for muted in [true, false] {
            guest.control.send(Command::SetMuted(muted));
            microphone_is(&mut guest, Microphone::Unsent { muted }).await;
        }
        // livekit gives up after 10 s.
        sleep(Duration::from_secs(11)).await;
        assert!(!hears_somebody(&hosts_view.call.state.borrow()));

        brake.send_replace(false);
        microphone_is(&mut guest, Microphone::On).await;
        until(&mut hosts_view, "the guest is heard", |state| {
            matches!(state.members.as_slice(), [_, guest] if guest.voice == Voice::Speaking)
        })
        .await;
        leave.send_replace(());
        leave.closed().await;
        client.backend.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn leaving_does_not_wait_for_a_microphone_that_is_not_taken() {
    let _alone = alone();
    let client = Client::new();
    client.runtime.block_on(async {
        let invite = client.host().await;
        let leave = watch::Sender::new(());
        let (guest, _brake) = guest_who_is_not_taken(&invite, &leave).await;
        leave.send_replace(());
        let left = timeout(GOODBYE, leave.closed()).await;
        assert!(left.is_ok(), "{:?}", guest.state.borrow());
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_wrong_token_and_a_missing_media_server_are_told_apart() {
    let _alone = alone();
    let client = Client::new();
    client.runtime.block_on(async {
        let invite = client.host().await;
        let api = Api::new(server().parse().unwrap()).unwrap();
        let guest = api.join(&invite, "参加者D".into(), None).await;
        let (joined, _) = guest.unwrap();
        let enter = async |joined| {
            let leave = watch::Sender::new(());
            let call = connect(&joined, Permissions::granted(), leave.subscribe()).await;
            call.err()
        };

        let mut rejected = joined.clone();
        rejected.livekit_token = LivekitToken("wrong".into());
        assert_eq!(enter(rejected).await, Some(CallError::Rejected));

        let nobody = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut unreachable = joined;
        unreachable.livekit_url = format!("ws://{}", nobody.local_addr().unwrap());
        drop(nobody);
        assert_eq!(enter(unreachable).await, Some(CallError::Unreachable));
    });
}
