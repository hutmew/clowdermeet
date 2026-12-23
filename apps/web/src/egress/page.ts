// The page that Egress records. Egress opens it with ?url= and ?token=, begins to record when the console
// says START_RECORDING, and finishes when it says END_RECORDING.
import {
  Room,
  RoomEvent,
  Track,
  TrackEvent,
  type RemoteParticipant,
  type RemoteTrack,
  type RemoteTrackPublication,
} from "livekit-client";
import { AudioClock } from "./clock";
import { arrange, type Box } from "./stage";
import { drawStrip, stripHeight } from "./strip";

/** The recording does not wait longer than this for cameras that do not deliver. */
const patienceMs = 3000;
/** Somebody who leaves keeps the place for so long. A reload is over by then, and nothing has moved. */
const keepPlaceMs = 4000;
/** If the page has not drawn for so long, the machine of Egress stood still. */
const standstillMs = 1000;
/** How long a picture stays. */
const pictureMs = 1000 / 30;
/** Without a new picture for so long, a camera is said to stand still. */
const stillMs = 200;

const parameters = new URLSearchParams(window.location.search);
const token = parameters.get("token") ?? "";
const clock = new AudioClock(token);
/** `show` says which size it wants. adaptiveStream would ask for another one whenever a tile moves. */
const room = new Room({ adaptiveStream: false, dynacast: false });

const stage = document.getElementById("stage")!;
const strip = document.getElementById("strip") as HTMLCanvasElement;
strip.width = window.innerWidth;
strip.height = stripHeight;
const stripDrawing = strip.getContext("2d", { alpha: false })!;

function place(element: HTMLElement, { x, y, width, height }: Box) {
  Object.assign(element.style, {
    left: `${x}px`,
    top: `${y}px`,
    width: `${width}px`,
    height: `${height}px`,
  });
}

/** What one track shows. The page draws every picture itself, so that it comes to the screen together with
 * the strip. A video element would show it up to three pictures earlier. */
class Picture {
  readonly element = document.createElement("canvas");
  readonly track: RemoteTrack;
  private readonly video = document.createElement("video");
  private last = -Infinity;
  private movingSince = 0;
  /** How long ago what is shown has arrived, in ms, for the pictures of about the last second. */
  private readonly delays: number[] = [];

  constructor(track: RemoteTrack, onFirst: () => void) {
    this.track = track;
    this.video.muted = true;
    const drawing = this.element.getContext("2d", { alpha: false })!;
    const next = (now: number, { receiveTime, width, height }: VideoFrameCallbackMetadata) => {
      if (this.element.width !== width || this.element.height !== height) {
        Object.assign(this.element, { width, height });
      }
      drawing.drawImage(this.video, 0, 0);
      // Until now and for half of the time that it stays.
      this.delays.push(now - (receiveTime ?? now) + pictureMs / 2);
      if (this.delays.length > 30) this.delays.shift();
      if (this.last === -Infinity) onFirst();
      if (now - this.last > stillMs) this.movingSince = now;
      this.last = now;
      this.video.requestVideoFrameCallback(next);
    };
    this.video.requestVideoFrameCallback(next);
    track.attach(this.video);
  }

  /** The usual one, because the first pictures wait much longer. */
  get delay() {
    return this.delays.toSorted((a, b) => a - b)[this.delays.length >> 1] ?? 0;
  }

  get moves() {
    return performance.now() - this.last < stillMs && this.last - this.movingSince > stillMs;
  }

  remove() {
    this.track.detach(this.video);
    this.element.remove();
  }
}

/** A place on the stage. It shows the name until there is a picture, and again when there is none. */
class Tile {
  readonly element = document.createElement("div");
  private readonly face = document.createElement("div");
  private readonly label = document.createElement("span");
  private picture: Picture | null = null;
  /** A new track takes over with its first picture, so that nothing flickers. */
  private next: Picture | null = null;
  leftAt: number | null = null;

  constructor() {
    this.element.className = "tile";
    this.face.className = "face";
    this.element.append(this.face, this.label);
    stage.append(this.element);
  }

  set name(name: string) {
    this.label.textContent = name;
    this.face.textContent = [...name][0] ?? "";
  }

  set speaking(speaking: boolean) {
    this.element.classList.toggle("speaking", speaking);
  }

  get delay() {
    return this.picture?.delay ?? null;
  }

  get waits() {
    const picture = this.next ?? this.picture;
    return picture !== null && !picture.moves;
  }

  show(publication: RemoteTrackPublication | null, box: Box) {
    place(this.element, box);
    // The smallest layer that fills the tile. A camera whose connection gets worse stops sending its
    // largest layer first, and until the server has noticed and changed to another one, which takes
    // one or two seconds, the picture stands still.
    publication?.setVideoDimensions({ width: Math.round(box.width), height: Math.round(box.height) });
    this.use(publication?.track ?? null);
  }

