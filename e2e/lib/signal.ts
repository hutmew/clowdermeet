// What the synthetic people say and show. The same functions run in the browser, which sends the signal,
// and in the tests, which look for it in the recordings. A function sent to the browser can use nothing
// but its arguments and the other functions of this file.

export type Colour = "red" | "blue" | "green" | "yellow";
export type Look = { hertz: number; colour: Colour };

export const phraseMs = 2000;

export type Syllable = { from: number; to: number; gain: number };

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
  const drawn: number[] = [];
  Object.assign(window, { drawn });

  function voice(): MediaStreamTrack {
    const audio = new AudioContext();
    const tone = new OscillatorNode(audio, { frequency: look.hertz });
    // Never quite silent, like a real microphone.
    const hush = 0.002;
    const gate = new GainNode(audio, { gain: hush });
    const out = new MediaStreamAudioDestinationNode(audio, { channelCount: 1 });
    tone.connect(gate).connect(out);
    tone.start();
    void audio.resume();
    let next = 0;
    setInterval(() => {
      if (audio.state !== "running") return void audio.resume();
      const now = Date.now();
      next = Math.max(next, Math.floor(now / 2000));
      for (; next * 2000 < now + 1000; next++) {
        const at = (ms: number) => audio.currentTime + (ms - Date.now()) / 1000;
        for (const { from, to, gain } of phrase(look.hertz, next)) {
          if (from < now) continue;
          gate.gain.setTargetAtTime(gain, at(from), 0.002);
          gate.gain.setTargetAtTime(hush, at(to), 0.002);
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
      drawClock(draw, look.colour, time);
      track!.requestFrame();
      drawn.push(time);
      count = Math.max(count + 1, Math.floor(((performance.now() - start) * 30) / 1000));
      setTimeout(show, start + (count * 1000) / 30 - performance.now());
    };
    show();
    return track!;
  }

  navigator.mediaDevices.getUserMedia = async (wanted) => {
    const tracks = [];
    if (wanted?.audio) tracks.push(voice());
    if (wanted?.video) tracks.push(camera());
    return new MediaStream(tracks);
  };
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

/** The full time of a clock that was read about at `near`. */
export function fullTime(value: number, near: number): number {
  const round = 0x10000 * 10;
  return value * 10 + round * Math.round((near - value * 10) / round);
}
