// Finds the tones of the synthetic people in recordings, and when each was said.
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Syllable } from "./signal.ts";
import { run } from "./stack.ts";

/** Loudness is measured every 5 ms, over 20 ms each time. */
export const stepMs = 5;
const windowMs = 20;

export class Sound {
  readonly samples: Int16Array;
  readonly rate: number;
  /** The time of the first sample. */
  readonly begin: number;

  constructor(samples: Int16Array, rate: number, begin = 0) {
    [this.samples, this.rate, this.begin] = [samples, rate, begin];
  }

  static readWav(path: string, begin = 0): Sound {
    const file = readFileSync(path);
    if (file.toString("latin1", 0, 4) !== "RIFF") throw new Error(`${path} is not a WAV file`);
    for (let at = 12, rate = 0; at + 8 <= file.length; ) {
      const [name, size] = [file.toString("latin1", at, at + 4), file.readUInt32LE(at + 4)];
      if (name === "fmt ") {
        const [format, channels, bits] = [at + 8, at + 10, at + 22].map((place) => file.readUInt16LE(place));
        // 0xfffe is how Apple writes plain samples too.
        if ((format !== 1 && format !== 0xfffe) || channels !== 1 || bits !== 16) {
          throw new Error(`${path} is not 16 bit mono`);
        }
        rate = file.readUInt32LE(at + 12);
      }
      if (name === "data") {
        const start = file.byteOffset + at + 8;
        const bytes = file.buffer.slice(start, start + (Math.min(size, file.length - at - 8) & ~1));
        return new Sound(new Int16Array(bytes as ArrayBuffer), rate, begin);
      }
      at += 8 + size + (size & 1);
    }
    throw new Error(`${path} has no samples`);
  }

  /** The sound of an MP4 file, read by macOS and so not by the decoder that the server uses. */
  static async readMp4(path: string): Promise<Sound> {
    const folder = mkdtempSync(join(tmpdir(), "clowdermeet-e2e-sound-"));
    try {
      const wav = join(folder, "sound.wav");
      await run("/usr/bin/afconvert", ["-f", "WAVE", "-d", "LEI16@48000", "-c", "1", path, wav]);
      return Sound.readWav(wav);
    } finally {
      rmSync(folder, { recursive: true });
    }
  }

  get end() {
    return this.begin + this.samples.length / this.rate;
  }

  /** How loud a tone is, 1 being the loudest possible, in steps from second `from` to second `to`. */
  loudness(hertz: number, from: number, to: number): Float64Array {
    const length = Math.round((windowMs / 1000) * this.rate);
    const [cosine, sine] = [new Float64Array(length), new Float64Array(length)];
    for (let n = 0; n < length; n++) {
      const hann = (1 - Math.cos((2 * Math.PI * (n + 0.5)) / length)) / length / 32768;
      const angle = (2 * Math.PI * hertz * n) / this.rate;
      cosine[n] = 2 * hann * Math.cos(angle);
      sine[n] = 2 * hann * Math.sin(angle);
    }
    return Float64Array.from({ length: Math.round(((to - from) * 1000) / stepMs) }, (_, step) => {
      const middle = (from + (step * stepMs) / 1000 - this.begin) * this.rate;
      const first = Math.round(middle - length / 2);
      let [re, im] = [0, 0];
      for (let n = 0; n < length; n++) {
        const sample = this.samples[first + n] ?? 0;
        re += sample * cosine[n]!;
        im += sample * sine[n]!;
      }
      return Math.hypot(re, im);
    });
  }

  /** The phase of a steady tone in ms, over 0.1 s from second `at`. */
  phaseMs(hertz: number, at: number): number {
    const [first, length] = [Math.round((at - this.begin) * this.rate), this.rate / 10];
    let [re, im] = [0, 0];
    for (let n = first; n < first + length; n++) {
      const angle = (2 * Math.PI * hertz * n) / this.rate;
      re += this.samples[n]! * Math.sin(angle);
      im += this.samples[n]! * Math.cos(angle);
    }
    return (-Math.atan2(im, re) / (2 * Math.PI * hertz)) * 1000;
  }
}

