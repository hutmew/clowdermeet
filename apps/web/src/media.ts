// The only module that knows about LiveKit. Replacing the media server means replacing this file.
import {
  ConnectionError,
  ConnectionErrorReason,
  ConnectionQuality,
  ConnectionState,
  DisconnectReason,
  MediaDeviceFailure,
  Room,
  RoomEvent,
  Track,
  TrackEvent,
  VideoPreset,
  VideoPresets,
  createLocalAudioTrack,
  createLocalVideoTrack,
  type LocalAudioTrack,
  type Participant,
} from "livekit-client";
import type { ParticipantAttributes, Role } from "./generated/protocol";

export type MediaFailure = "denied" | "not_found" | "in_use" | "other";
/** Why nobody hears somebody whose microphone is meant to be on. Undecided: the browser is asking the person. */
export type MicrophoneProblem = MediaFailure | "undecided";
export type ConnectFailure = "unreachable" | "rejected" | "other";
export type EndReason = "left" | "duplicate" | "removed" | "room_closed" | "lost";
export type DeviceKind = "audioinput" | "audiooutput" | "videoinput";
export type DeviceChoice = Partial<Record<DeviceKind, string>>;
export type DeviceOption = { id: string; label: string };

export type CallStatus =
  | { kind: "connecting" }
  | { kind: "connected" }
  | { kind: "reconnecting" }
  | { kind: "ended"; reason: EndReason };

export type VideoHandle = { attach(element: HTMLVideoElement): () => void };

export type Person = {
  id: string;
  name: string;
  isLocal: boolean;
  /** Null for oneself, as long as the media server has not said it. */
  role: Role | null;
  /** Absent: sends no sound at all, which is not always on purpose. */
  voice: "on" | "muted" | "absent";
  speaking: boolean;
  /** Null while it is off. */
  camera: VideoHandle | null;
  /** The screen that they share. */
  screen: VideoHandle | null;
};

export type CallSnapshot = {
  status: CallStatus;
  /** Oneself first. */
  people: Person[];
  /** How well the media server reaches this browser, from 0 to 4. */
  signal: number;
  /** What the person wants. */
  micOn: boolean;
  /** Whether the others can hear it. */
  micSent: boolean;
  /** Set until it is sent, or no longer meant to be. */
  micProblem: MicrophoneProblem | null;
  /** How often the microphone was refused so far. One more refusal after another try changes nothing else. */
  micRefusals: number;
  /** The opened microphone, to show how loud it is. */
  micTrack: MediaStreamTrack | null;
  /** What the person wants. The others see it as soon as `people` has a camera of ours. */
  cameraOn: boolean;
  screenOn: boolean;
  /** The browser refuses to play sound until the user presses something. */
  audioBlocked: boolean;
  roomMetadata: string;
  devices: DeviceChoice;
};

export const canChooseSpeaker = () => "setSinkId" in HTMLMediaElement.prototype;

export function mediaFailure(error: unknown): MediaFailure {
  switch (MediaDeviceFailure.getFailure(error)) {
    case MediaDeviceFailure.PermissionDenied:
      return "denied";
    case MediaDeviceFailure.NotFound:
      return "not_found";
    case MediaDeviceFailure.DeviceInUse:
      return "in_use";
    default:
      return "other";
  }
}

export function connectFailure(error: unknown): ConnectFailure {
  if (!(error instanceof ConnectionError)) return "other";
  switch (error.reason) {
    case ConnectionErrorReason.NotAllowed:
      return "rejected";
    case ConnectionErrorReason.ServerUnreachable:
    case ConnectionErrorReason.Timeout:
    case ConnectionErrorReason.WebSocket:
      return "unreachable";
    default:
      return "other";
  }
}

/** With `askPermission` the browser may prompt, which it must before it reveals device names. */
export async function listDevices(kind: DeviceKind, askPermission: boolean): Promise<DeviceOption[]> {
  const devices = await Room.getLocalDevices(kind, askPermission);
  return devices
    .filter((device) => device.deviceId !== "")
    .map((device, index) => ({ id: device.deviceId, label: device.label || `機器 ${index + 1}` }));
}

export function onDevicesChanged(listener: () => void): () => void {
  navigator.mediaDevices?.addEventListener("devicechange", listener);
  return () => navigator.mediaDevices?.removeEventListener("devicechange", listener);
}

