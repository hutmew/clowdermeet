import { expect, test } from "vitest";
import { dateAndTime } from "./when";

const at = (year: number, month: number, day: number, hours: number, minutes: number) =>
  new Date(year, month - 1, day, hours, minutes).getTime();

test("a moment of this year is written without the year", () => {
  expect(dateAndTime(at(2026, 12, 22, 14, 5), at(2026, 12, 31, 23, 59))).toBe("12月22日　14:05");
  expect(dateAndTime(at(2026, 1, 1, 0, 0), at(2026, 12, 31, 23, 59))).toBe("1月1日　0:00");
});

test("one of another year has it", () => {
  expect(dateAndTime(at(2025, 12, 31, 9, 30), at(2026, 1, 1, 0, 0))).toBe("2025年12月31日　9:30");
});
