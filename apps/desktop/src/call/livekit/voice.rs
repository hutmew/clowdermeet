//! What we say: the microphone from the permission to the track, and the choice of microphone and speaker.

use std::collections::VecDeque;
use std::time::Duration;

use livekit::options::TrackPublishOptions;
use livekit::prelude::*;
use livekit::rtc_engine::lk_runtime::LkRuntime;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::peer_connection_factory::native::PeerConnectionFactoryExt as _;
use livekit::webrtc::stats::RtcStats;
use tokio::sync::watch;
use tokio::task::{JoinError, JoinSet};
use tokio::time::{Interval, MissedTickBehavior, interval};

use super::TRY_AGAIN_AFTER;
use crate::call::playout::Background;
use crate::call::synthetic::{SAMPLE_RATE, STEP, Tone, device_number};
use crate::call::{
    AskForDevice, Choices, DeviceId, DeviceKind, Equipment, MediaFailure, Microphone, Refusal,
    devices, level,
};
use crate::permission::Permission;

const SYNTHETIC_HERTZ: u32 = 440;
/// How often to look whether the devices are still there.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// Our own microphone, and what we hear the others with.
pub(super) struct OwnVoice {
    equipment: Equipment,
    ask: AskForDevice,
    permission: watch::Receiver<Permission>,
    /// What the person wants.
    is_on: bool,
    /// The person has tried it and does not know yet what comes of that.
    is_tried: bool,
    /// None if no audio device could be opened.
    sound: Option<Sound>,
    opening: JoinSet<anyhow::Result<Sound>>,
    /// The one that is sent, or that we are trying to send. None if we may not use the microphone. The
    /// speakers work without it. Its publication is another one after livekit had to connect anew, and
    /// muting the old one would do nothing.
    track: Option<LocalAudioTrack>,
    /// The attempt to send our track that is under way. A task of its own, because the call has to go on
    /// meanwhile: without an answer from the media server it takes 10 s, and opening the microphone could
    /// even get stuck.
    pub sending: JoinSet<RoomResult<()>>,
    /// Before the next attempt.
    pause: Duration,
    pub microphone: DeviceId,
    pub speaker: DeviceId,
    /// One after the other, in the order in which somebody chose them.
    waiting: VecDeque<Switch>,
    switching: JoinSet<(Switch, Result<(), MediaFailure>)>,
    look: Interval,
    looking: JoinSet<Devices>,
    /// How often in turn there was none. Now and then macOS tells nothing for a moment.
    looks_without_microphone: u32,
    /// For whoever measures how loud it is.
    measured: watch::Sender<Option<LocalAudioTrack>>,
    pub refusal: Option<Refusal>,
}

/// What we hear and are heard with.
#[derive(Clone)]
struct Sound {
    source: RtcAudioSource,
    input: Input,
}

#[derive(Clone)]
enum Input {
    /// The microphone and the speakers stay open as long as this exists.
    Devices(PlatformAudio),
    /// The tone stops when this is dropped.
    Tone(#[expect(dead_code, reason = "dropping it stops the tone")] std::sync::Arc<Background>),
}

#[derive(Clone)]
struct Switch {
    kind: DeviceKind,
    to: DeviceId,
    /// By the person, and not because the one before is gone.
    is_chosen: bool,
}

/// The lasting names of those that are there.
struct Devices {
    microphones: Vec<DeviceId>,
    speakers: Vec<DeviceId>,
}

impl OwnVoice {
    pub fn new(equipment: Equipment, ask: AskForDevice, choices: &Choices) -> Self {
        let mut look = interval(LOOK_EVERY);
        look.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self {
            equipment,
            permission: ask(),
            ask,
            is_on: choices.microphone,
            is_tried: false,
            sound: None,
            opening: JoinSet::new(),
            track: None,
            sending: JoinSet::new(),
            pause: Duration::ZERO,
            microphone: choices.devices.microphone.clone(),
            speaker: choices.devices.speaker.clone(),
            waiting: VecDeque::new(),
            switching: JoinSet::new(),
            look,
            looking: JoinSet::new(),
            looks_without_microphone: 0,
            measured: watch::Sender::new(None),
            refusal: None,
        }
    }

