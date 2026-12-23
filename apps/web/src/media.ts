// The only module that knows about LiveKit. Replacing the media server means replacing this file.
import {
  ConnectionError,
  ConnectionErrorReason,
  DisconnectReason,
  MediaDeviceFailure,
  Room,
  RoomEvent,
  Track,
  VideoPreset,
  VideoPresets,
  createLocalVideoTrack,
  type Participant,
} from "livekit-client";
import type { ParticipantAttributes, Role } from "./generated/protocol";

export type MediaFailure = "denied" | "not_found" | "in_use" | "other";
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
  /** Null for a participant that the server gave no role. */
  role: Role | null;
  micOn: boolean;
  speaking: boolean;
};

export type Tile = {
  key: string;
  name: string;
  isLocal: boolean;
  source: "camera" | "screen";
  video: VideoHandle | null;
  speaking: boolean;
};

export type CallSnapshot = {
  status: CallStatus;
  people: Person[];
  tiles: Tile[];
  micOn: boolean;
  cameraOn: boolean;
  screenOn: boolean;
  /** The browser refuses to play sound until the user presses something. */
  audioBlocked: boolean;
  recordingMetadata: string;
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
    stop: () => track.stop(),
  };
}

function attach(track: Track, element: HTMLMediaElement): () => void {
  track.attach(element);
  return () => void track.detach(element);
}

function roleOf(participant: Participant): Role | null {
  const { role } = participant.attributes as Partial<ParticipantAttributes>;
  return role === "host" || role === "co_host" || role === "guest" ? role : null;
}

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

export class CallSession {
  private readonly room: Room;
  private readonly listeners = new Set<() => void>();
  private readonly videos = new WeakMap<Track, VideoHandle>();
  private readonly audioElements = new Map<Track, HTMLMediaElement>();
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
    const microphone = this.room.localParticipant.getTrackPublication(Track.Source.Microphone)?.track;
    if (microphone) {
      // Silence instead of LiveKit's mute, so that the track goes on flowing meanwhile.
      microphone.mediaStreamTrack.enabled = false;
      await new Promise((done) => setTimeout(done, 300));
    }
    await this.room.disconnect();
  }

  async startAudio(): Promise<void> {
    // A refusal shows up as `audioBlocked`.
    await this.room.startAudio().catch(() => {});
    this.update();
  }

  setMicrophone(on: boolean): Promise<MediaFailure | null> {
    return this.attempt(() => this.room.localParticipant.setMicrophoneEnabled(on));
  }

  setCamera(on: boolean): Promise<MediaFailure | null> {
    return this.attempt(() => this.room.localParticipant.setCameraEnabled(on));
  }

  setScreenShare(on: boolean): Promise<MediaFailure | null> {
    return this.attempt(() => this.room.localParticipant.setScreenShareEnabled(on));
  }

  switchDevice(kind: DeviceKind, deviceId: string): Promise<MediaFailure | null> {
    return this.attempt(() => this.room.switchActiveDevice(kind, deviceId));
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

  private read(): CallSnapshot {
    const local = this.room.localParticipant;
    const people: Person[] = [];
    const cameras: Tile[] = [];
    const screens: Tile[] = [];

    for (const participant of [local, ...this.room.remoteParticipants.values()]) {
      const isLocal = participant === local;
      const id = participant.identity;
      const name = participant.name || id;
      const speaking = participant.isSpeaking;
      people.push({
        id,
        name,
        isLocal,
        role: roleOf(participant),
        micOn: participant.isMicrophoneEnabled,
        speaking,
      });
      const video = this.videoOf(participant, Track.Source.Camera);
      cameras.push({ key: `${id}:camera`, name, isLocal, source: "camera", video, speaking });
      const screen = this.videoOf(participant, Track.Source.ScreenShare);
      if (screen) {
        screens.push({
          key: `${id}:screen`,
          name,
          isLocal,
          source: "screen",
          video: screen,
          speaking: false,
        });
      }
    }

    return {
      status: this.status,
      people,
      tiles: [...screens, ...cameras],
      micOn: local.isMicrophoneEnabled,
      cameraOn: local.isCameraEnabled,
      screenOn: local.isScreenShareEnabled,
      audioBlocked: !this.room.canPlaybackAudio,
      recordingMetadata: this.room.metadata ?? "",
      devices: {
        audioinput: this.room.getActiveDevice("audioinput"),
        audiooutput: this.room.getActiveDevice("audiooutput"),
        videoinput: this.room.getActiveDevice("videoinput"),
      },
    };
  }
}
