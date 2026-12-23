import { expect, test } from "vitest";
import { drawStrip } from "./strip";

/** The fields from left to right, 1 for a bright one. */
function fields(ms: number) {
  const drawn: { x: number; bright: boolean }[] = [];
  const draw = {
    canvas: { width: 1280, height: 16 },
    fillStyle: "",
    fillRect(x: number, _y: number, width: number) {
      expect(width).toBe(32);
      drawn.push({ x, bright: this.fillStyle === "#e0e0e0" });
    },
  };
  drawStrip(draw as unknown as CanvasRenderingContext2D, ms);
  expect(drawn.map(({ x }) => x)).toEqual(Array.from({ length: 40 }, (_, n) => n * 32));
  return drawn.map(({ bright }) => Number(bright)).join("");
}

test("the strip has the time and a sum to check it", () => {
  // The same as in crates/recorder/src/video/strip.rs.
  expect(fields(123_456_789)).toBe("0000011101011011110011010001010101110110");
  expect(fields(123_456_789.4)).toBe(fields(123_456_789));
  expect(fields(123_456_790)).not.toBe(fields(123_456_789));
});
