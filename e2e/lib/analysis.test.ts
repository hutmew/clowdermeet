// The measurements themselves: each has to notice the fault that it is there for.
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { heardBetween, loudest, videoOffsets } from "./meeting.ts";
import { fullTime, phrase, phraseMs, type Colour } from "./signal.ts";
import { lateness, Sound } from "./sound.ts";
import { shown, type Picture } from "./video.ts";

const rate = 48_000;
const zero = 1_800_000_000_000;

type Voice = { hertz: number; lateMs?: number; from?: number; to?: number; volume?: number };

/** What these people say in the `seconds` after `begin`, as a recorder would write it. */
function record(voices: Voice[], seconds: number, begin = 0): Sound {
  const samples = new Int16Array(seconds * rate);
  for (const { hertz, lateMs = 0, from = 0, to = Infinity, volume = 1 } of voices) {
    const zeroPhrase = zero / phraseMs;
    for (let number = 0; number <= (begin + seconds) * 1000 / phraseMs; number++) {
      for (const syllable of phrase(hertz, zeroPhrase + number)) {
        const [start, end] = [syllable.from - zero, syllable.to - zero];
        if (start < from * 1000 || end > to * 1000) continue;
        const place = (ms: number) => Math.round(((ms + lateMs) / 1000 - begin) * rate);
        for (let n = Math.max(0, place(start)); n < Math.min(samples.length, place(end)); n++) {
          // Soft edges like those of the real signal.
          const edge = Math.min(1, (n - place(start)) / 192, (place(end) - n) / 192);
          samples[n]! += edge * syllable.gain * volume * 32767 * Math.sin((2 * Math.PI * hertz * n) / rate);
        }
      }
    }
  }
  return new Sound(samples, rate);
}

const near = (value: number, wanted: number, by: number) =>
  assert.ok(Math.abs(value - wanted) <= by, `${value} is not ${wanted}`);

describe("sound", () => {
  it("tells how late somebody is, among others", () => {
    const sound = record([{ hertz: 660, lateMs: 37 }, { hertz: 1000 }], 12);
    const late = lateness(sound, zero, 660, 1, 11);
    near(late.ms, 37, 1);
    assert.ok(late.likeness > 0.95);
    near(lateness(sound, zero, 1000, 1, 11).ms, 0, 1);
  });

  it("does not take somebody else, silence or a file of another time for the same", () => {
    const sound = record([{ hertz: 660 }], 12);
    assert.ok(lateness(sound, zero, 1000, 1, 11).likeness < 0.5);
    assert.ok(lateness(sound, zero + 5000, 660, 1, 11).likeness < 0.5);
    assert.equal(lateness(new Sound(new Int16Array(12 * rate), rate), zero, 660, 1, 11).likeness, 0);
  });

  it("notices a faint second voice in a file", () => {
    assert.ok(loudest(record([{ hertz: 660 }], 6), 820) < 0.01);
    assert.ok(loudest(record([{ hertz: 660 }, { hertz: 820, volume: 0.15 }], 6), 820) > 0.01);
  });

  it("tells when somebody came and left", () => {
    const [from, to] = heardBetween(record([{ hertz: 660, from: 3, to: 8 }], 12), 660);
    near(from, 3.3, 0.5);
    near(to, 7.7, 0.5);
  });

  it("tells where a video really begins", () => {
    const voices = [{ hertz: 660 }, { hertz: 1000 }];
    const mixed = record(voices, 30);
    const video = record(voices, 16, 7.06);
    for (const [claimed, off] of [[7.06, 0], [7, 60], [7.16, -100]] as const) {
      const found = videoOffsets(video, mixed, claimed, [660, 1000], 0, 16);
      assert.equal(found.length, 14);
      for (const { ms } of found) near(ms, off, 1.5);
    }
  });

  it("follows the phase of a steady tone", () => {
    const tone = (lateMs: number) =>
      new Sound(
        Int16Array.from({ length: rate }, (_, n) => 8000 * Math.sin(2 * Math.PI * 440 * (n / rate - lateMs / 1000))),
        rate,
      );
    near(tone(0.4).phaseMs(440, 0.5) - tone(0).phaseMs(440, 0.5), 0.4, 0.01);
  });
});

describe("pictures", () => {
  const drawn = Array.from({ length: 300 }, (_, n) => zero + Math.round((n * 1000) / 30));
  /** A video that shows each picture 50 ms after it was made, unless `instead` says otherwise. */
  const video = (instead: (n: number) => number | null, colour: Colour = "red"): Picture[] =>
    drawn.map((_, n) => {
      const made = instead(n);
      const value = made === null ? null : Math.floor(drawn[made]! / 10) & 0xffff;
      return { time: n / 30 + 0.05, clocks: { [colour]: value } };
    });

  it("are all there in a good video", () => {
    const good = shown(video((n) => n), "red", zero, 0, 11, drawn);
    near(good.lateMs, 55, 6);
    assert.deepEqual([good.lost, good.frozenMs, good.readable], [0, 0, 1]);
  });

  it("are missed when they are lost, frozen, unreadable or of somebody else", () => {
    near(shown(video((n) => n - (n % 2)), "red", zero, 0, 11, drawn).lost, 0.5, 0.01);
    near(shown(video((n) => (n > 100 && n < 160 ? 100 : n)), "red", zero, 0, 11, drawn).frozenMs, 59_000 / 30, 1);
    near(shown(video((n) => (n % 4 ? n : null)), "red", zero, 0, 11, drawn).readable, 0.75, 0.01);
    assert.equal(shown(video((n) => n), "blue", zero, 0, 11, drawn).readable, 0);
  });

  it("carry a time that is right although it starts over", () => {
    for (const time of [zero, zero + 655_355, zero + 7_000_000]) {
      const value = Math.floor(time / 10) & 0xffff;
      near(fullTime(value, time + 9000), time, 10);
    }
  });
});