export async function openCameraPreview(deviceId: string | undefined) {
  const track = await createLocalVideoTrack(deviceId ? { deviceId: { exact: deviceId } } : {});
  return {
    video: { attach: (element: HTMLVideoElement) => attach(track, element) } satisfies VideoHandle,
    deviceId: track.mediaStreamTrack.getSettings().deviceId,
    stop: () => track.stop(),
  };
}

/** Only to show how loud it is. Nobody else hears it. */
export async function openMicrophonePreview(deviceId: string | undefined) {
  const track = await createLocalAudioTrack({ deviceId });
  return { track: track.mediaStreamTrack, stop: () => track.stop() };
}

/** Whether the browser refuses it without asking the person. Not every browser tells. */
export async function isRefused(device: "microphone" | "camera"): Promise<boolean> {
  try {
    return (await navigator.permissions.query({ name: device })).state === "denied";
  } catch {
    return false;
  }
}

/** When the person allows or refuses the microphone in the browser itself. */
export function onMicrophonePermission(listener: () => void): () => void {
  const status = Promise.resolve(navigator.permissions?.query({ name: "microphone" }));
  // A browser that does not tell is one where the person has to press the button again.
  status.then((status) => status?.addEventListener("change", listener)).catch(() => {});
  return () => void status.then((status) => status?.removeEventListener("change", listener)).catch(() => {});
}

function attach(track: Track, element: HTMLMediaElement): () => void {
  track.attach(element);
  return () => void track.detach(element);
}

/** A role that is missing or that nobody knows gives no rights, so it counts as a guest's. */
function roleOf(participant: Participant): Role {
  const { role } = participant.attributes as Partial<ParticipantAttributes>;
  return role === "host" || role === "co_host" || role === "invited" ? role : "guest";
}

/** Full until the media server has said something else. */
const signalOf: Record<ConnectionQuality, number> = {
  [ConnectionQuality.Unknown]: 4,
  [ConnectionQuality.Excellent]: 4,
  [ConnectionQuality.Good]: 3,
  [ConnectionQuality.Poor]: 1,
  [ConnectionQuality.Lost]: 0,
};

function endReason(reason: DisconnectReason | undefined): EndReason {
  switch (reason) {
    case DisconnectReason.CLIENT_INITIATED:
      return "left";
    case DisconnectReason.DUPLICATE_IDENTITY:
      return "duplicate";
    case DisconnectReason.PARTICIPANT_REMOVED:
      return "removed";
    case DisconnectReason.ROOM_DELETED:
    case DisconnectReason.ROOM_CLOSED:
      return "room_closed";
    default:
      return "lost";
  }
}

/** A warning that goes away at once would only confuse. */
const WARN_AFTER_MS = 2000;
const TRY_AGAIN_AFTER_MS = 3000;
/** A microphone that we may use normally opens within a second. */
const GIVE_UP_OPENING_AFTER_MS = 10_000;

const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));

/** Trying again helps only after the person has done something. */
export const needsPerson = (problem: MicrophoneProblem | null) => problem === "denied" || problem === "not_found";

/** Whether the browser is waiting for the person to allow the microphone. Also true if it does not tell. */
async function isAsking(): Promise<boolean> {
  try {
    return (await navigator.permissions.query({ name: "microphone" })).state === "prompt";
  } catch {
    return true;
  }
}

/** Our own microphone. Goes on trying as long as it is meant to be on and nobody hears it. */
class Microphone {
  /** What the person wants. */
  on = false;
  problem: MicrophoneProblem | null = null;
  refusals = 0;
  private readonly room: Room;
  private readonly changed: () => void;
  /** The one that is sent, or that we are trying to send. */
  private track: LocalAudioTrack | null = null;
  private trying = false;
  private opening = false;
  private warning: ReturnType<typeof setTimeout> | undefined;
  private nextTry: ReturnType<typeof setTimeout> | undefined;

  constructor(room: Room, changed: () => void) {
    this.room = room;
    this.changed = changed;
  }

  private get publication() {
    return this.room.localParticipant.getTrackPublication(Track.Source.Microphone);
  }

