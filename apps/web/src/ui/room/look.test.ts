import { expect, test } from "vitest";
import { firstLook, withLayout, withPin } from "./look";

test("each layout keeps its own panel and captions", () => {
  const grid = { ...firstLook, panel: "people" as const };
  const stage = withLayout(grid, "stage", false);
  expect(stage).toMatchObject({ layout: "stage", panel: null, captions: true });
  const changed = { ...stage, panel: "records" as const, captions: false };
  const back = withLayout(changed, "grid", false);
  expect(back).toMatchObject({ layout: "grid", panel: "people", captions: false });
  expect(withLayout(back, "stage", false)).toMatchObject({ panel: "records", captions: false });
});

test("in a narrow window another layout is shown without the panel over it", () => {
  const stage = withLayout({ ...firstLook, panel: "people" }, "stage", true);
  expect(withLayout(stage, "grid", true).panel).toBeNull();
});

test("the layout that is shown already changes nothing", () => {
  const look = { ...firstLook, panel: "people" as const };
  expect(withLayout(look, "grid", true)).toBe(look);
});

test("a pin leads to the stage, and without it back to the grid", () => {
  const pinned = withPin(firstLook, "a", false);
  expect(pinned).toMatchObject({ layout: "stage", pinned: "a" });
  expect(withPin(pinned, "b", false)).toMatchObject({ layout: "stage", pinned: "b" });
  expect(withPin(pinned, null, false)).toMatchObject({ layout: "grid", pinned: null });
});
