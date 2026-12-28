// What the synthetic people say and show. The same functions run in the browser, which sends the signal,
// and in the tests, which look for it in the recordings. A function sent to the browser can use nothing
// but its arguments, the other functions of this file and `tell`.

export type Colour = "red" | "blue" | "green" | "yellow";
export type Look = { hertz: number; colour: Colour };

/** Talk with its pauses, music that is never quiet, or a microphone that gives nothing but zeros. */
export type Act = "talk" | "music" | "silence";

export const phraseMs = 2000;

export type Syllable = { from: number; to: number; gain: number };

/**
 * What was said, and when pictures were made. On a busy Mac both can be later than planned. `cut` is what was heard of
 * the syllables in which a silence began or ended, which are not in `said`.
 */
export type Signal = { said: Syllable[]; cut: Syllable[]; drawn: number[] };

/** The lowest note of the chord under the music. */
export const chordHertz = 220;

/**
 * What somebody with this tone says in one phrase, of which the clock has one every two seconds:
 * syllables of irregular length, loudness and distance, like talk, and different ones for each pitch.
 * So a piece of a recording tells when it was said.
 */
export function phrase(hertz: number, number: number): Syllable[] {
  let seed = Math.imul((number | 0) ^ Math.imul(hertz, 0x9e3779b1), 0x85ebca6b);
  const random = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let mix = Math.imul(seed ^ (seed >>> 15), seed | 1);
    mix ^= mix + Math.imul(mix ^ (mix >>> 7), mix | 61);
    return ((mix ^ (mix >>> 14)) >>> 0) / 2 ** 32;
  };
  const syllables = [];
  for (let at = number * 2000 + 300 * random(); ; ) {
    const from = at;
    const to = from + 40 + 180 * random();
    if (to > (number + 1) * 2000) return syllables;
    syllables.push({ from, to, gain: 0.25 * 0.2 ** random() });
    at = to + 20 + 500 * random() ** 3;
  }
}

