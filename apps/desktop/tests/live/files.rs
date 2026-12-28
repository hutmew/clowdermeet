//! The recordings of a meeting on the real server: their list, their files to the last byte and in parts, saving them, what
//! was said in them, and what is left of all that for a guest when the right goes.

use std::fs::{self, File};
use std::ops::Range;
use std::rc::Rc;

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{FileOf, MeetingChange, RecordingsOf, TextsOf};
use clowdermeet_desktop::saving::{self, Saving, Savings};
use clowdermeet_desktop::ui::outside::Outside;
use clowdermeet_protocol::{
    ErrorCode, MakeTranscriptRequest, RecordedVideo, RecordingAccess, RecordingFile,
    RecordingFileKind, RecordingSummary, SummaryState, Transcript, TranscriptState,
};
use gpui_kit::{AppContext as _, TestAppContext};

use super::support::mac::Mac;
use super::*;

/// Making a video whole takes the server a while.
const FINISHING: Duration = Duration::from_secs(90);

/// A meeting of a host and a guest that was recorded and is over.
struct Meeting {
    /// What each of the two asks with. The host has a login, and the guest only the call that they were in.
    host: RecordingsOf,
    guest: RecordingsOf,
}

impl Meeting {
    async fn record(host: &Client, guest: &Client, mode: RecordingMode, time: Duration) -> Self {
        let invite = host.host().await;
        let hosts_view = host.join(&invite, "参加者A").await;
        let mut guests_view = guest.join(&invite, "参加者D").await;
        until(&mut guests_view, "the host is there", hears_somebody).await;
        let start = host.record(&hosts_view.access, RecordingRequest::Start(mode));
        assert!(matches!(start.await, RecordingState::Recording { .. }));
        sleep(time).await;
        let stop = host.record(&hosts_view.access, RecordingRequest::Stop);
        assert_eq!(stop.await, RecordingState::Idle);
        guest.backend.leave().await;
        host.backend.leave().await;
        let RoomAccess { room, session } = guests_view.access.clone();
        Self {
            host: RecordingsOf {
                room: room.clone(),
                session: None,
            },
            guest: RecordingsOf {
                room,
                session: Some(session),
            },
        }
    }
}

impl Client {
    /// The only recording, as soon as all of it is there.
    async fn finished(&self, of: &RecordingsOf) -> RecordingSummary {
        let end = Instant::now() + FINISHING;
        loop {
            let list = self.backend.recordings(of.clone()).await.unwrap();
            if let [recording] = &list.recordings[..]
                && recording.video != RecordedVideo::Finishing
            {
                return recording.clone();
            }
            assert!(Instant::now() < end, "{list:?}");
            sleep(Duration::from_millis(500)).await;
        }
    }

    /// What was said, as soon as all of it and the summary are there.
    async fn written(&self, of: &TextsOf) -> Transcript {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let transcript = self.backend.transcript(of.clone()).await.unwrap();
            let texts = &transcript.recording.texts;
            if matches!(texts.transcript, TranscriptState::Complete { .. })
                && texts.summary == SummaryState::Complete
            {
                return transcript;
            }
            assert!(Instant::now() < end, "{texts:?}");
            sleep(Duration::from_millis(200)).await;
        }
    }

    async fn read(&self, of: &FileOf, part: Range<u64>) -> Result<Vec<u8>, Failure> {
        let mut stream = self.backend.file(of.clone(), part).await?;
        let mut bytes = Vec::new();
        while let Some(piece) = stream.next().await {
            bytes.extend(piece?);
        }
        Ok(bytes)
    }
}

fn file_of(of: &RecordingsOf, recording: &RecordingSummary, file: &RecordingFile) -> FileOf {
    FileOf {
        recording: recording.id.clone(),
        name: file.name.clone(),
        session: of.session.clone(),
    }
}

fn mixed(recording: &RecordingSummary) -> &RecordingFile {
    let mut files = recording.files.iter();
    let mixed = files.find(|file| file.kind == RecordingFileKind::MixedAudio);
    mixed.expect("every recording has one")
}

