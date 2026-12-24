// The measurements themselves: each has to notice the fault that it is there for.
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { apart, talkIsRight } from "./finished.ts";
import { heardBetween, loudest } from "./meeting.ts";
import { countCorners, fullTime, phrase, phraseMs, type Colour } from "./signal.ts";
import { lateness, sameness, Sound } from "./sound.ts";
import { shown, type Picture } from "./video.ts";

const rate = 48_000;
const zero = 1_800_000_000_000;

type Take = { hertz: number; lateMs?: number; from?: number; to?: number; volume?: number };

/** What somebody with this tone says in a minute. */
const voice = (hertz: number) => ({
  hertz,
  said: Array.from({ length: 30 }, (_, n) => phrase(hertz, zero / phraseMs + n)).flat(),
});

/** What these people say in the `seconds` after `begin`, as a recorder would write it. */
function record(voices: Take[], seconds: number, begin = 0): Sound {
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
    const late = lateness(sound, zero, voice(660), 1, 11);
    near(late.ms, 37, 1);
    assert.ok(late.likeness > 0.95);
    near(lateness(sound, zero, voice(1000), 1, 11).ms, 0, 1);
  });

  it("does not take somebody else, silence or a file of another time for the same", () => {
    const sound = record([{ hertz: 660 }], 12);
    assert.ok(lateness(sound, zero, voice(1000), 1, 11).likeness < 0.5);
    assert.ok(lateness(sound, zero + 5000, voice(660), 1, 11).likeness < 0.5);
    assert.equal(lateness(new Sound(new Int16Array(12 * rate), rate), zero, voice(660), 1, 11).likeness, 0);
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

  it("misses words that are gone or moved, but not those of somebody who is a little late", () => {
    const check = (...takes: Take[]) => () => talkIsRight("somebody", record(takes, 12), zero, voice(660), 1, 11);
    check({ hertz: 660 })();
    check({ hertz: 660, to: 6 }, { hertz: 660, from: 6, lateMs: 90 }, { hertz: 1000 })();
    assert.throws(check({ hertz: 660, to: 5 }, { hertz: 660, from: 5.4 }), /missing/);
    assert.throws(check({ hertz: 660, lateMs: 200 }), /not where it was said/);
    assert.throws(check({ hertz: 1000 }), /nothing is like/);
  });

  it("notices each second of a copy that is not the same, also behind music", () => {
    const chord = (sound: Sound) =>
      new Sound(sound.samples.map((value, n) => value + 1500 * Math.sin((2 * Math.PI * 220 * n) / rate)), rate);
    for (const change of [chord, (sound: Sound) => sound]) {
      const mixed = change(record([{ hertz: 660 }, { hertz: 1000 }], 12));
      const copy = (later: number) => new Sound(mixed.samples.slice((3 + later) * rate, (9 + later) * rate), rate);
      assert.ok(sameness(copy(0), mixed, 3).every((likeness) => likeness === 1));
      assert.ok(sameness(copy(0.001), mixed, 3).every((likeness) => likeness < 0.9));
      const loud = new Sound(copy(0).samples.map((value) => 2 * value), rate);
      assert.ok(sameness(loud, mixed, 3).every((likeness) => likeness < 0.9));
      const broken = copy(0);
      broken.samples.fill(0, 2 * rate, 3 * rate);
      assert.deepEqual(sameness(broken, mixed, 3).map((likeness) => likeness > 0.95), [true, true, false, true, true, true]);
    }
    const silence = new Sound(new Int16Array(3 * rate), rate);
    assert.deepEqual(sameness(silence, silence, 0), [1, 1, 1]);
    assert.ok(sameness(record([{ hertz: 660 }], 3), silence, 0).every((likeness) => likeness < 0.1));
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

  it("belong to the sound until somebody leaves, or are late", () => {
    // What this voice says at these seconds is like something else that it said if the time after leaving counts too.
    const left = 9.25;
    const person = { name: "somebody", look: { hertz: 840, colour: "red" as const }, drawn, ...voice(840) };
    const own = { sound: record([{ hertz: 840, to: left }], 14), zeroMs: zero };
    const good = apart(person, own, { pictures: video((n) => n), begins: 0 }, 1, left);
    assert.equal(good.length, 9);
    for (const ms of good) near(ms, 55, 6);
    const late = apart(person, own, { pictures: video((n) => (n < 240 ? n : n - 9)), begins: 0 }, 1, left);
    late.forEach((ms, n) => near(ms, n < 7 ? 55 : 355, 6));
  });

  it("have four corners for each camera, unless they are cut", () => {
    const [width, height] = [640, 180];
    const picture = (cut: number) => {
      const data = new Uint8ClampedArray(4 * width * height);
      for (const left of [0, 330]) {
        for (const [x, y] of [[0, 0], [280, 0], [0, 150], [280, 150]] as const) {
          for (let n = 0; n < 225; n++) {
            const [column, row] = [x + (n % 15), y + Math.floor(n / 15)];
            if (column >= cut) data.set([215, 40, 210, 255], 4 * (row * width + left + column));
          }
        }
      }
      return { data, width, height } as unknown as ImageData;
    };
    assert.deepEqual([countCorners(picture(0)), countCorners(picture(20))], [8, 4]);
  });

  it("carry a time that is right although it starts over", () => {
    for (const time of [zero, zero + 655_355, zero + 7_000_000]) {
      const value = Math.floor(time / 10) & 0xffff;
      near(fullTime(value, time + 9000), time, 10);
    }
  });
});