    /// Resolves when the devices are open or cannot be opened. Without them we are in the call too.
    pub async fn open(&mut self) {
        self.begin_to_open();
        if let Some(opened) = self.opening.join_next().await {
            self.follow_opening(opened);
        }
    }

    /// Tells `level` how loud the microphone is while somebody wants to know. Never ends by itself.
    pub fn measure(&self, level: watch::Sender<f32>) -> impl Future<Output = ()> + use<> {
        measure(level, self.measured.subscribe())
    }

    fn begin_to_open(&mut self) {
        let chosen = [
            (DeviceKind::Microphone, self.microphone.clone()),
            (DeviceKind::Speaker, self.speaker.clone()),
        ];
        self.opening.spawn(Sound::open(self.equipment, chosen));
    }

    fn follow_opening(&mut self, opened: Result<anyhow::Result<Sound>, JoinError>) {
        let opened = opened.map_err(anyhow::Error::from).flatten();
        self.sound = opened
            .inspect_err(|error| tracing::warn!(%error, "in the call without sound"))
            .ok();
    }

    pub fn switch(&mut self, on: bool) {
        self.is_on = on;
        if let Some(track) = &self.track {
            match on {
                true => track.unmute(),
                false => track.mute(),
            }
        }
        if on && *self.permission.borrow() != Permission::Granted {
            self.permission = (self.ask)();
            self.is_tried = true;
        }
        if on && self.sound.is_none() && self.opening.is_empty() {
            self.begin_to_open();
        }
    }

    pub fn choose(&mut self, kind: DeviceKind, to: DeviceId) {
        if self.sound.is_none() && self.opening.is_empty() {
            // Nothing could be opened so far. Perhaps this one can.
            *self.chosen(kind) = to;
            return self.begin_to_open();
        }
        self.waiting.push_back(Switch {
            kind,
            to,
            is_chosen: true,
        });
    }

    /// Waits until something happens to the microphone or the speakers, and does what follows from it.
    pub async fn step(&mut self) {
        tokio::select! {
            Ok(()) = self.permission.changed() => {}
            Some(opened) = self.opening.join_next() => self.follow_opening(opened),
            Some(result) = self.sending.join_next() => self.check_sent(result),
            Some(Ok((switch, result))) = self.switching.join_next() => self.follow_switch(switch, result),
            Some(Ok(found)) = self.looking.join_next() => self.compare(&found),
            _ = self.look.tick() => {
                if self.equipment == Equipment::Real && self.looking.is_empty() {
                    self.looking.spawn_blocking(Devices::look);
                }
            }
        }
    }

    pub fn check_sent(&mut self, result: Result<RoomResult<()>, JoinError>) {
        let error = match result {
            Ok(Ok(())) => return,
            Ok(Err(error)) => error.to_string(),
            Err(error) => error.to_string(),
        };
        tracing::warn!(error, "the microphone is not sent, trying again");
        self.pause = TRY_AGAIN_AFTER;
    }

    fn follow_switch(&mut self, switch: Switch, result: Result<(), MediaFailure>) {
        match result {
            Ok(()) => *self.chosen(switch.kind) = switch.to,
            Err(failure) if switch.is_chosen => {
                self.refusal = Some(Refusal::Device(switch.kind, failure));
            }
            Err(failure) => tracing::warn!(?failure, "the device of the system does not open"),
        }
    }

    fn chosen(&mut self, kind: DeviceKind) -> &mut DeviceId {
        match kind {
            DeviceKind::Speaker => &mut self.speaker,
            _ => &mut self.microphone,
        }
    }

