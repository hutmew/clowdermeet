//! Desktop clients in one process against the real server and media stack, without a window and
//! without any audio device.
//!
//!     scripts/with-stack.sh --server cargo test -p ai-meet-desktop --test live -- --ignored

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use ai_meet_desktop::api::Api;
use ai_meet_desktop::backend::{
    Backend as _, Joined, LostCall, Online, RecordingRequest, RoomAccess,
};
use ai_meet_desktop::call::synthetic::Tone;
use ai_meet_desktop::call::{
    self, AudioMode, CallError, CallState, Command, Connection, EndReason, Microphone, Voice,
};
use ai_meet_desktop::permission::Permission;
use ai_meet_desktop::ui::GOODBYE;
use ai_meet_protocol::{
    AudioTrack, CreateRoomRequest, CreateRoomResponse, InviteToken, LivekitToken, RecordingAccess,
    RecordingManifest, RecordingMode, RecordingState, Role, RoomId, UnixMillis,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, copy, copy_bidirectional};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep, sleep_until, timeout};

/// One client. Its own runtime stands for its own process.
struct Client {
    runtime: Runtime,
    backend: Online,
}

impl Client {
    fn new() -> Self {
        let runtime = Runtime::new().unwrap();
        let api = Api::new(server().parse().unwrap()).unwrap();
        let backend = Online::new(runtime.handle().clone(), api, AudioMode::Synthetic);
        Self { runtime, backend }
    }

