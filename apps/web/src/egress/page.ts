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
/** A packet that was lost on the way has come again after so long, unless the camera is far away. A request that
 * comes earlier can also be lost: the media server passes on one in 300 ms (infra/compose.yaml), and the last one
 * may have been its own, for the picture that it cut. */
const repairMs = 250;
/** A whole picture has come so long after the first one that cannot be shown. */
const wholeMs = 700;
/** Whole pictures cost everybody in the call some quality, and a camera that is far away and loses packets seems to
 * need one again and again. So the page asks twice at most in this time. Once would be too little: the start of a
 * track often takes one, and pictures that are lost soon after it need another. */
const askAgainMs = 30_000;
const subscribeAgainMs = 10_000;
/** Without a new picture for so long, a camera that moved has lost its network. */
const goneMs = 1000;
/** The new track of a camera that is subscribed again has come after so long. */
const newTrackMs = 2000;

const parameters = new URLSearchParams(window.location.search);
const token = parameters.get("token") ?? "";
const clock = new AudioClock(token);
const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
const ports = new WeakMap<RTCRtpReceiver, MessagePort>();

/** Leads to the worker, which passes on all pictures of this receiver. */
function portOf(receiver: RTCRtpReceiver): MessagePort {
  const known = ports.get(receiver);
  if (known) return known;
  const { port1, port2 } = new MessageChannel();
  receiver.transform = new RTCRtpScriptTransform(worker, port2, [port2]);
  port1.start();
  ports.set(receiver, port1);
  return port1;
}

// Chrome 154, which Egress has, gives the worker no pictures at all unless a receiver gets its transform in the same
// moment in which it is made. livekit-client makes some before it has tracks for them.
const { addTransceiver } = RTCPeerConnection.prototype;
RTCPeerConnection.prototype.addTransceiver = function (...options) {
  const transceiver = addTransceiver.apply(this, options);
  if (options[0] === "video") portOf(transceiver.receiver);
  return transceiver;
};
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
 * the strip. A video element would show it up to three pictures earlier.
 *
 * Sometimes pictures come and none can be shown. Both reasons are faults of the media server (1.14.1) when it
 * changes to another layer, which it does at the start of every track:
 * - It leaves out packets of the first picture and never sends them. Chromium waits 3 s before it asks for a
 *   whole picture, one that needs none of those before it. The page asks much sooner.
 * - It sends two pictures with the same time, one after the other. Chromium concludes that the clock of the
 *   camera hardly moves, and holds back all others for up to 3 s because they seem to be far too early.
 *
 * When a camera gets its network back, its first pictures are up to half a second under way. Chromium then lets all
 * later ones wait too, first for up to 0.4 s more than before and after 5 s often still for 0.1 s. */
class Picture {
  readonly element = document.createElement("canvas");
  readonly track: RemoteTrack;
  private readonly video = document.createElement("video");
  private readonly removed = new AbortController();
  private last = -Infinity;
  private movingSince = 0;
  /** When the pictures came that are newer than what is shown. */
  private waiting: number[] = [];
  /** When the page has asked for a whole picture, the last two times. */
  private asked: [before: number, last: number] = [-Infinity, -Infinity];
  /** How long ago what is shown has arrived, in ms, for the pictures of about the last second. */
  private readonly delays: number[] = [];

  constructor(track: RemoteTrack, onFirst: () => void, onHeldBack: () => void) {
    this.track = track;
    this.video.muted = true;
    const drawing = this.element.getContext("2d", { alpha: false })!;
    const next = (now: number, { receiveTime, width, height }: VideoFrameCallbackMetadata) => {
      this.video.requestVideoFrameCallback(next);
      // The media server ends every track with some black ones.
      if (width === 8 && height === 8) return;
      if (this.element.width !== width || this.element.height !== height) {
        Object.assign(this.element, { width, height });
      }
      drawing.drawImage(this.video, 0, 0);
      // Until now and for half of the time that it stays.
      this.delays.push(now - (receiveTime ?? now) + pictureMs / 2);
      if (this.delays.length > 30) this.delays.shift();
      if (this.last === -Infinity) onFirst();
      // Some cameras give a picture only now and then, and screens stand still for long.
      const moved = this.last - this.movingSince > stillMs && track.source === Track.Source.Camera;
      if (moved && now - this.last > goneMs) onHeldBack();
      if (now - this.last > stillMs) this.movingSince = now;
      this.last = now;
      this.waiting = [];
    };
    this.video.requestVideoFrameCallback(next);
    const port = portOf(track.receiver!);
    const onCome = () => {
      const now = performance.now();
      this.waiting.push(now);
      // Word of a picture can come after it is shown, and the next one of a screen much later.
      if (this.waiting.length < 4) return;
      const [since] = this.waiting as [number];
      const waited = now - since;
      const [before, last] = this.asked;
      // Only once for the same pictures.
      if (waited > repairMs && last < since && now - before > askAgainMs) {
        this.asked = [last, now];
        port.postMessage(null);
      } else if (waited > wholeMs) onHeldBack();
    };
    port.addEventListener("message", onCome, { signal: this.removed.signal });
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
    this.removed.abort();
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
  private publication: RemoteTrackPublication | null = null;
  private subscribedAgainAt = -Infinity;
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
    if (publication?.isEnabled) {
      publication.setVideoDimensions({ width: Math.round(box.width), height: Math.round(box.height) });
    }
    // The last picture stays until the first one of the new track.
    const comesAgain = this.publication?.isMuted === false && performance.now() - this.subscribedAgainAt < newTrackMs;
    if (!publication && comesAgain) return;
    this.publication = publication;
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
    const onFirst = () => {
      this.picture?.remove();
      this.picture = next;
      this.next = null;
      this.element.classList.add("live");
    };
    const next = new Picture(track, onFirst, () => {
      if (!this.publication || performance.now() - this.subscribedAgainAt < subscribeAgainMs) return;
      this.subscribedAgainAt = performance.now();
      subscribeAgain(this.publication);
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

/** What Chromium has learnt about the time of a track it does not know of the next one. */
function subscribeAgain(publication: RemoteTrackPublication) {
  // The media server forgets the size that `show` has asked for, so make that ask again.
  publication.setVideoDimensions({ width: 1, height: 1 });
  publication.once(TrackEvent.Unsubscribed, () => publication.setSubscribed(true));
  publication.setSubscribed(false);
}

let drawnAt = performance.now();

/** The pictures are older than the sound in the files, where such delays are already taken out. */
function drawTime(now: number) {
  // Chromium takes this for a slow network, and pictures would come one or two seconds late for a long time.
  if (now - drawnAt > standstillMs) {
    for (const participant of room.remoteParticipants.values()) {
      for (const publication of participant.videoTrackPublications.values()) {
        if (publication.track) subscribeAgain(publication);
      }
    }
  }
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