  /** LiveKit also keeps a publication whose device is gone, or gives nothing for a while. */
  get isSent(): boolean {
    const track = this.publication?.audioTrack;
    return !!track && !track.isMuted && !track.isUpstreamPaused && track.mediaStreamTrack.readyState === "live";
  }

  get mediaTrack(): MediaStreamTrack | null {
    return this.publication?.audioTrack?.mediaStreamTrack ?? null;
  }

  private get isMissing(): boolean {
    return this.on && !this.isSent;
  }

  /** While it is not, people are told about that instead, and LiveKit itself is about to send the track anew. */
  private get isConnected(): boolean {
    return this.room.state === ConnectionState.Connected;
  }

  turn(on: boolean) {
    if (!on) {
      this.silence();
      void this.publication?.mute();
      return;
    }
    this.on = true;
    if (this.track) this.track.mediaStreamTrack.enabled = true;
    this.tryNow();
  }

  /** At once, also for a track that the media server has not taken yet, and without telling anybody. */
  silence() {
    this.on = false;
    if (this.track) this.track.mediaStreamTrack.enabled = false;
  }

  close() {
    this.on = false;
    this.track?.stop();
  }

  /** Has to be called whenever something may have changed. */
  tend() {
    if (!this.on || this.isSent) this.problem = null;
    if (!this.isMissing || !this.isConnected) {
      clearTimeout(this.warning);
      clearTimeout(this.nextTry);
      this.warning = this.nextTry = undefined;
      return;
    }
    this.warning ??= setTimeout(() => void this.warn(), WARN_AFTER_MS);
    if (!this.trying && !needsPerson(this.problem)) {
      this.nextTry ??= setTimeout(() => this.tryNow(), TRY_AGAIN_AFTER_MS);
    }
  }

  tryNow() {
    clearTimeout(this.nextTry);
    this.nextTry = undefined;
    if (!this.trying && this.isMissing) void this.attempt();
  }

  private async attempt() {
    this.trying = true;
    try {
      await this.send();
    } catch (error) {
      this.problem = mediaFailure(error);
      if (this.problem === "denied") this.refusals++;
    }
    this.trying = false;
    this.changed();
  }

  private async warn() {
    const problem = this.opening && (await isAsking()) ? "undecided" : "other";
    if (!this.isMissing) return;
    this.problem ??= problem;
    this.changed();
  }

  private async send() {
    const us = this.room.localParticipant;
    const published = this.publication?.audioTrack;
    if (published?.mediaStreamTrack.readyState === "live") return void (await published.unmute());
    if (!this.isConnected) return;
    // First, because some browsers do not open a microphone twice.
    this.track?.stop();
    if (published) await us.unpublishTrack(published);
    const track = await this.open();
    if (!this.on) return track.stop();
    this.track = track;
    try {
      await us.publishTrack(track);
    } catch (error) {
      track.stop();
      throw error;
    }
    // LiveKit does not tell the media server about a mute while it publishes.
    if (!this.on) await track.mute();
  }

  /** Waits as long as the browser is asking the person, but not for a device that does not answer. */
  private async open(): Promise<LocalAudioTrack> {
    this.opening = true;
    try {
      const opened = this.room.localParticipant
        .createTracks({ audio: true })
        .then(([track]) => track as LocalAudioTrack);
      do {
        const track = await Promise.race([opened, wait(GIVE_UP_OPENING_AFTER_MS)]);
        if (!track) continue;
        for (const event of [TrackEvent.Ended, TrackEvent.UpstreamPaused, TrackEvent.UpstreamResumed] as const) {
          track.on(event, this.changed);
        }
        return track;
      } while (await isAsking());
      // Nobody would switch it off if it opened later.
      opened.then((track) => track.stop(), () => {});
      throw new Error("the microphone does not open");
    } finally {
      this.opening = false;
    }
  }
}

export class CallSession {
  private readonly room: Room;
  private readonly microphone: Microphone;
  private openingCamera: Promise<void> | null = null;
  /** Whether the person still wants the camera that is opening. */
  private wantsCamera = false;
  private readonly listeners = new Set<() => void>();
  private readonly videos = new WeakMap<Track, VideoHandle>();
  private readonly audioElements = new Map<Track, HTMLMediaElement>();
  /** The media server has said something about our role. */
  private hasRole = false;
  private status: CallStatus = { kind: "connecting" };
  private snapshot: CallSnapshot;

