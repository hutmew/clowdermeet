import { expect, test } from "vitest";
import { beginAt, playedLine } from "./playedLine";

const lines = [3_000, 9_000, 9_300, 65_000].map((start_ms, i) => ({ id: 10 + i, start_ms }));

test("a line is played from a little before it, and nothing from before the beginning", () => {
  expect(beginAt(9_000)).toBe(8.5);
  expect(beginAt(200)).toBe(0);
});

test("the line that was pressed is the one that is played at once, also with another one right behind it", () => {
  for (const { id, start_ms } of lines) expect(playedLine(lines, beginAt(start_ms))).toBe(id);
  // The player does not always stand exactly where it was sent.
  expect(playedLine(lines, 8.4999)).toBe(11);
});

test("the last line that has begun stays the played one until the next begins", () => {
  expect(playedLine(lines, 0)).toBeNull();
  expect(playedLine(lines, 5)).toBe(10);
  expect(playedLine(lines, 40)).toBe(12);
  expect(playedLine(lines, 3_600)).toBe(13);
  expect(playedLine([], 5)).toBeNull();
});