    async fn join(&self, invite: &InviteToken, name: &str) -> Joined {
        let joined = self.backend.join(invite.clone(), name.into()).await;
        joined.map_err(|failure| failure.to_string()).unwrap()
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

    /// When the tone of somebody was heard for the last time.
    fn last_heard(&self, name: &str) -> UnixMillis {
        let file = self.folder.join(&self.track(name).file);
        let samples = hound::WavReader::open(file).unwrap().into_samples::<i16>();
        let loud = samples.enumerate().filter(|(_, sample)| {
            f64::from(sample.as_ref().unwrap().unsigned_abs()) > Tone::AMPLITUDE / 4.0
        });
        let (last, _) = loud.last().expect("the person was heard");
        let rate = u64::from(self.manifest.sample_rate);
        UnixMillis(self.manifest.started_at.0 + last as u64 * 1000 / rate)
    }
}

fn server() -> String {
    std::env::var("AI_MEET_SERVER").expect("run this with scripts/with-stack.sh --server")
}

async fn create_room() -> CreateRoomResponse {
    let request = CreateRoomRequest {
        title: "テスト".into(),
        host_name: "花子".into(),
        co_host_names: vec!["次郎".into()],
        recording_access: RecordingAccess::Hosts,
    };
    let answer = reqwest::Client::new()
        .post(format!("{}/api/rooms", server()))
        .json(&request)
        .send()
        .await
        .expect("the server runs");
    answer.json().await.unwrap()
}

async fn until(joined: &mut Joined, what: &str, reached: impl FnMut(&CallState) -> bool) {
    until_state(&mut joined.call.state, what, reached).await;
}

async fn until_state(
    state: &mut watch::Receiver<CallState>,
    what: &str,
    reached: impl FnMut(&CallState) -> bool,
) {
    let waiting = state.wait_for(reached);
    let reached = timeout(Duration::from_secs(5), waiting).await;
    assert!(matches!(reached, Ok(Ok(_))), "{what}");
}

/// The other one is there and sends audio.
fn hears_somebody(state: &CallState) -> bool {
    matches!(state.members.as_slice(), [_, other] if other.voice != Voice::Absent)
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn the_others_see_that_we_left_even_if_the_process_ends_right_after() {
    let (host, guest) = (Client::new(), Client::new());
    let mut hosts_view = host.runtime.block_on(async {
        let room = create_room().await;
        let mut hosts_view = host.join(&room.invites.host.token, "花子").await;
        let guests_view = guest.join(&room.invites.guest.token, "太郎").await;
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
    let (host, guest) = (Client::new(), Client::new());
    host.runtime.block_on(async {
        let room = create_room().await;
        let _hosts_view = host.join(&room.invites.host.token, "花子").await;
        let mut running = Vec::new();
        for _ in 0..4 {
            let mut guests_view = guest.join(&room.invites.guest.token, "太郎").await;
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

/// How much longer our sound takes than everything else on `way_with_late_sound_to`.
const LATE: Duration = Duration::from_millis(150);

/// As on a poor network, where the news that we are gone can overtake what we said last.
async fn way_with_late_sound_to(url: &str) -> String {
    let server = url.strip_prefix("ws://").unwrap().to_owned();
    // These ports follow each other, see infra/compose.yaml.
    let port: u16 = server.rsplit(':').next().unwrap().parse().unwrap();
    let [tcp, udp] = [port + 1, port + 2];
    let sound = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    // The media server tells the client where to send the sound. No way over TCP, which would be faster.
    let changes = [(tcp, 9), (udp, sound.local_addr().unwrap().port())]
        .map(|(from, to)| (format!(" {from:05} "), format!(" {to:05} ")));
    tokio::spawn(carry_sound_late(sound, udp));

    let entrance = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = entrance.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((client, _)) = entrance.accept().await {
            let server = TcpStream::connect(&server).await.unwrap();
            let (mut from_client, mut to_client) = client.into_split();
            let (mut from_server, mut to_server) = server.into_split();
            tokio::spawn(async move { copy(&mut from_client, &mut to_server).await });
            let changes = changes.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0; 64 * 1024];
                while let Ok(length @ 1..) = from_server.read(&mut buffer).await {
                    let bytes = &mut buffer[..length];
                    for (from, to) in &changes {
                        while let Some(at) = bytes.windows(7).position(|b| b == from.as_bytes()) {
                            bytes[at..at + 7].copy_from_slice(to.as_bytes());
                        }
                    }
                    if to_client.write_all(bytes).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    format!("ws://{address}")
}

async fn carry_sound_late(entrance: UdpSocket, server: u16) {
    let entrance = Arc::new(entrance);
    // The client tries it from each of its network addresses.
    let mut ways: HashMap<SocketAddr, Arc<UdpSocket>> = HashMap::new();
    let mut packet = [0; 2048];
    while let Ok((length, client)) = entrance.recv_from(&mut packet).await {
        if !ways.contains_key(&client) {
            let way = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
            way.connect(("127.0.0.1", server)).await.unwrap();
            ways.insert(client, way.clone());
            let entrance = entrance.clone();
            tokio::spawn(async move {
                let mut packet = [0; 2048];
                while let Ok(length) = way.recv(&mut packet).await {
                    let _ = entrance.send_to(&packet[..length], client).await;
                }
            });
        }
        let (way, packet) = (ways[&client].clone(), packet[..length].to_vec());
        tokio::spawn(async move {
            sleep(LATE).await;
            let _ = way.send(&packet).await;
        });
    }
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn quitting_during_a_slow_join_leaves_nobody_behind() {
    let host = Client::new();
    host.runtime.block_on(async {
        let invites = create_room().await.invites;
        let mut hosts_view = host.join(&invites.host.token, "花子").await;
        let api = Api::new(server().parse().unwrap()).unwrap();
        // Joining takes about a second this way. This hits all of its steps.
        for delay in (0..1200).step_by(80) {
            let guest = api.join(&invites.guest.token, "太郎".into()).await;
            let (mut joined, _) = guest.unwrap();
            joined.livekit_url = slow_way_to(&joined.livekit_url).await;
            let leave = watch::Sender::new(());
            let leaving = leave.subscribe();
            let guest = Runtime::new().unwrap();
            guest.spawn(async move {
                let granted = watch::Sender::new(Permission::Granted).subscribe();
                let synthetic = AudioMode::Synthetic;
                let _call = call::connect(&joined, synthetic, false, granted, leaving).await;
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
    let client = Client::new();
    client.runtime.block_on(async {
        let invites = create_room().await.invites;
        let mut views = [
            client.join(&invites.host.token, "花子").await,
            client.join(&invites.co_hosts[0].token, "次郎").await,
            client.join(&invites.guest.token, "太郎").await,
        ];
        let expected = [
            ("花子", Some(Role::Host)),
            ("次郎", Some(Role::CoHost)),
            ("太郎", Some(Role::Guest)),
        ];
        for view in &mut views {
            until(view, "three people with their roles", |state| {
                expected.iter().all(|(name, role)| {
                    let mut members = state.members.iter();
                    members.any(|member| member.name == *name && member.role == *role)
                })
            })
            .await;
        }
        client.backend.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn whoever_comes_in_during_a_recording_is_told() {
    let client = Client::new();
    client.runtime.block_on(async {
        let invites = create_room().await.invites;
        let host = client.join(&invites.host.token, "花子").await;
        let start = RecordingRequest::Start(RecordingMode::Audio);
        client.record(&host.access, start).await;
        let mut guest = client.join(&invites.guest.token, "太郎").await;
        until(&mut guest, "the guest is told", |state| {
            matches!(state.recording, Some(RecordingState::Recording { .. }))
        })
        .await;
        let stopped = client.record(&host.access, RecordingRequest::Stop).await;
        assert_eq!(stopped, RecordingState::Idle);
        client.backend.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_lost_connection_does_not_make_somebody_another_participant() {
    let client = Client::new();
    client.runtime.block_on(async {
        let invites = create_room().await.invites;
        let mut hosts_view = client.join(&invites.host.token, "花子").await;
        let api = Api::new(server().parse().unwrap()).unwrap();
        let guest = api.join(&invites.guest.token, "太郎".into()).await;
        let (mut joined, _) = guest.unwrap();
        let (url, way) = way_to(&joined.livekit_url).await;
        joined.livekit_url = url;
        let granted = watch::Sender::new(Permission::Granted).subscribe();
        let leave = watch::Sender::new(());
        let guest = call::connect(
            &joined,
            AudioMode::Synthetic,
            false,
            granted,
            leave.subscribe(),
        );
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

        // Short enough for livekit to come back by itself, with a new connection.
        way.send_replace(Way::Closed);
        until_state(&mut guest.state, "reconnecting", |state| {
            state.connection == Connection::Reconnecting
        })
        .await;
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
            muted: true,
        };
        let back = client.backend.rejoin(lost).await;
        let mut back = back.map_err(|failure| failure.to_string()).unwrap();
        assert_eq!(back.call.state.borrow().microphone, Microphone::Muted);
        until(&mut back, "the host is there", hears_somebody).await;
        until(&mut hosts_view, "the guest is back and muted", &muted).await;
        back.call.control.send(Command::SetMuted(false));
        until(&mut hosts_view, "the guest is heard once more", &speaking).await;
        let heard = UnixMillis::from(SystemTime::now());
        sleep(Duration::from_secs(1)).await;

        client.record(&hosts_view.access, RecordingRequest::Stop).await;
        let recorded = Recorded::of(&hosts_view.access.room);
        println!("{:?}", recorded.track("太郎"));
        assert_eq!(recorded.track("太郎").participant_id, ourselves);
        assert!(recorded.last_heard("太郎") >= heard);
        client.backend.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn the_last_words_before_leaving_are_recorded() {
    let client = Client::new();
    client.runtime.block_on(async {
        let invites = create_room().await.invites;
        let hosts_view = client.join(&invites.host.token, "花子").await;
        let api = Api::new(server().parse().unwrap()).unwrap();
        let guest = api.join(&invites.guest.token, "太郎".into()).await;
        let (mut joined, _) = guest.unwrap();
        joined.livekit_url = way_with_late_sound_to(&joined.livekit_url).await;
        let granted = watch::Sender::new(Permission::Granted).subscribe();
        let leave = watch::Sender::new(());
        let leaving = leave.subscribe();
        let guest = call::connect(&joined, AudioMode::Synthetic, false, granted, leaving).await;
        let guest = guest.unwrap();
        let access = &hosts_view.access;
        let start = RecordingRequest::Start(RecordingMode::Audio);
        client.record(access, start).await;
        sleep(Duration::from_secs(4)).await;

        let left = UnixMillis::from(SystemTime::now());
        guest.control.send(Command::Leave);
        leave.closed().await;
        sleep(Duration::from_secs(1)).await;
        client.record(access, RecordingRequest::Stop).await;

        let last = Recorded::of(&access.room).last_heard("太郎");
        // The recorder cannot know how long the sound was under way.
        let missing = (left.0 + LATE.as_millis() as u64) as i64 - last.0 as i64;
        println!("the last {missing} ms are missing");
        assert!((-50..=50).contains(&missing), "{missing} ms");
        client.backend.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn nothing_is_sent_until_macos_allows_the_microphone() {
    let client = Client::new();
    client.runtime.block_on(async {
        let invites = create_room().await.invites;
        let mut hosts_view = client.join(&invites.host.token, "花子").await;
        let api = Api::new(server().parse().unwrap()).unwrap();
        let guest = api.join(&invites.guest.token, "太郎".into()).await;
        let (joined, _) = guest.unwrap();
        let macos = watch::Sender::new(Permission::Undecided);
        let leave = watch::Sender::new(());
        let guest = call::connect(
            &joined,
            AudioMode::Synthetic,
            false,
            macos.subscribe(),
            leave.subscribe(),
        );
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

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_wrong_token_and_a_missing_media_server_are_told_apart() {
    let client = Client::new();
    client.runtime.block_on(async {
        let invites = create_room().await.invites;
        let api = Api::new(server().parse().unwrap()).unwrap();
        let guest = api.join(&invites.guest.token, "太郎".into()).await;
        let (joined, _) = guest.unwrap();
        let enter = async |joined| {
            let granted = watch::Sender::new(Permission::Granted).subscribe();
            let leave = watch::Sender::new(());
            let leaving = leave.subscribe();
            let synthetic = AudioMode::Synthetic;
            let call = call::connect(&joined, synthetic, false, granted, leaving).await;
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