/** The loudness of these words from one time of day to another, measured like that of a recording. */
function loudnessOf(words: Syllable[], fromMs: number, toMs: number): Float64Array {
  const loudness = new Float64Array(Math.round((toMs - fromMs) / stepMs));
  for (const { from, to, gain } of words) {
    if (to < fromMs - windowMs || from > toMs + windowMs) continue;
    const first = Math.max(0, Math.floor((from - fromMs - windowMs) / stepMs));
    for (let step = first; step < Math.min(loudness.length, (to - fromMs + windowMs) / stepMs); step++) {
      for (let part = 0.5; part < windowMs; part++) {
        const at = fromMs + step * stepMs - windowMs / 2 + part;
        const weight = (1 - Math.cos((2 * Math.PI * part) / windowMs)) / windowMs;
        if (at >= from && at < to) loudness[step]! += gain * weight;
      }
    }
  }
  return loudness;
}

/**
 * How many ms later `b` has what `a` has, looking up to `reachMs` to both sides. `likeness` is the
 * correlation there: 1 for the same, about 0 for something else.
 */
export function shift(a: Float64Array, b: Float64Array, reachMs: number): { ms: number; likeness: number } {
  const reach = Math.round(reachMs / stepMs);
  const likeness = (by: number) => {
    let [n, x, y, xx, yy, xy] = [0, 0, 0, 0, 0, 0];
    for (let i = Math.max(0, -by); i < Math.min(a.length, b.length - by); i++) {
      const [p, q] = [a[i]!, b[i + by]!];
      n++;
      x += p;
      y += q;
      xx += p * p;
      yy += q * q;
      xy += p * q;
    }
    const spread = (xx - (x * x) / n) * (yy - (y * y) / n);
    // Hardly any loudness on one side is not alike to anything.
    return spread > 1e-9 * n * n ? (xy - (x * y) / n) / Math.sqrt(spread) : 0;
  };
  let best = { by: 0, likeness: -1 };
  for (let by = -reach; by <= reach; by++) {
    const found = likeness(by);
    if (found > best.likeness) best = { by, likeness: found };
  }
  const [before, after] = [likeness(best.by - 1), likeness(best.by + 1)];
  const tip = (0.5 * (before - after)) / (before - 2 * best.likeness + after || 1);
  return { ms: (best.by + tip) * stepMs, likeness: best.likeness };
}

/** Somebody with a tone of their own, and everything that they have said. */
export type Voice = { hertz: number; said: Syllable[] };

/** How much later than it was said a tone is in a file whose second 0 is `zeroMs` of the clock. */
export function lateness(sound: Sound, zeroMs: number, { hertz, said }: Voice, from: number, to: number) {
  const words = loudnessOf(said, zeroMs + from * 1000, zeroMs + to * 1000);
  return shift(words, sound.loudness(hertz, from, to), 1000);
}

/**
 * How well each second of `copy` is what `original` has `later` seconds later: 1 for the same, less if it is
 * another sound, moved by a fraction of a millisecond, or louder or softer. Silence is the same as silence.
 */
export function sameness(copy: Sound, original: Sound, later: number): number[] {
  return Array.from({ length: Math.ceil(copy.end) }, (_, second) => {
    const a = copy.samples.subarray(second * copy.rate, (second + 1) * copy.rate);
    const first = Math.round((second + later) * copy.rate);
    // What cannot be heard, about -70 dB.
    let [aa, bb, ab] = [a.length * 100, a.length * 100, a.length * 100];
    for (let n = 0; n < a.length; n++) {
      const [p, q] = [a[n]!, original.samples[first + n] ?? 0];
      aa += p * p;
      bb += q * q;
      ab += p * q;
    }
    return (2 * ab) / (aa + bb);
  });
}

export function median(values: number[]): number {
  return values.toSorted((a, b) => a - b)[values.length >> 1] ?? NaN;
}