fn refused(code: ErrorCode) -> Failure {
    Failure::Refused(code)
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn every_file_of_a_recording_is_there_to_the_last_byte() {
    let _alone = alone();
    let [host, guest, stranger] = std::array::from_fn(|_| Client::new());
    host.runtime.block_on(async {
        let time = Duration::from_secs(6);
        let meeting = Meeting::record(&host, &guest, RecordingMode::Video, time).await;
        let of = &meeting.host;
        let recording = host.finished(of).await;
        assert_eq!(recording.video, RecordedVideo::Complete);
        let count = |is_kind: fn(&RecordingFileKind) -> bool| {
            let files = recording.files.iter();
            files.filter(|file| is_kind(&file.kind)).count()
        };
        assert_eq!(count(|kind| *kind == RecordingFileKind::CompositeVideo), 1);
        assert_eq!(count(|kind| *kind == RecordingFileKind::MixedAudio), 1);
        assert_eq!(count(|kind| *kind == RecordingFileKind::Manifest), 1);
        assert_eq!(recording.files.len(), 5);

        let folder = Recorded::of(&of.room).folder;
        for file in &recording.files {
            let on_the_disk = fs::read(folder.join(&file.name)).unwrap();
            let size = on_the_disk.len() as u64;
            assert_eq!(file.size_bytes, size, "{}", file.name);
            let name = file_of(of, &recording, file);
            for part in [0..size, 0..1, size - 1..size, size / 3..size / 2, 7..7] {
                let places = part.start as usize..part.end as usize;
                let read = host.read(&name, part.clone()).await.unwrap();
                assert!(read == on_the_disk[places], "{}: {part:?}", file.name);
            }
            // The list was wrong, and that is no reason to take less.
            let too_much = host.read(&name, 0..size + 1).await;
            assert_eq!(too_much, Err(Failure::UnreadableAnswer));
        }

        let list = stranger.backend.recordings(of.clone()).await;
        assert_eq!(list.unwrap_err(), refused(ErrorCode::Unauthorized));
        let name = file_of(of, &recording, mixed(&recording));
        let file = stranger.read(&name, 0..1).await;
        assert_eq!(file, Err(refused(ErrorCode::Unauthorized)));
    });
}

/// The services belong to the stack. They write a word for each second of a tone, and here everybody has the same one.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn what_was_said_is_written_down_for_whoever_may_see_the_recording() {
    let _alone = alone();
    let (host, guest) = (Client::new(), Client::new());
    host.runtime.block_on(async {
        let time = Duration::from_secs(8);
        let meeting = Meeting::record(&host, &guest, RecordingMode::Audio, time).await;
        let recording = host.finished(&meeting.host).await;
        let list = host.backend.recordings(meeting.host.clone()).await.unwrap();
        let services = list.text_services.expect("this server has them");
        assert_eq!(services.speech.name, "ElevenLabs");
        let texts_of = |RecordingsOf { room, session }: RecordingsOf| TextsOf {
            room,
            recording: recording.id.clone(),
            session,
        };
        let (ours, theirs) = (texts_of(meeting.host), texts_of(meeting.guest));

        let order = MakeTranscriptRequest {
            terms: vec!["田んぼの生き物図鑑".into()],
            summary: true,
            replace: false,
            shown: services,
        };
        let asked = host.backend.make_transcript(ours.clone(), order).await;
        asked.unwrap();
        let transcript = host.written(&ours).await;
        for name in ["参加者A", "参加者D"] {
            let speaker = transcript
                .speakers
                .iter()
                .find(|who| who.display_name == name);
            let id = &speaker.expect("both were recorded").participant_id;
            let lines = transcript
                .lines
                .iter()
                .filter(|line| line.participant_id == *id);
            let said: Vec<_> = lines.map(|line| &*line.text).collect();
            assert!(
                said.concat().starts_with("un, deux, trois, "),
                "{name}: {said:?}"
            );
        }
        let lines = transcript.lines.len();
        let summary = transcript.summary.expect("it was ordered too");
        assert_eq!(summary.overview, format!("2人が{lines}行を話しました。"));

        let file = host
            .backend
            .transcript_file(ours.clone(), 540)
            .await
            .unwrap();
        assert!(file.name.ends_with(".txt"), "{}", file.name);
        let text = String::from_utf8(file.bytes).unwrap();
        for line in &transcript.lines {
            assert!(text.contains(&line.text), "{text}");
        }

        let forbidden = refused(ErrorCode::Forbidden);
        let read = guest.backend.transcript(theirs.clone()).await;
        assert_eq!(read.unwrap_err(), forbidden);
        let saved = guest.backend.transcript_file(theirs.clone(), 540).await;
        assert_eq!(saved.unwrap_err(), forbidden);
        let change = MeetingChange::RecordingAccess(RecordingAccess::Everyone);
        host.backend
            .change(ours.room.clone(), change)
            .await
            .unwrap();
        let read = guest.backend.transcript(theirs.clone()).await.unwrap();
        assert_eq!(read.lines, transcript.lines);
        // Seeing it is not having it made or deleted.
        let deleted = guest.backend.delete_transcript(theirs).await;
        assert!(matches!(deleted, Err(Failure::Refused(_))), "{deleted:?}");
        host.backend.delete_transcript(ours.clone()).await.unwrap();
        let gone = host.backend.transcript(ours).await.unwrap();
        assert_eq!(gone.recording.texts.transcript, TranscriptState::None);
        assert_eq!(gone.lines, []);
    });
}