  constructor(devices: DeviceChoice) {
    this.room = new Room({
      adaptiveStream: true,
      dynacast: true,
      audioCaptureDefaults: {
        deviceId: devices.audioinput,
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: true,
      },
      videoCaptureDefaults: { deviceId: devices.videoinput },
      // LiveKit's own 640x360 layer has 20 pictures a second, and it is the one the recorded video
      // mostly shows.
      publishDefaults: {
        videoSimulcastLayers: [VideoPresets.h180, new VideoPreset(640, 360, 450_000, 30)],
      },
      audioOutput: { deviceId: devices.audiooutput },
    });
    this.microphone = new Microphone(this.room, () => this.update());
    this.snapshot = this.read();
    this.listen();
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => void this.listeners.delete(listener);
  };

  getSnapshot = () => this.snapshot;

  async connect(url: string, token: string): Promise<void> {
    await this.room.connect(url, token);
    this.status = { kind: "connected" };
    this.update();
    await this.startAudio();
  }

  /** The person goes quiet first, so that their last words arrive before the connection is gone. */
  async leave(): Promise<void> {
    // Silence instead of LiveKit's mute, so that the track goes on flowing meanwhile.
    this.microphone.silence();
    if (this.room.localParticipant.getTrackPublication(Track.Source.Microphone)) await wait(300);
    await this.room.disconnect();
  }

  async startAudio(): Promise<void> {
    // A refusal shows up as `audioBlocked`.
    await this.room.startAudio().catch(() => {});
    this.update();
  }

  /** Turning it on again tries at once. What comes of it is in the snapshot. */
  setMicrophone(on: boolean) {
    this.microphone.turn(on);
    this.update();
  }

  /** While the camera opens, the person can take that back, and change their mind again. */
  async setCamera(on: boolean): Promise<MediaFailure | null> {
    const us = this.room.localParticipant;
    this.wantsCamera = on;
    const failure = await this.attempt(async () => {
      if (!this.openingCamera) {
        if (!on || us.getTrackPublication(Track.Source.Camera)) return us.setCameraEnabled(on);
        this.openingCamera = this.openCamera().finally(() => (this.openingCamera = null));
      }
      this.update();
      if (on) await this.openingCamera;
    });
    // Nobody misses a camera that they did not want any more.
    return on && !this.wantsCamera ? null : failure;
  }

  /** LiveKit would leave it on for a while if the person has left before the browser opens it. */
  private async openCamera() {
    const us = this.room.localParticipant;
    const [camera] = await us.createTracks({ video: true });
    if (this.status.kind === "ended" || !this.wantsCamera) return camera!.stop();
    await us.publishTrack(camera!).catch((error: unknown) => {
      camera!.stop();
      throw error;
    });
    this.openingCamera = null;
    // Taken back while the media server was taking it.
    if (!this.wantsCamera) await us.setCameraEnabled(false);
  }

  setScreenShare(on: boolean): Promise<MediaFailure | null> {
    return this.attempt(() => this.room.localParticipant.setScreenShareEnabled(on));
  }

  async switchDevice(kind: DeviceKind, deviceId: string): Promise<MediaFailure | null> {
    const failure = await this.attempt(() => this.room.switchActiveDevice(kind, deviceId));
    // Another microphone may work where the last one did not.
    if (kind === "audioinput") this.microphone.tryNow();
    return failure;
  }

  private async attempt(action: () => Promise<unknown>): Promise<MediaFailure | null> {
    // A step that waited behind a permission prompt can get here after the person has left.
    // Opening a device then would leave it on.
    if (this.status.kind === "ended") return null;
    try {
      await action();
      return null;
    } catch (error) {
      return mediaFailure(error);
    } finally {
      this.update();
    }
  }

