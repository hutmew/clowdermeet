import { expect, test } from "vitest";
import { nearlySquare, smallPlaces } from "./places";

test("everybody finds a place, and never more than one row is unfinished", () => {
  for (let count = 1; count <= 60; count++) {
    const { long, short } = nearlySquare(count);
    expect(long * short).toBeGreaterThanOrEqual(count);
    expect(long * short - count).toBeLessThan(long);
    expect(long - short).toBeGreaterThanOrEqual(0);
    expect(long - short).toBeLessThanOrEqual(1);
  }
  expect(nearlySquare(2)).toEqual({ long: 2, short: 1 });
  expect(nearlySquare(4)).toEqual({ long: 2, short: 2 });
  expect(nearlySquare(5)).toEqual({ long: 3, short: 2 });
});

test("the small pictures keep the size they have in the design, or make room for more", () => {
  expect(smallPlaces(1)).toEqual({ places: 3, amount: "few" });
  expect(smallPlaces(3)).toEqual({ places: 3, amount: "usual" });
  expect(smallPlaces(4)).toEqual({ places: 4, amount: "usual" });
  expect(smallPlaces(7)).toEqual({ places: 7, amount: "many" });
});