  private use(track: RemoteTrack | null) {
    const wanted = this.next ?? this.picture;
    if (wanted?.track === track) return;
    this.next?.remove();
    this.next = null;
    if (!track) {
      this.picture?.remove();
      this.picture = null;
      this.element.classList.remove("live");
      return;
    }
    const next = new Picture(track, () => {
      this.picture?.remove();
      this.picture = next;
      this.next = null;
      this.element.classList.add("live");
    });
    this.next = next;
    this.element.prepend(next.element);
  }

  remove() {
    this.use(null);
    this.element.remove();
  }
}

/** In the order in which they came. */
const people = new Map<string, Tile>();
let screen: Tile | null = null;

function publicationOf(participant: RemoteParticipant, source: Track.Source) {
  const publication = participant.getTrackPublication(source);
  return publication?.track && !publication.isMuted ? (publication as RemoteTrackPublication) : null;
}

function refresh() {
  const present = [...room.remoteParticipants.values()];
  present.sort((a, b) => (a.joinedAt?.getTime() ?? 0) - (b.joinedAt?.getTime() ?? 0));
  for (const participant of present) {
    let tile = people.get(participant.identity);
    if (!tile) {
      tile = new Tile();
      people.set(participant.identity, tile);
    }
    tile.leftAt = null;
    tile.name = participant.name || participant.identity;
    tile.speaking = participant.isSpeaking;
  }
  const now = performance.now();
  for (const [identity, tile] of people) {
    if (room.remoteParticipants.has(identity)) continue;
    tile.leftAt ??= now;
    tile.speaking = false;
    if (now - tile.leftAt < keepPlaceMs) continue;
    tile.remove();
    people.delete(identity);
  }

  const sharing = present.find((participant) => publicationOf(participant, Track.Source.ScreenShare));
  const boxes = arrange(people.size, Boolean(sharing), stage.clientWidth, stage.clientHeight);
  if (sharing) {
    screen ??= new Tile();
    screen.name = `${sharing.name || sharing.identity}の画面`;
    screen.show(publicationOf(sharing, Track.Source.ScreenShare), boxes.screen!);
  } else {
    screen?.remove();
    screen = null;
  }
  [...people].forEach(([identity, tile], n) => {
    const participant = room.remoteParticipants.get(identity);
    tile.show(participant ? publicationOf(participant, Track.Source.Camera) : null, boxes.people[n]!);
  });
}

/** Whether a camera that is on does not show moving pictures yet, or a screen is still on its way. */
function waiting(): boolean {
  const missing = [...room.remoteParticipants.values()].some((participant) =>
    [...participant.videoTrackPublications.values()].some((publication) => !publication.isMuted && !publication.track),
  );
  return missing || [...people.values()].some((tile) => tile.waits);
}

/** Chromium takes a standstill for a slow network. For many seconds after it, pictures come one or two
 * seconds late, which new tracks do not. */
function subscribeAgain() {
  for (const participant of room.remoteParticipants.values()) {
    for (const publication of participant.videoTrackPublications.values()) {
      if (!publication.track) continue;
      // The media server forgets the size that `show` has asked for, so make that ask again.
      publication.setVideoDimensions({ width: 1, height: 1 });
      publication.once(TrackEvent.Unsubscribed, () => publication.setSubscribed(true));
      publication.setSubscribed(false);
    }
  }
}

let drawnAt = performance.now();

/** The pictures are older than the sound in the files, where such delays are already taken out. */
function drawTime(now: number) {
  if (now - drawnAt > standstillMs) subscribeAgain();
  drawnAt = now;
  const delays = [...people.values(), ...(screen ? [screen] : [])].map((tile) => tile.delay).filter((delay) => delay !== null);
  const delay = delays.reduce((sum, delay) => sum + delay, 0) / (delays.length || 1);
  const position = clock.at(now - delay);
  if (position !== null && position >= 0) drawStrip(stripDrawing, position);
  requestAnimationFrame(drawTime);
}

for (const event of [
  RoomEvent.ParticipantConnected,
  RoomEvent.ParticipantDisconnected,
  RoomEvent.ParticipantNameChanged,
  RoomEvent.TrackSubscribed,
  RoomEvent.TrackUnsubscribed,
  RoomEvent.TrackMuted,
  RoomEvent.TrackUnmuted,
  RoomEvent.ActiveSpeakersChanged,
  RoomEvent.Reconnected,
] as const) {
  room.on(event, refresh);
}
// Sound is not played, because Egress records none: the server takes it from the audio files. It is still
// asked for, or the media server would not say who is speaking.
room.on(RoomEvent.Disconnected, () => console.log("END_RECORDING"));

clock.run();
requestAnimationFrame(drawTime);
await room.connect(parameters.get("url") ?? "", token);
refresh();
setInterval(refresh, 1000);
const patience = performance.now() + patienceMs;
while (performance.now() < patience && (waiting() || clock.at(0) === null)) {
  await new Promise((resolve) => setTimeout(resolve, 50));
}
console.log("START_RECORDING");