    /// WebRTC follows the system by itself as long as nobody has chosen anything else.
    fn compare(&mut self, found: &Devices) {
        let had_microphone = self.has_microphone();
        match found.microphones.is_empty() {
            true => self.looks_without_microphone += 1,
            false => self.looks_without_microphone = 0,
        }
        let lists = [
            (DeviceKind::Microphone, &found.microphones),
            (DeviceKind::Speaker, &found.speakers),
        ];
        for (kind, list) in lists {
            let chosen = self.chosen(kind).clone();
            let is_gone = chosen != DeviceId::OfTheSystem && !list.contains(&chosen);
            let is_back =
                kind == DeviceKind::Microphone && self.has_microphone() && !had_microphone;
            let is_known = self.waiting.iter().any(|switch| switch.kind == kind);
            if (is_gone || is_back) && !list.is_empty() && !is_known && self.switching.is_empty() {
                self.waiting.push_back(Switch {
                    kind,
                    to: DeviceId::OfTheSystem,
                    is_chosen: false,
                });
            }
        }
    }

    fn has_microphone(&self) -> bool {
        self.looks_without_microphone < 2
    }

    /// Does what has become possible: to be called whenever something may have changed.
    pub fn tend(&mut self, us: &LocalParticipant, is_connected: bool) {
        let permission = *self.permission.borrow();
        if self.is_tried && permission != Permission::Undecided {
            self.is_tried = false;
            if permission == Permission::Refused {
                self.refusal = Some(Refusal::Microphone(MediaFailure::Denied));
            }
        }
        self.begin_to_switch();
        // Until the room is connected again, livekit itself is about to send our track anew.
        if !is_connected || !self.sending.is_empty() {
            return;
        }
        let sent = sent(us);
        if !self.has_microphone() {
            if let Some(sent) = sent {
                self.take_away(us.clone(), sent.sid());
            }
            return;
        }
        let may_send = permission == Permission::Granted && sent.is_none();
        let Some(sound) = self.sound.as_ref().filter(|_| may_send) else {
            return;
        };
        let track = LocalAudioTrack::create_audio_track("microphone", sound.source.clone());
        if !self.is_on {
            track.mute();
        }
        self.track = Some(track.clone());
        self.measured.send_replace(Some(track.clone()));
        let (us, pause) = (us.clone(), std::mem::take(&mut self.pause));
        self.sending.spawn(async move {
            tokio::time::sleep(pause).await;
            publish(us, track).await
        });
    }

    fn take_away(&mut self, us: LocalParticipant, sid: TrackSid) {
        let pause = std::mem::take(&mut self.pause);
        self.sending.spawn(async move {
            tokio::time::sleep(pause).await;
            us.unpublish_track(&sid).await?;
            Ok(())
        });
    }

    fn begin_to_switch(&mut self) {
        let Some(sound) = self.sound.as_ref().filter(|_| self.switching.is_empty()) else {
            return;
        };
        let Some(switch) = self.waiting.pop_front() else {
            return;
        };
        let before = match switch.kind {
            DeviceKind::Speaker => self.speaker.clone(),
            _ => self.microphone.clone(),
        };
        let input = sound.input.clone();
        // Asks CoreAudio about every device, which takes a while.
        self.switching.spawn_blocking(move || {
            let result = match &input {
                Input::Devices(audio) => switch_devices(audio, switch.kind, &switch.to, &before)
                    .inspect_err(|failure| {
                        tracing::warn!(?failure, kind = ?switch.kind, "the old device goes on");
                    }),
                Input::Tone(_) => match device_number(switch.kind, &switch.to) {
                    Some(_) => Ok(()),
                    None => Err(MediaFailure::NotFound),
                },
            };
            (switch, result)
        });
    }

    pub fn state(&self, us: &LocalParticipant, is_online: bool) -> Microphone {
        // While there is no connection, people are told about that instead.
        self.state_if(is_online && sent(us).is_none())
    }