/** Replaces the devices of a page before the app starts. Every picture carries the time it was made. */
export function pretendDevices(look: Look) {
  const signal: Signal = { said: [], cut: [], drawn: [] };
  setInterval(() => {
    if (signal.said.length + signal.cut.length + signal.drawn.length === 0) return;
    void (window as unknown as { tell(signal: Signal): Promise<void> }).tell({
      said: signal.said.splice(0),
      cut: signal.cut.splice(0),
      drawn: signal.drawn.splice(0),
    });
  }, 100);

  function voice(): MediaStreamTrack {
    // Without a loudspeaker. A context that has one stops for a moment when the Mac changes to another one, for example
    // to earphones that somebody puts on, and no real microphone does that. TypeScript does not know the option yet.
    const nowhere = { latencyHint: "interactive", sinkId: { type: "none" } } as const;
    const audio = new AudioContext(nowhere);
    const tone = new OscillatorNode(audio, { frequency: look.hertz });
    // Never quite silent, like a real microphone.
    const hush = 0.002;
    const gate = new GainNode(audio, { gain: hush });
    const out = new MediaStreamAudioDestinationNode(audio, { channelCount: 1 });
    tone.connect(gate).connect(out);
    tone.start();
    void audio.resume();
    // The same words as a melody over a chord, whose notes are nobody's own.
    const chord = new GainNode(audio, { gain: 0 });
    chord.connect(out);
    for (const hertz of [chordHertz, 277.2, 329.6]) {
      const note = new OscillatorNode(audio, { frequency: hertz });
      note.connect(chord);
      note.start();
    }
    let silent = false;
    /** When the last silence began and ended, or the one that is now began, in the time of `audio`. */
    let [silentFrom, silentUntil] = [0, 0];
    const perform = (act: Act) => {
      chord.gain.value = act === "music" ? 0.05 : 0;
      if (silent) silentUntil = audio.currentTime;
      else if (act === "silence") silentFrom = audio.currentTime;
      silent = act === "silence";
      if (silent) tone.disconnect();
      else tone.connect(gate);
    };
    Object.assign(window, { perform });
    let next = 0;
    const planned: Syllable[] = [];
    setInterval(() => {
      if (audio.state !== "running") return void audio.resume();
      const now = Date.now();
      // The sound falls behind the clock if the Mac was too busy to make it.
      const zero = now - audio.currentTime * 1000;
      while (planned[0] && planned[0].to < audio.currentTime) {
        const { from, to, gain } = planned.shift()!;
        const heard = (list: Syllable[], from: number, to: number) => {
          if (to > from) list.push({ from: zero + from * 1000, to: zero + to * 1000, gain });
        };
        if (!silent && from >= silentUntil) {
          heard(signal.said, from, to);
          continue;
        }
        // Silence does not wait for the end of a syllable, and does not end at the beginning of one.
        if (from < silentFrom) heard(signal.cut, from, Math.min(to, silentFrom));
        if (!silent) heard(signal.cut, Math.max(from, silentUntil), to);
      }
      next = Math.max(next, Math.floor(now / 2000));
      for (; next * 2000 < now + 1000; next++) {
        const at = (ms: number) => audio.currentTime + (ms - Date.now()) / 1000;
        for (const { from, to, gain } of phrase(look.hertz, next)) {
          if (from < now) continue;
          const [begin, end] = [at(from), at(to)];
          gate.gain.setTargetAtTime(gain, begin, 0.002);
          gate.gain.setTargetAtTime(hush, end, 0.002);
          planned.push({ from: begin, to: end, gain });
        }
      }
    }, 100);
    return out.stream.getAudioTracks()[0]!;
  }

  function camera(): MediaStreamTrack {
    const canvas = Object.assign(document.createElement("canvas"), { width: 1280, height: 720 });
    const draw = canvas.getContext("2d", { alpha: false })!;
    const [track] = canvas.captureStream(0).getVideoTracks() as CanvasCaptureMediaStreamTrack[];
    const wall = Object.assign(document.createElement("canvas"), { width: 1400, height: 720 });
    const pattern = wall.getContext("2d")!;
    for (let n = 0; n < 4000; n++) {
      const grey = 60 + 100 * Math.random();
      pattern.fillStyle = `rgb(${grey} ${grey} ${grey})`;
      pattern.fillRect(1400 * Math.random(), 720 * Math.random(), 60, 40);
    }
    const start = performance.now();
    let count = 0;
    const show = () => {
      if (track!.readyState === "ended") return;
      const time = Date.now();
      draw.drawImage(wall, -60 - 60 * Math.sin(time / 1500), 0);
      drawCorners(draw);
      drawClock(draw, look.colour, time);
      track!.requestFrame();
      signal.drawn.push(time);
      count = Math.max(count + 1, Math.floor(((performance.now() - start) * 30) / 1000));
      setTimeout(show, start + (count * 1000) / 30 - performance.now());
    };
    show();
    return track!;
  }

  function screen(): MediaStreamTrack {
    const canvas = Object.assign(document.createElement("canvas"), { width: 1600, height: 1000 });
    const draw = canvas.getContext("2d", { alpha: false })!;
    const [track] = canvas.captureStream(0).getVideoTracks() as CanvasCaptureMediaStreamTrack[];
    const show = () => {
      if (track!.readyState === "ended") return;
      drawScreen(draw, look.colour, Date.now());
      track!.requestFrame();
      setTimeout(show, 100);
    };
    show();
    shared = track!;
    return track!;
  }

  let shared: MediaStreamTrack | undefined;
  let sender: RTCRtpSender;
  const { addTransceiver } = RTCPeerConnection.prototype;
  RTCPeerConnection.prototype.addTransceiver = function (...options) {
    const transceiver = addTransceiver.apply(this, options);
    const [track] = options;
    if (track instanceof MediaStreamTrack && track.kind === "video" && track !== shared) sender = transceiver.sender;
    return transceiver;
  };
  /** The camera never sends its next pictures. Those that are lost on the way are sent again. */
  const losePictures = (count: number) => {
    const program = `addEventListener("rtctransform", ({ transformer: { readable, writable } }) => {
      const lost = {};
      const transform = (picture, passed) => {
        // Each picture comes in several sizes.
        const { synchronizationSource: size } = picture.getMetadata();
        lost[size] ??= 0;
        if (lost[size] === ${count}) passed.enqueue(picture);
        else lost[size]++;
      };
      readable.pipeThrough(new TransformStream({ transform })).pipeTo(writable);
    });`;
    const worker = new Worker(URL.createObjectURL(new Blob([program])));
    sender.transform = new RTCRtpScriptTransform(worker);
  };
  Object.assign(window, { losePictures });

  navigator.mediaDevices.getUserMedia = async (wanted) => {
    const tracks = [];
    if (wanted?.audio) tracks.push(voice());
    if (wanted?.video) tracks.push(camera());
    return new MediaStream(tracks);
  };
  navigator.mediaDevices.getDisplayMedia = async () => new MediaStream([screen()]);
}

/** So that it shows when a picture has been cut. */
export function drawCorners(draw: CanvasRenderingContext2D) {
  draw.fillStyle = "#e020e0";
  for (const x of [0, 1220]) for (const y of [0, 660]) draw.fillRect(x, y, 60, 60);
}

