import { expect, test } from "vitest";
import type { Role } from "../generated/protocol";
import { canRemove } from "./roles";

const all: (Role | null)[] = ["host", "co_host", "invited", "guest", null];
const removable = (mine: Role | null) => all.filter((theirs) => canRemove(mine, theirs));

test("the host takes out everybody but the host, and a co-host only guests", () => {
  expect(removable("host")).toEqual(["co_host", "invited", "guest", null]);
  expect(removable("co_host")).toEqual(["guest", null]);
});

test("nobody else takes anybody out", () => {
  for (const role of ["invited", "guest", null] as const) expect(removable(role)).toEqual([]);
});