    fn state_if(&self, is_unsent: bool) -> Microphone {
        let muted = !self.is_on;
        match *self.permission.borrow() {
            _ if self.sound.is_none() => Microphone::Unavailable { muted },
            // Whoever does not want to be heard is not told why they could not be.
            Permission::Undecided | Permission::Refused if muted => Microphone::Muted,
            Permission::Undecided => Microphone::Undecided,
            Permission::Refused => Microphone::Refused,
            Permission::Granted if muted && !self.has_microphone() => Microphone::Muted,
            Permission::Granted if is_unsent => Microphone::Unsent { muted },
            Permission::Granted if muted => Microphone::Muted,
            Permission::Granted => Microphone::On,
        }
    }

    pub fn failure(&self) -> Option<MediaFailure> {
        let is_missing = self.is_on && self.sound.is_some() && !self.has_microphone();
        is_missing.then_some(MediaFailure::NotFound)
    }

    /// Before leaving. Says whether anything was sent that may still be under way.
    pub fn fall_silent(&mut self, us: &LocalParticipant) -> bool {
        self.sending.abort_all();
        match (&self.track, sent(us)) {
            (Some(track), Some(_)) => {
                // Sends silence. Muting would also tell the media server, which then drops what is still under way.
                track.disable();
                true
            }
            _ => false,
        }
    }
}

/// None also if livekit had to connect anew and the media server did not take our track again.
fn sent(us: &LocalParticipant) -> Option<LocalTrackPublication> {
    let mut publications = us.track_publications().into_values();
    publications.find(|own| own.kind() == TrackKind::Audio)
}

/// Only this opens the microphone: WebRTC records when there is a track to send.
async fn publish(us: LocalParticipant, track: LocalAudioTrack) -> RoomResult<()> {
    let options = TrackPublishOptions {
        source: TrackSource::Microphone,
        ..Default::default()
    };
    us.publish_track(LocalTrack::Audio(track), options).await?;
    Ok(())
}

impl Sound {
    async fn open(
        equipment: Equipment,
        chosen: [(DeviceKind, DeviceId); 2],
    ) -> anyhow::Result<Self> {
        let (source, input) = match equipment {
            Equipment::Real => {
                // Asks CoreAudio about every device, which takes a while.
                let open = move || -> anyhow::Result<PlatformAudio> {
                    let audio = PlatformAudio::new()?;
                    for (kind, id) in chosen {
                        if id != DeviceId::OfTheSystem && change_device(&audio, kind, &id).is_err()
                        {
                            // It is gone since somebody has chosen it. `OwnVoice::compare` finds that out too.
                            tracing::info!(?kind, "the device of the system takes over");
                        }
                    }
                    Ok(audio)
                };
                let devices = tokio::task::spawn_blocking(open).await??;
                // This is where echo cancellation comes from. WebRTC now plays the others and records
                // us through one device module, and livekit creates every track of a device source
                // with WebRTC's own echo canceller, noise suppression and gain control switched on.
                // PlatformAudio's settings only choose hardware versions, which macOS lacks.
                (devices.rtc_source(), Input::Devices(devices))
            }
            Equipment::Synthetic(_) => {
                let source = NativeAudioSource::new(Default::default(), SAMPLE_RATE, 1, 100);
                let tone = Background::spawn(play_tone(source.clone()));
                (RtcAudioSource::Native(source), Input::Tone(tone.into()))
            }
        };
        Ok(Self { source, input })
    }
}

async fn play_tone(source: NativeAudioSource) {
    let mut tone = Tone::new(SYNTHETIC_HERTZ);
    loop {
        let frame = AudioFrame {
            data: tone.next_step().to_vec().into(),
            sample_rate: SAMPLE_RATE,
            num_channels: 1,
            samples_per_channel: STEP as u32,
        };
        // Waits while the queue is full, so this keeps the pace of the clock.
        if source.capture_frame(&frame).await.is_err() {
            return;
        }
    }
}

impl Devices {
    fn look() -> Self {
        let there = |kind| {
            let list = devices::list(Equipment::Real, kind).into_iter();
            // The first is the one of the system.
            list.skip(1).map(|device| device.id).collect()
        };
        Self {
            microphones: there(DeviceKind::Microphone),
            speakers: there(DeviceKind::Speaker),
        }
    }
}

/// If the new device does not open, the old one goes on.
fn switch_devices(
    audio: &PlatformAudio,
    kind: DeviceKind,
    to: &DeviceId,
    before: &DeviceId,
) -> Result<(), MediaFailure> {
    let runtime = LkRuntime::instance();
    let factory = runtime.pc_factory();
    let runs = || match kind {
        DeviceKind::Speaker => factory.playout_is_initialized(),
        _ => factory.recording_is_initialized(),
    };
    let did_run = runs();
    change_device(audio, kind, to).inspect_err(|_| {
        // livekit stops a device before it tries the next one, and leaves it at that if this fails.
        if did_run && !runs() {
            let is_back = change_device(audio, kind, before).is_ok()
                && match kind {
                    DeviceKind::Speaker => factory.init_playout() && factory.start_playout(),
                    _ => factory.init_recording() && factory.start_recording(),
                };
            if !is_back {
                tracing::error!(?kind, "the old device does not open either");
            }
        }
    })
}

fn change_device(
    audio: &PlatformAudio,
    kind: DeviceKind,
    to: &DeviceId,
) -> Result<(), MediaFailure> {
    let name = match to {
        // livekit has it at the first place of its lists too.
        DeviceId::OfTheSystem => None,
        id => Some(devices::name_for_webrtc(kind, id).ok_or(MediaFailure::NotFound)?),
    };
    let is_it = |id: &str| name.as_deref().is_none_or(|name| name == id);
    let changed = match kind {
        DeviceKind::Speaker => {
            let device = audio
                .playout_devices()
                .find(|found| is_it(found.id.as_str()));
            audio.switch_playout_device(&device.ok_or(MediaFailure::NotFound)?.id)
        }
        _ => {
            let device = audio
                .recording_devices()
                .find(|found| is_it(found.id.as_str()));
            audio.switch_recording_device(&device.ok_or(MediaFailure::NotFound)?.id)
        }
    };
    changed.map_err(|error| {
        tracing::warn!(%error, "a device does not open");
        match error {
            AudioError::DeviceNotFound | AudioError::InvalidDeviceIndex => MediaFailure::NotFound,
            _ => MediaFailure::Other,
        }
    })
}

/// Finds out how loud the microphone is, but only while somebody wants to know.
async fn measure(level: watch::Sender<f32>, track: watch::Receiver<Option<LocalAudioTrack>>) {
    let mut clock = interval(level::MEASURE_EVERY);
    clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        clock.tick().await;
        let track = track.borrow().clone();
        // A track that is switched off keeps its last figure.
        let track = track.filter(|track| level.receiver_count() > 0 && !track.is_muted());
        let loudest = match track {
            Some(track) => loudest_sample(&track).await,
            None => 0.,
        };
        let now = level::of_loudest_sample(loudest);
        level.send_if_modified(|shown| {
            let is_other = *shown != now;
            *shown = now;
            is_other
        });
    }
}

