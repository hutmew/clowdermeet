import { expect, test } from "vitest";
import { arrange, type Box } from "./stage";

const [width, height] = [1280, 720];

const overlap = (a: Box, b: Box) =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

test.each([
  ["without a screen", false],
  ["beside a screen", true],
])("everybody has a place of the shape of a camera %s", (_, withScreen) => {
  for (let people = 1; people <= 12; people++) {
    const { screen, people: places } = arrange(people, withScreen, width, height);
    expect(places).toHaveLength(people);
    const all = screen ? [screen, ...places] : places;
    for (const [n, box] of all.entries()) {
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.y).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(width);
      expect(box.y + box.height).toBeLessThanOrEqual(height);
      expect(all.slice(n + 1).some((other) => overlap(box, other))).toBe(false);
    }
    for (const box of places) expect(box.width / box.height).toBeCloseTo(16 / 9);
  }
});

test("one person fills the picture, and a screen is much larger than the people beside it", () => {
  expect(arrange(1, false, width, height).people[0]!.width).toBeGreaterThan(width * 0.97);
  const { screen, people } = arrange(3, true, width, height);
  expect(screen!.width).toBeGreaterThan(4 * people[0]!.width);
});