#[gpui_kit::test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_saved_file_is_the_one_of_the_server(cx: &mut TestAppContext) {
    let _alone = alone();
    let (host, guest) = (Client::new(), Client::new());
    let (of, recording) = host.runtime.block_on(async {
        let time = Duration::from_secs(3);
        let meeting = Meeting::record(&host, &guest, RecordingMode::Audio, time).await;
        let recording = host.finished(&meeting.host).await;
        (meeting.host, recording)
    });
    // The answers come from the threads of the client.
    cx.executor().allow_parking();
    let folder = std::env::temp_dir().join(format!("clowdermeet-live-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let outside = Outside {
        choose_file: saving::into(folder.clone()),
        ..Mac::new(cx).outside
    };
    let Client { runtime, backend } = host;
    let savings = cx.new(|_| Savings::new(Rc::new(backend), outside));
    let window = cx.add_empty_window();
    for file in &recording.files {
        let name = file_of(&of, &recording, file);
        window.update(|window, cx| {
            savings.update(cx, |savings, cx| savings.save(name, file, window, cx));
        });
    }
    let end = std::time::Instant::now() + Duration::from_secs(20);
    for file in &recording.files {
        let name = file_of(&of, &recording, file);
        loop {
            window.run_until_parked();
            match window.update(|_, cx| savings.read(cx).of(&name)) {
                Some(Saving::Saved) => break,
                Some(Saving::Writing(_)) => {}
                state => panic!("{}: {state:?}", file.name),
            }
            assert!(std::time::Instant::now() < end, "{}", file.name);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let kept = Recorded::of(&of.room).folder;
    for file in &recording.files {
        let [saved, kept] = [&folder, &kept].map(|folder| fs::read(folder.join(&file.name)));
        assert!(saved.unwrap() == kept.unwrap(), "{}", file.name);
    }
    fs::remove_dir_all(folder).unwrap();
    drop(runtime);
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_guest_is_cut_off_in_the_middle_of_a_file_when_the_right_goes() {
    /// So much does not fit in between the server and somebody who takes it slowly.
    const LONG: u64 = 400 * 1024 * 1024;
    /// How much the guest takes in a second.
    const A_SECOND: u32 = 20 * 1024 * 1024;

    let _alone = alone();
    let (host, guest) = (Client::new(), Client::new());
    host.runtime.block_on(async {
        let time = Duration::from_secs(2);
        let meeting = Meeting::record(&host, &guest, RecordingMode::Audio, time).await;
        let of = &meeting.guest;
        let forbidden = refused(ErrorCode::Forbidden);
        let list = || guest.backend.recordings(of.clone());
        assert_eq!(list().await.unwrap_err(), forbidden);
        let allow = async |access| {
            let change = MeetingChange::RecordingAccess(access);
            host.backend.change(of.room.clone(), change).await.unwrap();
        };
        allow(RecordingAccess::Everyone).await;
        let recording = guest.finished(of).await;
        let file = mixed(&recording);
        let name = file_of(of, &recording, file);
        let whole = guest.read(&name, 0..file.size_bytes).await.unwrap();
        assert_eq!(whole.len() as u64, file.size_bytes);

        // As after a meeting of an hour.
        let long = Recorded::of(&of.room).folder.join(&file.name);
        let long = File::options().write(true).open(long).unwrap();
        long.set_len(LONG).unwrap();
        let mut stream = guest.backend.file(name.clone(), 0..LONG).await.unwrap();
        let mut taken = 0;
        let start = Instant::now();
        let mut gone = None;
        let failure = loop {
            match stream.next().await.expect("it does not come to its end") {
                Ok(piece) => {
                    taken += piece.len();
                    sleep(Duration::from_secs(1) * piece.len() as u32 / A_SECOND).await;
                }
                Err(failure) => break failure,
            }
            if gone.is_none() && start.elapsed() > Duration::from_secs(4) {
                // Until here the server has looked at least once, and it went on.
                allow(RecordingAccess::Hosts).await;
                gone = Some(Instant::now());
            }
        };
        let took = gone
            .expect("nothing happens before the right goes")
            .elapsed();
        assert_eq!(failure, Failure::Unreachable);
        assert!(took < Duration::from_secs(5), "{took:?}");
        println!("cut off {took:?} later, after {taken} bytes");
        assert_eq!(list().await.unwrap_err(), forbidden);
        let again = guest.read(&name, 0..1).await;
        assert_eq!(again, Err(forbidden));
    });
}