async fn loudest_sample(track: &LocalAudioTrack) -> f64 {
    let stats = track.get_stats().await.unwrap_or_default();
    let level = stats.iter().find_map(|stat| match stat {
        RtcStats::MediaSource(stat) => Some(stat.audio.audio_level),
        _ => None,
    });
    level.unwrap_or(0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::{Colour, synthetic};

    fn second(kind: DeviceKind) -> DeviceId {
        synthetic::devices(kind)[1].id.clone()
    }

    /// Somebody who has chosen the second of each kind.
    async fn voice() -> OwnVoice {
        let granted = || watch::Sender::new(Permission::Granted).subscribe();
        let mut choices = Choices::default();
        for kind in [DeviceKind::Microphone, DeviceKind::Speaker] {
            choices.devices.set(kind, second(kind));
        }
        let equipment = Equipment::Synthetic(Colour::Red);
        let mut voice = OwnVoice::new(equipment, std::sync::Arc::new(granted), &choices);
        voice.open().await;
        voice
    }

    fn devices<const M: usize, const S: usize>(
        microphones: [DeviceId; M],
        speakers: [DeviceId; S],
    ) -> Devices {
        Devices {
            microphones: microphones.into(),
            speakers: speakers.into(),
        }
    }

    /// Until nothing is left to do.
    async fn switch_all(voice: &mut OwnVoice) {
        voice.begin_to_switch();
        while let Some(done) = voice.switching.join_next().await {
            let (switch, result) = done.unwrap();
            voice.follow_switch(switch, result);
            voice.begin_to_switch();
        }
    }

    #[tokio::test]
    async fn a_device_that_is_unplugged_gives_way_to_the_one_of_the_system() {
        let other = || DeviceId::Lasting("another one".into());
        let (microphone, speaker) = (second(DeviceKind::Microphone), second(DeviceKind::Speaker));
        let mut voice = voice().await;
        voice.compare(&devices([microphone.clone()], [speaker, other()]));
        switch_all(&mut voice).await;
        assert_eq!(voice.speaker, second(DeviceKind::Speaker));

        voice.compare(&devices([microphone.clone()], [other()]));
        switch_all(&mut voice).await;
        assert_eq!(voice.speaker, DeviceId::OfTheSystem);
        assert_eq!(voice.microphone, microphone);
        // Nobody has asked for it, so nobody is told.
        assert_eq!((voice.refusal, voice.failure()), (None, None));
    }

    #[tokio::test]
    async fn without_any_microphone_it_is_missing_until_there_is_one_again() {
        let speakers = || [second(DeviceKind::Speaker)];
        let mut voice = voice().await;
        // Now and then macOS tells nothing for a moment.
        voice.compare(&devices([], speakers()));
        assert_eq!(voice.failure(), None);
        voice.compare(&devices([], speakers()));
        assert_eq!(voice.failure(), Some(MediaFailure::NotFound));
        // Whoever does not want to be heard does not miss it.
        voice.switch(false);
        assert_eq!(voice.failure(), None);
        voice.switch(true);

        voice.compare(&devices(
            [DeviceId::Lasting("a new one".into())],
            speakers(),
        ));
        assert_eq!(voice.failure(), None);
        switch_all(&mut voice).await;
        assert_eq!(voice.microphone, DeviceId::OfTheSystem);
        assert_eq!(voice.refusal, None);
    }

    #[tokio::test]
    async fn whoever_has_muted_themselves_stays_muted_without_any_device() {
        let mut voice = voice().await;
        voice.follow_opening(Ok(Err(anyhow::anyhow!("no device opens"))));
        for muted in [false, true, false] {
            voice.switch(!muted);
            let state = voice.state_if(true);
            assert_eq!(state, Microphone::Unavailable { muted });
            assert_eq!(state.is_muted(), muted);
        }
    }

    #[tokio::test]
    async fn choices_are_followed_one_after_the_other() {
        let mut voice = voice().await;
        voice.choose(DeviceKind::Microphone, DeviceId::OfTheSystem);
        voice.choose(DeviceKind::Speaker, DeviceId::Lasting("gone".into()));
        voice.choose(DeviceKind::Microphone, second(DeviceKind::Microphone));
        switch_all(&mut voice).await;
        assert_eq!(voice.microphone, second(DeviceKind::Microphone));
        assert_eq!(voice.speaker, second(DeviceKind::Speaker));
        let refusal = Refusal::Device(DeviceKind::Speaker, MediaFailure::NotFound);
        assert_eq!(voice.refusal, Some(refusal));
    }
}
