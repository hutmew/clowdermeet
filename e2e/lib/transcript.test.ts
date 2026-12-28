import assert from "node:assert/strict";
import { describe, it } from "node:test";
import type { Transcript } from "../../apps/web/src/generated/protocol.ts";
import { voices } from "./services.ts";
import type { Syllable } from "./signal.ts";
import { hasWords, talkOf } from "./transcript.ts";

const [zero, hertz] = [1_000_000, 660];
/** A recording of 30 seconds that began at `zero` of the clock. */
const files = { at: (ms: number) => (ms - zero) / 1000, mixed: { end: 30 } } as Parameters<typeof talkOf>[1];

/** Syllables of 100 ms, five in each second, from one second of the recording to another. */
function talk(from: number, to: number): Syllable[] {
  const count = Math.round((to - from) * 5);
  return Array.from({ length: count }, (_, n) => ({ from: zero + from * 1000 + 200 * n, to: zero + from * 1000 + 200 * n + 100, gain: 0.1 }));
}

const part = (from: number, to: number): Syllable => ({ from: zero + from * 1000, to: zero + to * 1000, gain: 0.1 });

/** What a service that hears talk from these seconds on writes: a word for each second, and a line for ten of them. */
function written(...heard: [from: number, to: number][]): Transcript {
  const lines = heard.flatMap(([from, to]) => {
    const words = Array.from({ length: Math.max(1, Math.round(to - from)) }, (_, n) => voices[hertz]![n % 10]!);
    return Array.from({ length: Math.ceil(words.length / 10) }, (_, n) => ({
      participant_id: "somebody",
      start_ms: Math.round(1000 * (from + 10 * n)),
      text: `${words.slice(10 * n, 10 * n + 10).join("、")}。`,
    }));
  });
  return { speakers: [{ participant_id: "somebody", display_name: "参加者A" }], lines } as unknown as Transcript;
}

const person = (said: Syllable[], cut: Syllable[] = []) => ({ name: "参加者A", hertz, said, cut });

describe("what somebody has said, against a transcript", () => {
  it("is each word once, at its time, and nothing else", () => {
    const said = talkOf(person([...talk(2, 14.9), ...talk(20, 25.9)]), files);
    assert.deepEqual(said.stretches.map(([from, to]) => [from, Math.round(to)]), [[2, 15], [20, 26]]);
    hasWords(written([2, 15], [20, 26]), said);
    assert.throws(() => hasWords(written([2, 15]), said), /the first words/);
    assert.throws(() => hasWords(written([2.5, 15], [20, 26]), said), /the first words/);
    assert.throws(() => hasWords(written([2, 13], [20, 26]), said), /a word of 参加者A for each second/);
    assert.throws(() => hasWords(written([2, 17], [20, 26]), said), /a word of 参加者A for each second/);
    assert.throws(() => hasWords(written([2, 15], [17, 17.1], [20, 26]), said), /has said nothing else/);
  });

  it("begins where a silence has ended in a syllable, and ends where one has begun in a syllable", () => {
    // The rest of a syllable, 0.7 seconds before the next one, and the beginning of one, 0.7 seconds after the last one.
    const said = talkOf(person(talk(10, 14.9), [part(9.2, 9.3), part(15.5, 15.6)]), files);
    assert.deepEqual(said.stretches.map(([from, to]) => [from, Math.round(10 * to) / 10]), [[9.2, 15.6]]);
    assert.deepEqual(said.unsure, []);
    hasWords(written([9.2, 15.6]), said);
    assert.throws(() => hasWords(written([10, 15.6]), said), /the first words/);
    assert.throws(() => hasWords(written([9.2, 17]), said), /a word of 参加者A for each second/);
  });

  it("can be with or without a part of a syllable that is too short to be sure of", () => {
    const said = talkOf(person(talk(10, 14.9), [part(9.27, 9.3), part(15.5, 15.52), part(22, 22.03)]), files);
    assert.deepEqual(said.stretches.map(([from, to]) => [from, Math.round(to)]), [[10, 15]]);
    assert.equal(said.unsure!.length, 3);
    hasWords(written([10, 14.9]), said);
    hasWords(written([9.27, 14.9]), said);
    hasWords(written([10, 15.52]), said);
    hasWords(written([9.27, 15.52], [22, 22.03]), said);
    assert.throws(() => hasWords(written([9.6, 14.9]), said), /the first words/);
    assert.throws(() => hasWords(written([10, 14.9], [22, 24]), said), /began to say/);
    assert.throws(() => hasWords(written([10, 14.9], [18, 18.1]), said), /has said nothing else/);
  });

  it("is cut where the recording begins and ends", () => {
    const said = talkOf(person([part(-0.07, 0.02), ...talk(0.5, 29.5), part(29.9, 30.1), part(31, 31.1)]), files);
    assert.deepEqual(said.stretches.map(([from, to]) => [from, Math.round(to)]), [[0.5, 30]]);
    assert.deepEqual(said.unsure, [[0, 0.02]]);
    hasWords(written([0.5, 30]), said);
    hasWords(written([0, 30]), said);
  });
});