  private listen() {
    const update = () => this.update();
    for (const event of [
      RoomEvent.ParticipantConnected,
      RoomEvent.ParticipantDisconnected,
      // Unsubscribed fires while the publication is still listed, so this one is needed too.
      RoomEvent.TrackUnpublished,
      RoomEvent.TrackMuted,
      RoomEvent.TrackUnmuted,
      RoomEvent.LocalTrackPublished,
      RoomEvent.LocalTrackUnpublished,
      RoomEvent.ActiveSpeakersChanged,
      RoomEvent.ConnectionQualityChanged,
      RoomEvent.ParticipantNameChanged,
      RoomEvent.ParticipantAttributesChanged,
      RoomEvent.RoomMetadataChanged,
      RoomEvent.AudioPlaybackStatusChanged,
      RoomEvent.ActiveDeviceChanged,
    ] as const) {
      this.room.on(event, update);
    }

    const setStatus = (status: CallStatus) => {
      this.status = status;
      this.update();
    };
    this.room
      .on(RoomEvent.Reconnecting, () => setStatus({ kind: "reconnecting" }))
      .on(RoomEvent.SignalReconnecting, () => setStatus({ kind: "reconnecting" }))
      .on(RoomEvent.Reconnected, () => setStatus({ kind: "connected" }))
      .on(RoomEvent.Disconnected, (reason) => {
        for (const element of this.audioElements.values()) element.remove();
        this.audioElements.clear();
        this.microphone.close();
        setStatus({ kind: "ended", reason: endReason(reason) });
      })
      .on(RoomEvent.TrackSubscribed, (track) => {
        if (track.kind === Track.Kind.Audio) {
          const element = track.attach();
          document.body.append(element);
          this.audioElements.set(track, element);
        }
        this.update();
      })
      .on(RoomEvent.TrackUnsubscribed, (track) => {
        track.detach();
        this.audioElements.get(track)?.remove();
        this.audioElements.delete(track);
        this.update();
      });
  }

  private update() {
    this.microphone.tend();
    this.snapshot = this.read();
    for (const listener of this.listeners) listener();
  }

  private videoOf(participant: Participant, source: Track.Source): VideoHandle | null {
    const publication = participant.getTrackPublication(source);
    const track = publication?.videoTrack;
    if (!track || publication.isMuted) return null;
    let handle = this.videos.get(track);
    if (!handle) {
      handle = { attach: (element) => attach(track, element) };
      this.videos.set(track, handle);
    }
    return handle;
  }

  private voiceOf(participant: Participant): Person["voice"] {
    if (participant === this.room.localParticipant) {
      if (this.microphone.isSent) return "on";
      return this.microphone.on ? "absent" : "muted";
    }
    if (participant.isMicrophoneEnabled) return "on";
    return participant.getTrackPublication(Track.Source.Microphone) ? "muted" : "absent";
  }

  private read(): CallSnapshot {
    const local = this.room.localParticipant;
    this.hasRole ||= "role" in local.attributes;
    // The media server names them in any order to somebody who comes in. It tells the time to the second, so the
    // identity decides between two who came together, the same way for everybody.
    const others = [...this.room.remoteParticipants.values()].sort(
      (a, b) =>
        (a.joinedAt?.getTime() ?? 0) - (b.joinedAt?.getTime() ?? 0) || (a.identity < b.identity ? -1 : 1),
    );

    const people = [local, ...others].map((participant): Person => {
      const voice = this.voiceOf(participant);
      return {
        id: participant.identity,
        name: participant.name || participant.identity,
        isLocal: participant === local,
        role: participant === local && !this.hasRole ? null : roleOf(participant),
        voice,
        // The media server goes on saying so for a moment after somebody has muted themselves.
        speaking: participant.isSpeaking && voice === "on",
        camera: this.videoOf(participant, Track.Source.Camera),
        screen: this.videoOf(participant, Track.Source.ScreenShare),
      };
    });

    return {
      status: this.status,
      people,
      signal: this.status.kind === "connected" ? signalOf[local.connectionQuality] : 0,
      micOn: this.microphone.on,
      micSent: this.microphone.isSent,
      micProblem: this.status.kind === "connected" ? this.microphone.problem : null,
      micRefusals: this.microphone.refusals,
      micTrack: this.microphone.mediaTrack,
      cameraOn: this.openingCamera ? this.wantsCamera : local.isCameraEnabled,
      screenOn: local.isScreenShareEnabled,
      audioBlocked: !this.room.canPlaybackAudio,
      roomMetadata: this.room.metadata ?? "",
      devices: {
        audioinput: this.room.getActiveDevice("audioinput"),
        audiooutput: this.room.getActiveDevice("audiooutput"),
        videoinput: this.room.getActiveDevice("videoinput"),
      },
    };
  }
}
