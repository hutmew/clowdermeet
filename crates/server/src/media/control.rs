//! Starts, upgrades and stops recordings.
//!
//! Each room has one lock that a start, upgrade or stop holds until it is done, so that two people
//! pressing at once are served one after the other. The state can be read without that lock.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Context;
use clowdermeet_protocol::{
    CompositeVideo, FailureReason, GuestEntry, RecordedVideo, RecordingAccess, RecordingClock,
    RecordingId, RecordingManifest, RecordingMode, RecordingState, RecordingSummary,
    RecordingTexts, RoomId, RoomMetadata, TextServices, UnixMillis,
};
use clowdermeet_recorder::{
    RecorderConfig, RecorderError, finish_video, finished_name, read_manifest, recover,
    rescued_name, write_manifest,
};
use tokio::sync::Notify;
use tokio::task::JoinError;
use tracing::{error, info, warn};

use super::backends::{
    AudioRecorder, AudioRecording, MediaServer, Occupants, RoomEvent, VideoRecorder, VideoStatus,
    pieces_of,
};
use super::files::files_to_serve;
use super::rules::{Absence, Video, VideoJob, VideoStep, video_step};
use crate::Config;
use crate::mail::MailTiming;
use crate::store::{Store, Unfinished, new_id};
use crate::transcripts::{Sources, TextTiming, Today};

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// How often a running recording looks at its room and its video.
    pub poll: Duration,
    /// How long a room has to be empty before its recording ends.
    pub empty_grace: Duration,
    pub audio_start: Duration,
    pub audio_stop: Duration,
    /// How long a stop waits for the video before it answers `stopping`. Also how long a job that
    /// is not said to be recording may be missing from the room before it counts as dead.
    pub video_finish: Duration,
    /// How long a job that is said to be recording may be missing from the room. Longer than it takes
    /// to come back after a restart of the media server.
    pub video_absent: Duration,
    /// How long nothing may be heard from the page of a job that is said to be recording. It asks for
    /// the time once a second. Then the job itself is asked too, and if it does not answer either,
    /// people are told that the video is lost: at most one `poll` and one second later.
    pub video_silent: Duration,
    /// How long after a start without an answer the video may still begin. The media server passes the
    /// request on several times and waits longer each time. An earlier run of this program may have asked.
    pub late_video: Duration,
    /// How often the permission is looked at again while somebody is sent a file.
    pub file_check: Duration,
    /// How often the roles that the media rooms show are compared with the database, if nothing has asked for
    /// it sooner.
    pub roles: Duration,
    /// How long one question to the media server may take, about roles and settings and who is there.
    pub media_patience: Duration,
    /// How long somebody waits for a place to have a password hashed.
    pub password_patience: Duration,
    pub mail: MailTiming,
    pub texts: TextTiming,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll: Duration::from_secs(2),
            empty_grace: Duration::from_secs(10),
            audio_start: Duration::from_secs(20),
            audio_stop: Duration::from_secs(120),
            video_finish: Duration::from_secs(60),
            video_absent: Duration::from_secs(15),
            video_silent: Duration::from_secs(4),
            late_video: Duration::from_secs(300),
            file_check: Duration::from_secs(3),
            roles: Duration::from_secs(5),
            media_patience: Duration::from_secs(5),
            password_patience: Duration::from_secs(5),
            mail: MailTiming::default(),
            texts: TextTiming::default(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    #[error("{0}")]
    Conflict(&'static str),
    #[error("{0}")]
    Unavailable(&'static str),
    #[error("the recording task failed")]
    Internal,
}

#[derive(Default)]
struct View {
    state: RecordingState,
    /// As the database had them last.
    recording_access: RecordingAccess,
    guest_entry: GuestEntry,
    /// The same with the services for texts.
    text_services: Option<TextServices>,
    /// Those that everybody in the recording that runs was told about from its beginning on. None while nothing is
    /// recorded.
    told: Option<Today>,
    stops_asked: u64,
    stops_done: u64,
    /// Sample 0 of the last recording.
    zero: Option<Instant>,
    /// The last video job whose page asked for the time, and when.
    heard_from: Option<(String, Instant)>,
}

struct Room {
    id: RoomId,
    view: Mutex<View>,
    session: tokio::sync::Mutex<Option<Session>>,
    /// Keeps metadata writes in order.
    publishing: tokio::sync::Mutex<()>,
    unpublished: AtomicBool,
    nudge: Notify,
}

impl Room {
    fn view(&self) -> MutexGuard<'_, View> {
        self.view
            .lock()
            .expect("nothing panics while holding the view")
    }

    fn state(&self) -> RecordingState {
        self.view().state.clone()
    }

    fn set(&self, state: RecordingState) {
        self.view().state = state;
    }

    fn is_stopping(&self) -> bool {
        let view = self.view();
        view.stops_asked != view.stops_done
    }
}

struct Session {
    id: RecordingId,
    started_at: UnixMillis,
    audio: Box<dyn AudioRecording>,
    video: Video,
    /// Files of video jobs that have already ended.
    videos: Vec<String>,
    video_jobs: u32,
    video_lost: bool,
    video_seen: Absence,
    /// Jobs that left the room without ending.
    dead_jobs: Vec<WatchedJob>,
    empty: Absence,
}

/// A video job that has not ended yet.
struct WatchedJob {
    job: VideoJob,
    /// Whether pictures may have been recorded.
    began: bool,
    seen: Absence,
}

/// A recording that has been stopped, until it is in the list with everything.
struct Ended {
    id: RecordingId,
    started_at: UnixMillis,
    ended_at: UnixMillis,
    manifest: Option<RecordingManifest>,
    audio_incomplete: bool,
    videos: Vec<String>,
    video_lost: bool,
    interrupted: bool,
}

/// Says in the log how far a stop is. Each step can wait for the media server or for the disk, and when a stop has
/// taken long only this tells which one it was.
#[derive(Clone)]
struct Progress {
    id: RecordingId,
    begun: Instant,
}

impl Progress {
    fn say(&self, what: &str) {
        let after_ms = self.begun.elapsed().as_millis() as u64;
        info!(id = %self.id, after_ms, "stopping a recording: {what}");
    }
}

impl Session {
    fn state(&self) -> RecordingState {
        self.video.recording_state(self.started_at, self.video_lost)
    }
}

pub struct Control {
    media: Arc<dyn MediaServer>,
    audio: Arc<dyn AudioRecorder>,
    video: Arc<dyn VideoRecorder>,
    store: Store,
    /// Everybody in a room is told to whom their voice may go. That can change at any time.
    sources: Arc<Sources>,
    livekit_url: String,
    recordings_dir: PathBuf,
    timing: Timing,
    rooms: Mutex<HashMap<RoomId, Arc<Room>>>,
    /// One video at a time is finished, because that keeps a processor busy.
    finishing: tokio::sync::Mutex<()>,
    closing: AtomicBool,
}

impl Control {
    pub(crate) fn new(
        config: &Config,
        media: Arc<dyn MediaServer>,
        (audio, video): (Arc<dyn AudioRecorder>, Arc<dyn VideoRecorder>),
        store: Store,
        sources: Arc<Sources>,
    ) -> Arc<Self> {
        Arc::new(Self {
            media,
            audio,
            video,
            store,
            sources,
            livekit_url: config.livekit_url.clone(),
            recordings_dir: config.recordings_dir.clone(),
            timing: config.timing,
            rooms: Mutex::default(),
            finishing: tokio::sync::Mutex::default(),
            closing: AtomicBool::new(false),
        })
    }

    /// Takes up what an earlier run of this program could not end, because it crashed or was not given the
    /// time. Its audio is on the disk, but its video may still be recording.
    pub(crate) async fn recover(self: &Arc<Self>) -> sqlx::Result<()> {
        let mut rooms: HashMap<RoomId, Vec<Unfinished>> = HashMap::new();
        for recording in self.store.unfinished_recordings().await? {
            let of_room = rooms.entry(recording.room_id.clone()).or_default();
            of_room.push(recording);
        }
        for (id, recordings) in rooms {
            let room = self.room(&id);
            room.set(RecordingState::Stopping);
            room.unpublished.store(true, Ordering::Relaxed);
            room.view().stops_asked += 1;
            let control = self.clone();
            tokio::spawn(async move {
                // The oldest first, so that people hear last how the last one went.
                for recording in recordings {
                    control.take_up(&room, recording).await;
                }
                room.view().stops_done += 1;
            });
        }
        let recently = SystemTime::now() - self.timing.late_video;
        for (id, told) in self.store.videos_since(recently.into()).await? {
            let directory = self.recordings_dir.join(&id.0);
            tokio::spawn(remove_untold_videos(directory, told, self.timing));
        }
        tokio::spawn(self.clone().settle_rooms());
        Ok(())
    }

    async fn take_up(self: &Arc<Self>, room: &Arc<Room>, recording: Unfinished) {
        warn!(id = %recording.id, "taking up a recording that was not finished");
        let was_running = recording.ended_at.is_none();
        let directory = self.recordings_dir.join(&recording.id.0);
        let audio = {
            let (directory, recording, room) =
                (directory.clone(), recording.clone(), room.id.clone());
            move || match read_manifest(&directory) {
                Ok(manifest) if !was_running => Ok(manifest),
                _ => recover(&directory, recording.id, room, recording.started_at),
            }
        };
        let audio = tokio::task::spawn_blocking(audio).await;
        let audio = audio
            .map_err(anyhow::Error::from)
            .and_then(|audio| Ok(audio?))
            .inspect_err(|error| error!(%error, "the end of the audio cannot be recovered"))
            .ok();
        let audio_incomplete = audio.is_none();
        let manifest = audio.or_else(|| read_manifest(&directory).ok());
        let length = manifest.as_ref().map_or(0, |manifest| {
            manifest.duration_samples * 1000 / u64::from(manifest.sample_rate)
        });
        let ended = Ended {
            ended_at: (recording.ended_at).unwrap_or(UnixMillis(recording.started_at.0 + length)),
            id: recording.id,
            started_at: recording.started_at,
            audio_incomplete,
            manifest,
            videos: Vec::new(),
            video_lost: false,
            interrupted: was_running || recording.interrupted,
        };
        if !recording.video_jobs.is_empty() {
            self.list(&room.id, &ended, RecordedVideo::Finishing, &[])
                .await;
        }
        let jobs = recording
            .video_jobs
            .into_iter()
            .map(|(id, file)| WatchedJob {
                job: VideoJob { id, file },
                began: false,
                seen: Absence::default(),
            });
        // Its own task, so that a crash in it does not end this one.
        let jobs = self.clone().end_video_jobs(room.clone(), jobs.collect());
        let jobs = tokio::spawn(jobs).await;
        self.conclude(room, ended, jobs).await;
    }

    /// What people were told before this program began may not be true any more, and a video that was asked
    /// for before may begin only now.
    async fn settle_rooms(self: Arc<Self>) {
        let begun = Instant::now();
        let mut first = true;
        while first || begun.elapsed() < self.timing.late_video {
            match self.media.rooms().await {
                Ok(rooms) => {
                    for (id, told) in rooms {
                        self.settle(&id, first.then_some(told.recording)).await;
                    }
                    first = false;
                }
                Err(error) => warn!(%error, "cannot list the rooms"),
            }
            tokio::time::sleep(self.timing.poll).await;
        }
    }

    async fn settle(&self, id: &RoomId, told: Option<RecordingState>) {
        // The media server may have rooms of somebody else.
        if !matches!(self.store.settings(id).await, Ok(Some(_))) {
            return;
        }
        let room = self.room(id);
        let session = room.session.lock().await;
        // Then `watch` or `take_up` does all this.
        if session.is_some() || room.is_stopping() {
            return;
        }
        // Unless something has happened there since.
        let untouched = room.state() == RecordingState::Idle && room.view().stops_asked == 0;
        if let Some(told) = told.filter(|_| untouched) {
            let reason = FailureReason::Interrupted;
            room.set(match told {
                told if told.is_active() => RecordingState::Failed { reason },
                told => told,
            });
            room.unpublished.store(true, Ordering::Relaxed);
        }
        if room.unpublished.load(Ordering::Relaxed) {
            let _ = self.publish(&room).await;
        }
        if let Ok(occupants) = self.media.occupants(id).await {
            self.stop_other_videos(&occupants, std::iter::empty()).await;
        }
    }

    fn existing_room(&self, id: &RoomId) -> Option<Arc<Room>> {
        let rooms = self
            .rooms
            .lock()
            .expect("nothing panics while holding rooms");
        rooms.get(id).cloned()
    }

    fn room(&self, id: &RoomId) -> Arc<Room> {
        let mut rooms = self
            .rooms
            .lock()
            .expect("nothing panics while holding rooms");
        rooms
            .entry(id.clone())
            .or_insert_with(|| {
                Arc::new(Room {
                    id: id.clone(),
                    view: Mutex::default(),
                    session: tokio::sync::Mutex::default(),
                    publishing: tokio::sync::Mutex::default(),
                    unpublished: AtomicBool::new(false),
                    nudge: Notify::new(),
                })
            })
            .clone()
    }

    pub(crate) fn state(&self, room: &RoomId) -> RecordingState {
        self.room(room).state()
    }

    /// Makes sure the media room exists and carries the current state, before somebody joins it.
    pub(crate) async fn prepare_room(&self, room: &RoomId) -> anyhow::Result<()> {
        self.media.open_room(room).await?;
        self.announce(room).await
    }

    /// Tells everybody in the room what `RoomMetadata` has now. For changes that are not made here.
    pub(crate) async fn announce(&self, room: &RoomId) -> anyhow::Result<()> {
        self.publish(&self.room(room)).await
    }

    /// The same, and later again if the media server does not answer now.
    pub(crate) async fn announce_in_any_case(self: &Arc<Self>, room: &RoomId) {
        // Whoever has changed something does not wait for a media server that is away.
        let first = tokio::time::timeout(self.timing.media_patience, self.announce(room));
        if matches!(first.await, Ok(Ok(()))) {
            return;
        }
        let (control, room) = (self.clone(), room.clone());
        tokio::spawn(async move {
            while control.announce(&room).await.is_err() {
                tokio::time::sleep(control.timing.poll).await;
            }
        });
    }

    /// After somebody has set or removed a service: the people in every call hear the names that count for it now. Who
    /// has done that does not wait for it, and it is tried again until the media server answers.
    pub(crate) fn tell_new_names(self: &Arc<Self>) {
        let control = self.clone();
        tokio::spawn(async move {
            while let Err(error) = control.compare_names().await {
                warn!(%error, "cannot tell the rooms which services count now");
                tokio::time::sleep(control.timing.poll).await;
            }
        });
    }

    async fn compare_names(self: &Arc<Self>) -> anyhow::Result<()> {
        for (room, told) in self.media.rooms().await? {
            if self.sources.of_room(&room).await?.offered() != told.text_services {
                self.announce_in_any_case(&room).await;
            }
        }
        Ok(())
    }

    /// Where the audio files of the room are. The page of a video job asks for it, which also shows that
    /// the job is alive.
    pub(crate) fn clock(&self, room: &RoomId, job: String) -> Option<RecordingClock> {
        let room = self.existing_room(room)?;
        let mut view = room.view();
        view.heard_from = Some((job, Instant::now()));
        let zero = view.zero?;
        Some(RecordingClock {
            position_ms: zero.elapsed().as_secs_f64() * 1000.0,
        })
    }

    pub(crate) fn on_room_event(self: &Arc<Self>, event: RoomEvent) {
        if let Some(room) = self.existing_room(&event.room_id) {
            room.nudge.notify_one();
        }
        // A room that the media server created again has lost its metadata.
        if event.someone_joined {
            let control = self.clone();
            tokio::spawn(async move { control.announce(&event.room_id).await });
        }
    }

    async fn publish(&self, room: &Room) -> anyhow::Result<()> {
        // Both parts are read behind this lock, so whoever writes last writes what is true.
        let _in_order = room.publishing.lock().await;
        let result = self.write_metadata(room).await;
        room.unpublished.store(result.is_err(), Ordering::Relaxed);
        if let Err(error) = &result {
            warn!(room = %room.id, %error, "could not tell the room its state");
        }
        result
    }

    async fn write_metadata(&self, room: &Room) -> anyhow::Result<()> {
        let (recording_access, guest_entry) = match self.store.settings(&room.id).await {
            Ok(Some((access, entry))) => {
                let mut view = room.view();
                view.recording_access = access;
                view.guest_entry = entry;
                (access, entry)
            }
            // The media server may know rooms that this server does not.
            Ok(None) => return Ok(()),
            Err(error) => {
                // Without the database people still have to hear of a recording.
                warn!(%error, "cannot read the settings of the room");
                let view = room.view();
                (view.recording_access, view.guest_entry)
            }
        };
        let recording = room.state();
        match self.sources.of_room(&room.id).await {
            Ok(chosen) => {
                self.note_told(room, recording.is_active(), chosen.today())
                    .await?;
                room.view().text_services = chosen.offered();
            }
            Err(error) => warn!(%error, "cannot read which services the room has"),
        }
        let metadata = RoomMetadata {
            recording,
            recording_access,
            guest_entry,
            text_services: room.view().text_services.clone(),
        };
        self.media.set_metadata(&room.id, &metadata.to_json()).await
    }

    /// Before the room hears names while something is recorded: whoever has left did not hear them, and whoever comes
    /// from now on does not hear those from before. So where they are others, nobody was told in the end.
    async fn note_told(&self, room: &Room, is_active: bool, now: Today) -> sqlx::Result<()> {
        let before = room.view().told;
        let told = match before.filter(|_| is_active) {
            Some(before) => before.also_in(now),
            None => now,
        };
        if is_active && before.is_some_and(|before| before != told) {
            self.store.was_told_only(&room.id, told).await?;
        }
        room.view().told = is_active.then_some(told);
        Ok(())
    }

    /// Starts a recording or adds video to a running one. Asking for what is already being
    /// recorded, or for audio while video runs, changes nothing.
    pub(crate) async fn record(
        self: &Arc<Self>,
        room: &RoomId,
        mode: RecordingMode,
    ) -> Result<RecordingState, ControlError> {
        const STOPPING: ControlError = ControlError::Conflict("the recording is being stopped");
        let room = self.room(room);
        if room.is_stopping() {
            return Err(STOPPING);
        }
        let stops_seen = room.view().stops_asked;
        let control = self.clone();
        // Its own task: a client that hangs up must not leave a recording half started.
        tokio::spawn(async move {
            let mut slot = room.session.lock().await;
            // A stop that was pressed while this request waited wins.
            if room.view().stops_asked != stops_seen {
                return Err(STOPPING);
            }
            if control.closing.load(Ordering::Relaxed) {
                return Err(ControlError::Unavailable("the server is shutting down"));
            }
            match slot.as_mut() {
                None => control.start(&room, &mut slot, mode).await,
                Some(session) if mode == RecordingMode::Video && session.video == Video::Off => {
                    control.add_video(&room, session).await
                }
                Some(_) => Ok(room.state()),
            }
        })
        .await
        .map_err(|_| ControlError::Internal)?
    }

    async fn could_not_start(
        &self,
        room: &Room,
        why: &'static str,
    ) -> Result<RecordingState, ControlError> {
        let reason = FailureReason::CouldNotStart;
        room.set(RecordingState::Failed { reason });
        // Already logged, and retried when somebody joins.
        let _ = self.publish(room).await;
        Err(ControlError::Unavailable(why))
    }

    async fn start(
        self: &Arc<Self>,
        room: &Arc<Room>,
        slot: &mut Option<Session>,
        mode: RecordingMode,
    ) -> Result<RecordingState, ControlError> {
        let occupants = self.media.occupants(&room.id).await.map_err(|error| {
            warn!(%error, "cannot list the room");
            ControlError::Unavailable("the media server does not answer")
        })?;
        // Nobody could leave an empty room, so its recording would never end.
        if occupants.people.is_empty() {
            return Err(ControlError::Conflict("nobody is in the room"));
        }

        room.set(RecordingState::Starting);
        room.view().told = None;
        if self.publish(room).await.is_err() {
            return self
                .could_not_start(room, "the room could not be told about it")
                .await;
        }

        let id = RecordingId(new_id());
        let audio = match self.start_audio(&room.id, &id).await {
            Ok(audio) => audio,
            Err(error) => {
                error!(%error, "the recorder did not start");
                // Nobody was told that anything is recorded.
                let _ = tokio::fs::remove_dir_all(self.recordings_dir.join(&id.0)).await;
                return self
                    .could_not_start(room, "the recorder did not start")
                    .await;
            }
        };
        room.view().zero = Some(audio.zero());
        let mut session = Session {
            id: id.clone(),
            started_at: audio.started_at(),
            audio,
            video: Video::Off,
            videos: Vec::new(),
            video_jobs: 0,
            video_lost: false,
            video_seen: Absence::default(),
            dead_jobs: Vec::new(),
            empty: Absence::default(),
        };
        let video = match mode {
            RecordingMode::Audio => Ok(()),
            RecordingMode::Video => self.start_video(room, &mut session).await,
        };

        room.set(session.state());
        *slot = Some(session);
        let _ = self.publish(room).await;
        tokio::spawn(self.clone().watch(room.clone(), id));

        match video {
            Ok(()) => Ok(room.state()),
            Err(error) => {
                error!(%error, "the video did not start");
                Err(ControlError::Unavailable(
                    "the video did not start, audio is being recorded",
                ))
            }
        }
    }

    async fn start_audio(
        &self,
        room: &RoomId,
        id: &RecordingId,
    ) -> anyhow::Result<Box<dyn AudioRecording>> {
        let output_dir = self.recordings_dir.join(&id.0);
        tokio::fs::create_dir_all(&output_dir).await?;
        let config = RecorderConfig {
            livekit_url: self.livekit_url.clone(),
            livekit_token: self.media.recorder_token(room, &format!("recorder-{id}"))?,
            recording_id: id.clone(),
            room_id: room.clone(),
            output_dir,
        };
        let audio = tokio::time::timeout(self.timing.audio_start, self.audio.start(config))
            .await
            .context("the recorder took too long")??;
        // A crash would leave a recording that the database does not know out of the list for ever.
        let began = audio.started_at();
        let known = {
            // Names that the room hears at this moment count before the row is there, or find it.
            let room = self.room(room);
            let _in_order = room.publishing.lock().await;
            let told = room.view().told.unwrap_or_default();
            (self.store)
                .begin_recording(&room.id, id, began, told)
                .await
        };
        if let Err(error) = known {
            let _ = audio.stop().await;
            return Err(error.into());
        }
        Ok(audio)
    }

    async fn start_video(
        self: &Arc<Self>,
        room: &Arc<Room>,
        session: &mut Session,
    ) -> anyhow::Result<()> {
        session.video_jobs += 1;
        let file = match session.video_jobs {
            1 => "video.mp4".to_owned(),
            n => format!("video-{n}.mp4"),
        };
        let started = async {
            let id = self.video.start(&room.id, &session.id, &file).await?;
            // After a crash a video that the database does not know is deleted.
            if let Err(error) = self.store.add_video_job(&session.id, &id, &file).await {
                let _ = self.video.stop(&id).await;
                return Err(error.into());
            }
            Ok(id)
        };
        let started: anyhow::Result<String> = started.await;
        if started.is_err() {
            let path = self.recordings_dir.join(&session.id.0).join(&file);
            tokio::spawn(self.clone().discard_late_video(room.clone(), path));
        }
        let id = started?;
        session.video = Video::Starting(VideoJob { id, file });
        session.video_seen = Absence::default();
        Ok(())
    }

    async fn add_video(
        self: &Arc<Self>,
        room: &Arc<Room>,
        session: &mut Session,
    ) -> Result<RecordingState, ControlError> {
        // People are told before any picture of them is recorded.
        room.set(RecordingState::Recording {
            mode: RecordingMode::Video,
            started_at: session.started_at,
            video_started_at: None,
            video_lost: session.video_lost,
        });
        let started = match self.publish(room).await {
            Ok(()) => self.start_video(room, session).await,
            Err(error) => Err(error),
        };
        match started {
            Ok(()) => Ok(room.state()),
            Err(error) => {
                error!(%error, "the video did not start");
                room.set(session.state());
                let _ = self.publish(room).await;
                Err(ControlError::Unavailable(
                    "the video did not start, audio goes on",
                ))
            }
        }
    }

    /// Stops the recording, if there is one, and returns when its files are finished.
    pub(crate) async fn stop(
        self: &Arc<Self>,
        room: &RoomId,
    ) -> Result<RecordingState, ControlError> {
        let room = self.room(room);
        // Only a failure that could be seen when stop was pressed is dismissed by it.
        let dismisses = matches!(room.state(), RecordingState::Failed { .. });
        room.view().stops_asked += 1;
        let control = self.clone();
        tokio::spawn(async move {
            let mut slot = room.session.lock().await;
            match slot.take() {
                Some(session) => {
                    // Nobody pressed stop if it is this program that ends.
                    let interrupted = control.closing.load(Ordering::Relaxed);
                    control.finish(&room, session, interrupted).await;
                }
                None if dismisses && !control.closing.load(Ordering::Relaxed) => {
                    room.set(RecordingState::Idle);
                    let _ = control.publish(&room).await;
                }
                None => {}
            }
            room.view().stops_done += 1;
            room.state()
        })
        .await
        .map_err(|_| ControlError::Internal)
    }

    /// Finishes every running recording and starts no more. For shutting the server down.
    pub async fn stop_all(self: &Arc<Self>) {
        self.closing.store(true, Ordering::Relaxed);
        let ids: Vec<RoomId> = {
            let rooms = self
                .rooms
                .lock()
                .expect("nothing panics while holding rooms");
            rooms.keys().cloned().collect()
        };
        let stops: Vec<_> = ids
            .into_iter()
            .map(|id| {
                let control = self.clone();
                tokio::spawn(async move { control.stop(&id).await })
            })
            .collect();
        for stop in stops {
            let _ = stop.await;
        }
        // The videos of recordings that had ended before.
        drop(self.finishing.lock().await);
    }

    /// Lives as long as one recording: notices that the video changed or that everyone has left.
    async fn watch(self: Arc<Self>, room: Arc<Room>, id: RecordingId) {
        loop {
            tokio::select! {
                () = tokio::time::sleep(self.timing.poll) => {}
                () = room.nudge.notified() => {}
            }
            let mut slot = room.session.lock().await;
            let Some(session) = slot.as_mut().filter(|session| session.id == id) else {
                return;
            };
            let occupants = self.media.occupants(&room.id).await;
            if let Err(error) = &occupants {
                warn!(%error, "cannot list the room");
            }
            self.check_video(&room, session, occupants.as_ref().ok())
                .await;
            if room.unpublished.load(Ordering::Relaxed) {
                let _ = self.publish(&room).await;
            }
            let people = occupants.map(|occupants| occupants.people.len());
            let everyone_left = matches!(people, Ok(people) if session
                .empty
                .observe(people > 0, Instant::now(), self.timing.empty_grace));
            let recorder_ended = session.audio.has_ended().await;
            if (everyone_left || recorder_ended)
                && let Some(session) = slot.take()
            {
                // The recorder also ends when the room closes behind the last person.
                let interrupted = !everyone_left && !matches!(people, Ok(0));
                room.view().stops_asked += 1;
                self.finish(&room, session, interrupted).await;
                room.view().stops_done += 1;
                return;
            }
        }
    }

    async fn check_video(&self, room: &Room, session: &mut Session, occupants: Option<&Occupants>) {
        let job = session.video.job().cloned();
        if let Some(occupants) = occupants {
            self.stop_other_videos(occupants, job.iter().map(|job| &*job.id))
                .await;
        }
        let Some(job) = job else {
            return;
        };
        let status = self
            .video
            .status(&job.id)
            .await
            .inspect_err(|error| warn!(%error, "cannot ask about the video"))
            .ok();
        let step = status
            .clone()
            .map_or(VideoStep::Wait, |status| video_step(&session.video, status));
        match step {
            VideoStep::Wait => {
                let seen = &mut session.video_seen;
                let dead = self.is_dead(room, &job.id, status.as_ref(), occupants, seen);
                if !dead.await {
                    return;
                }
                error!(job = %job.id, "the video job is gone, audio goes on");
                session.dead_jobs.push(WatchedJob {
                    job,
                    began: true,
                    seen: std::mem::take(&mut session.video_seen),
                });
                session.video_lost = true;
                session.video = Video::Off;
            }
            VideoStep::BeganRecording(at) => session.video = Video::Running(job, at),
            VideoStep::Finished => {
                session.videos.push(job.file);
                session.video = Video::Off;
            }
            VideoStep::Lost(reason) => {
                error!(%reason, "the video failed, audio goes on");
                // Its pieces may be there.
                session.videos.push(job.file);
                session.video_lost = true;
                session.video = Video::Off;
            }
        }
        room.set(session.state());
        let _ = self.publish(room).await;
    }

    /// Egress may say for ever that a job is active whose process has died. This is true once a job
    /// has given no sign of life for too long.
    async fn is_dead(
        &self,
        room: &Room,
        job: &str,
        status: Option<&VideoStatus>,
        occupants: Option<&Occupants>,
        seen: &mut Absence,
    ) -> bool {
        let Some(occupants) = occupants else {
            return false;
        };
        let grace = match status {
            Some(VideoStatus::Active { .. }) => {
                let heard = room.view().heard_from.clone().filter(|(id, _)| id == job);
                let silent = heard.is_none_or(|(_, at)| at.elapsed() >= self.timing.video_silent);
                if silent && !self.video.answers(job).await {
                    return true;
                }
                self.timing.video_absent
            }
            Some(VideoStatus::Forgotten) => self.timing.video_absent,
            // Not in the room yet, or writing its file after leaving.
            _ => self.timing.video_finish,
        };
        seen.observe(occupants.records(job), Instant::now(), grace)
    }

    /// Stops every video job in the room except `ours`, and returns whether there was one. It was
    /// taken for dead and is back, or the answer to its start got lost. Nobody is told about it.
    async fn stop_other_videos<'a>(
        &self,
        occupants: &Occupants,
        ours: impl Iterator<Item = &'a str> + Clone,
    ) -> bool {
        let mut any = false;
        for job in &occupants.video_jobs {
            if ours.clone().any(|id| id == job) {
                continue;
            }
            match self.video.status(job).await {
                Ok(status) if status.has_ended() => continue,
                _ => {
                    warn!(%job, "stopping a video that belongs to no recording");
                    let _ = self.video.stop(job).await;
                }
            }
            any = true;
        }
        any
    }

    /// Runs after a start that failed or was not answered. Nobody was told about its video, so it is
    /// stopped should it begin, and what it writes is deleted.
    async fn discard_late_video(self: Arc<Self>, room: Arc<Room>, file: PathBuf) {
        let failed = Instant::now();
        while failed.elapsed() < self.timing.late_video {
            tokio::time::sleep(self.timing.poll).await;
            let recording = room.session.lock().await;
            // During a recording `watch` does this.
            if recording.is_none()
                && let Ok(occupants) = self.media.occupants(&room.id).await
            {
                self.stop_other_videos(&occupants, std::iter::empty()).await;
            }
            drop(recording);
            let _ = tokio::fs::remove_file(&file).await;
            let _ = remove_pieces(&file).await;
        }
    }

    async fn finish(self: &Arc<Self>, room: &Arc<Room>, session: Session, interrupted: bool) {
        let ended_at = SystemTime::now().into();
        let progress = Progress {
            id: session.id.clone(),
            begun: Instant::now(),
        };
        room.set(RecordingState::Stopping);
        let _ = self.publish(room).await;
        progress.say("the room was told");

        let mut jobs = session.dead_jobs;
        if let Some(job) = session.video.job() {
            // It may have ended already. Its status tells.
            if let Err(error) = self.video.stop(&job.id).await {
                warn!(%error, "cannot stop the video");
            }
            progress.say("the video was asked to end");
            jobs.push(WatchedJob {
                job: job.clone(),
                began: matches!(session.video, Video::Running(..)),
                seen: session.video_seen,
            });
        }
        let has_video = !(jobs.is_empty() && session.videos.is_empty());
        // Their own tasks, so that giving up on waiting does not interrupt them.
        let audio = tokio::spawn(session.audio.stop());
        let ending = self.clone().end_video_jobs(room.clone(), jobs);
        let mut video = tokio::spawn({
            let progress = progress.clone();
            async move {
                let jobs = ending.await;
                if has_video {
                    progress.say("the video has ended");
                }
                jobs
            }
        });

        let manifest = match tokio::time::timeout(self.timing.audio_stop, audio).await {
            Ok(Ok(Ok(manifest))) => Some(manifest),
            Ok(Ok(Err(error))) => {
                error!(%error, "the audio was not saved");
                None
            }
            Ok(Err(error)) => {
                error!(%error, "the recorder crashed");
                None
            }
            Err(_) => {
                error!("the recorder did not finish in time");
                None
            }
        };
        progress.say("the audio has ended");
        let audio_incomplete = manifest.is_none();
        let ended = Ended {
            ended_at,
            // The recorder keeps a playable manifest while it runs, so a failure loses only the end.
            manifest: manifest
                .or_else(|| read_manifest(&self.recordings_dir.join(&session.id.0)).ok()),
            audio_incomplete,
            id: session.id,
            started_at: session.started_at,
            videos: session.videos,
            video_lost: session.video_lost,
            interrupted,
        };
        if has_video {
            // Already now, or a crash while the video ends would look like one during the recording.
            self.list(&room.id, &ended, RecordedVideo::Finishing, &[])
                .await;
        }

        if let Ok(jobs) = tokio::time::timeout(self.timing.video_finish, &mut video).await {
            self.conclude(room, ended, jobs).await;
            return progress.say("the room was told how it went");
        }
        // The video may still be recording, so the room stays at `stopping`. Counting one more
        // stop keeps a new recording from starting until this one is over.
        warn!("the video has not finished, waiting on");
        room.view().stops_asked += 1;
        let (control, room) = (self.clone(), room.clone());
        tokio::spawn(async move {
            let jobs = video.await;
            control.conclude(&room, ended, jobs).await;
            progress.say("the room was told how it went");
            room.view().stops_done += 1;
        });
    }

    /// Returns how every job ended, or how it still was when it was found to be dead. Waits until nobody
    /// else records the room either.
    async fn end_video_jobs(
        self: Arc<Self>,
        room: Arc<Room>,
        jobs: Vec<WatchedJob>,
    ) -> Vec<(WatchedJob, VideoStatus)> {
        let mut open: Vec<_> = jobs
            .into_iter()
            .map(|job| (job, VideoStatus::Ending))
            .collect();
        let mut ended = Vec::new();
        loop {
            // A media server that was away has to hear that the recording is still being stopped.
            if room.unpublished.load(Ordering::Relaxed) {
                let _ = self.publish(&room).await;
            }
            let occupants = self.media.occupants(&room.id).await.ok();
            let others = match &occupants {
                Some(occupants) => {
                    let ours = open.iter().chain(&ended).map(|(job, _)| &*job.job.id);
                    self.stop_other_videos(occupants, ours).await
                }
                None => false,
            };
            for (mut watched, mut last) in std::mem::take(&mut open) {
                let id = watched.job.id.clone();
                match self.video.status(&id).await {
                    Ok(status) => last = status,
                    Err(error) => warn!(%error, "cannot ask about the video"),
                }
                let left = matches!(&occupants, Some(occupants) if !occupants.records(&id));
                if last.has_ended() || (last == VideoStatus::Forgotten && left) {
                    ended.push((watched, last));
                    continue;
                }
                // Still recording: the request to stop did not arrive.
                if matches!(last, VideoStatus::Starting | VideoStatus::Active { .. }) {
                    let _ = self.video.stop(&id).await;
                }
                let seen = &mut watched.seen;
                let dead = self.is_dead(&room, &id, Some(&last), occupants.as_ref(), seen);
                if dead.await {
                    error!(job = %id, "the video job is gone and did not end, given up");
                    tokio::spawn(self.clone().stop_if_it_returns(room.id.clone(), id));
                    ended.push((watched, last));
                } else {
                    open.push((watched, last));
                }
            }
            if open.is_empty() && !others {
                return ended;
            }
            tokio::time::sleep(self.timing.poll.min(Duration::from_millis(500))).await;
        }
    }

    /// Stops a job that was given up on, should it record the room again after all.
    async fn stop_if_it_returns(self: Arc<Self>, room: RoomId, job: String) {
        loop {
            tokio::time::sleep(self.timing.poll).await;
            match self.video.status(&job).await {
                Ok(VideoStatus::Forgotten) => return,
                Ok(status) if status.has_ended() => return,
                _ => {}
            }
            if matches!(self.media.occupants(&room).await, Ok(o) if o.records(&job)) {
                let _ = self.video.stop(&job).await;
            }
        }
    }

    /// Tells everyone how a stopped recording went, and offers its files.
    async fn conclude(
        self: &Arc<Self>,
        room: &Room,
        mut ended: Ended,
        jobs: Result<Vec<(WatchedJob, VideoStatus)>, JoinError>,
    ) {
        match jobs {
            Ok(jobs) => {
                for (watched, status) in jobs {
                    match status {
                        // The file tells how much of a forgotten one there is.
                        VideoStatus::Complete | VideoStatus::Forgotten => {}
                        // Stopped before the first picture: there was nothing to lose.
                        VideoStatus::Aborted if !watched.began => continue,
                        status => {
                            error!(?status, file = watched.job.file, "the video was not saved");
                            ended.video_lost = true;
                        }
                    }
                    ended.videos.push(watched.job.file);
                }
            }
            Err(error) => {
                error!(%error, "waiting for the video crashed");
                ended.video_lost = true;
            }
        }
        let problem = if ended.audio_incomplete {
            Some(FailureReason::AudioIncomplete)
        } else if ended.interrupted {
            Some(FailureReason::Interrupted)
        } else if ended.video_lost {
            Some(FailureReason::VideoLost)
        } else {
            None
        };
        let video = match (&ended.videos[..], ended.video_lost) {
            ([], true) => RecordedVideo::Lost,
            ([], false) => RecordedVideo::None,
            (_, _) => RecordedVideo::Finishing,
        };
        self.list(&room.id, &ended, video, &[]).await;
        room.set(match problem {
            Some(reason) => RecordingState::Failed { reason },
            None => RecordingState::Idle,
        });
        let _ = self.publish(room).await;

        if video == RecordedVideo::Finishing {
            let finishing = self.clone().finish_videos(room.id.clone(), ended);
            if self.closing.load(Ordering::Relaxed) {
                finishing.await;
            } else {
                tokio::spawn(finishing);
            }
        }
    }

    /// Gives the videos of a recording their sound and adds them to the list.
    async fn finish_videos(self: Arc<Self>, room: RoomId, mut ended: Ended) {
        let _one_at_a_time = self.finishing.lock().await;
        let directory = self.recordings_dir.join(&ended.id.0);
        let mut videos = Vec::new();
        let mut without_sound = false;
        for file in std::mem::take(&mut ended.videos) {
            let finished = match &mut ended.manifest {
                Some(manifest) => finish_in_place(&directory, manifest, &file).await,
                None => Err(RecorderError::UnfinishedVideo("there is no audio".into())),
            };
            if let Err(error) = &finished {
                error!(%error, file, "the video gets no sound");
            }
            match finished {
                Err(RecorderError::BrokenVideo(_)) => ended.video_lost = true,
                Err(RecorderError::VideoTooLate) => {
                    // The server was killed right after the start, and Egress went on alone.
                    ended.video_lost = true;
                    let _ = tokio::fs::remove_file(directory.join(&file)).await;
                    let _ = remove_pieces(&directory.join(&file)).await;
                }
                Err(_) => {
                    without_sound = true;
                    if ended.manifest.is_some() {
                        // The video itself is whole.
                        let _ = remove_pieces(&directory.join(&file)).await;
                    }
                    videos.push(file);
                }
                Ok(name) => {
                    // Some seconds are always missing in one that was put together from its pieces.
                    ended.video_lost |= name != file;
                    videos.push(name);
                }
            }
        }
        let video = if ended.video_lost {
            RecordedVideo::Lost
        } else if without_sound {
            RecordedVideo::WithoutSound
        } else {
            RecordedVideo::Complete
        };
        self.list(&room, &ended, video, &videos).await;
    }

    /// Puts the recording into the list of its room, with its audio and `videos`.
    async fn list(&self, room: &RoomId, ended: &Ended, video: RecordedVideo, videos: &[String]) {
        let directory = self.recordings_dir.join(&ended.id.0);
        if !directory.is_dir() {
            // Its disk may be missing. The next start of the server looks again.
            return error!(id = %ended.id, "the folder of the recording is not there");
        }
        let summary = RecordingSummary {
            id: ended.id.clone(),
            video,
            started_at: ended.started_at,
            ended_at: ended.ended_at,
            interrupted: ended.interrupted,
            files: files_to_serve(&directory, ended.manifest.as_ref(), videos).await,
            texts: RecordingTexts::default(),
        };
        if let Err(error) = self.store.save_recording(room, &summary).await {
            error!(id = %summary.id, %error, "the recording is on the disk, but not in the list yet");
            let (store, room) = (self.store.clone(), room.clone());
            tokio::spawn(async move {
                while store.save_recording(&room, &summary).await.is_err() {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            });
        }
    }
}

/// Finishes a video, puts it into its place and returns its name.
async fn finish_in_place(
    directory: &Path,
    manifest: &mut RecordingManifest,
    file: &str,
) -> Result<String, RecorderError> {
    let rescued = rescued_name(file);
    let known = |video: &&CompositeVideo| video.file == file || video.file == rescued;
    let name = match manifest.videos.iter().find(known) {
        // The server ended before the last step.
        Some(video) => video.file.clone(),
        None => {
            let (folder, mut with_video) = (directory.to_owned(), manifest.clone());
            let original = file.to_owned();
            let finishing = move || {
                let video = finish_video(&folder, &with_video, &original)?;
                let name = video.file.clone();
                with_video.videos.push(video);
                with_video.videos.sort_by_key(|video| video.started_at);
                write_manifest(&folder, &with_video)?;
                Ok::<_, RecorderError>((with_video, name))
            };
            let finished = tokio::task::spawn_blocking(finishing).await;
            let (with_video, name) = finished.map_err(|_| RecorderError::Crashed)??;
            *manifest = with_video;
            name
        }
    };
    let finished = directory.join(finished_name(file));
    if finished.exists() {
        tokio::fs::rename(finished, directory.join(&name)).await?;
        // The list is not to say sooner than the disk that it is there.
        tokio::fs::File::open(directory).await?.sync_all().await?;
    }
    // Not needed any more. There are no pieces if the video was very short.
    let _ = remove_pieces(&directory.join(file)).await;
    if name == rescued {
        let _ = tokio::fs::remove_file(directory.join(file)).await;
    }
    Ok(name)
}

async fn remove_pieces(video: &Path) -> io::Result<()> {
    tokio::fs::remove_dir_all(pieces_of(&video.to_string_lossy())).await
}

/// Removes all videos but those that people were told about, also those that are only written now. Their
/// start was not answered.
async fn remove_untold_videos(directory: PathBuf, mut told: Vec<String>, timing: Timing) {
    let begun = Instant::now();
    if let Ok(manifest) = read_manifest(&directory) {
        told.extend(manifest.videos.into_iter().map(|video| video.file));
    }
    let belongs = |name: &str| {
        told.iter()
            .any(|file| name.starts_with(file) || name == rescued_name(file))
    };
    while begun.elapsed() < timing.late_video {
        let Ok(mut entries) = tokio::fs::read_dir(&directory).await else {
            return;
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("video") && !belongs(&name) {
                warn!(name, "removing a video that nobody was told about");
                let _ = tokio::fs::remove_dir_all(entry.path()).await;
                let _ = tokio::fs::remove_file(entry.path()).await;
            }
        }
        tokio::time::sleep(timing.poll).await;
    }
}