/** A frame in the person's colour around 20 black and white fields: 16 bits of time, 4 bits to check. */
export function drawClock(draw: CanvasRenderingContext2D, colour: Colour, time: number) {
  draw.fillStyle = { red: "#e02020", blue: "#2040e0", green: "#10c030", yellow: "#e8c800" }[colour];
  draw.fillRect(340, 150, 600, 420);
  const value = Math.floor(time / 10) & 0xffff;
  const check = (value ^ (value >> 4) ^ (value >> 8) ^ (value >> 12)) & 15;
  const code = (value << 4) | (check ^ 5);
  for (let n = 0; n < 20; n++) {
    draw.fillStyle = (code >> n) & 1 ? "#f0f0f0" : "#101010";
    draw.fillRect(380 + (n % 5) * 104, 190 + Math.floor(n / 5) * 85, 104, 85);
  }
}

/** A page with the clock further to the left than that of a camera. The desktop app shares the same. */
export function drawScreen(draw: CanvasRenderingContext2D, colour: Colour, time: number) {
  draw.fillStyle = "#e8e8e8";
  draw.fillRect(0, 0, 1600, 1000);
  draw.save();
  draw.translate(80 - 340, 60 - 150);
  drawClock(draw, colour, time);
  draw.restore();
}

/**
 * Finds the clocks in a picture. A clock whose fields cannot be read has the time null. The time comes
 * back in units of 10 ms and starts over every 655 s.
 */
export function readClocks({ data, width, height }: ImageData): Partial<Record<Colour, number | null>> {
  const colourAt = (at: number): Colour | null => {
    const [r, g, b] = [data[at]!, data[at + 1]!, data[at + 2]!];
    if (r > g + 70 && r > b + 70 && g < 110) return "red";
    if (b > r + 70 && b > g + 70) return "blue";
    if (g > r + 70 && g > b + 60) return "green";
    if (r > b + 90 && g > b + 70) return "yellow";
    return null;
  };
  const columns: Partial<Record<Colour, Uint16Array>> = {};
  const rows: Partial<Record<Colour, Uint16Array>> = {};
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const colour = colourAt(4 * (y * width + x));
      if (!colour) continue;
      (columns[colour] ??= new Uint16Array(width))[x]!++;
      (rows[colour] ??= new Uint16Array(height))[y]!++;
    }
  }
  const found: Partial<Record<Colour, number | null>> = {};
  for (const colour of Object.keys(columns) as Colour[]) {
    // A line of the frame is as long as its side. Single coloured pixels are not a frame.
    const ends = (counts: Uint16Array) => {
      const least = Math.max(4, Math.max(...counts) / 8);
      return [counts.findIndex((n) => n >= least), counts.findLastIndex((n) => n >= least) + 1] as const;
    };
    const [left, right] = ends(columns[colour]!);
    const [top, bottom] = ends(rows[colour]!);
    const [w, h] = [(right - left) / 600, (bottom - top) / 420];
    if (w * 600 < 30 || h * 420 < 20) continue;
    let code = 0;
    for (let n = 0; n < 20; n++) {
      const x0 = left + (40 + (n % 5) * 104 + 30) * w;
      const y0 = top + (40 + Math.floor(n / 5) * 85 + 25) * h;
      let [sum, count] = [0, 0];
      for (let y = Math.round(y0); y <= y0 + 35 * h; y++) {
        for (let x = Math.round(x0); x <= x0 + 44 * w; x++) {
          sum += data[4 * (y * width + x) + 1]!;
          count++;
        }
      }
      if (sum / count > 128) code |= 1 << n;
    }
    const value = code >> 4;
    const check = (value ^ (value >> 4) ^ (value >> 8) ^ (value >> 12)) & 15;
    found[colour] = (code & 15) === (check ^ 5) ? value : null;
  }
  return found;
}

/** How many corners of cameras a picture shows. */
export function countCorners({ data, width, height }: ImageData): number {
  const isCorner = Uint8Array.from({ length: width * height }, (_, n) => {
    const [r, g, b] = [data[4 * n]!, data[4 * n + 1]!, data[4 * n + 2]!];
    return Math.min(r, b) > g + 70 ? 1 : 0;
  });
  let found = 0;
  for (let first = 0; first < isCorner.length; first++) {
    const open = isCorner[first] ? [first] : [];
    isCorner[first] = 0;
    let size = 0;
    for (let n = open.pop(); n !== undefined; n = open.pop()) {
      size++;
      for (const next of [n - 1, n + 1, n - width, n + width]) {
        if (!isCorner[next]) continue;
        isCorner[next] = 0;
        open.push(next);
      }
    }
    if (size >= 50) found++;
  }
  return found;
}

/** The full time of a clock that was read about at `near`. */
export function fullTime(value: number, near: number): number {
  const round = 0x10000 * 10;
  return value * 10 + round * Math.round((near - value * 10) / round);
}
