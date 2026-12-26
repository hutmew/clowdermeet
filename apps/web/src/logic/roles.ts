import type { Role } from "../generated/protocol";

/**
 * Who may take whom out of a call. Nobody the host. A role that is missing counts as a guest's. Only decides what is
 * shown: the server is what refuses the others.
 */
export function canRemove(mine: Role | null, theirs: Role | null): boolean {
  if (mine === "host") return theirs !== "host";
  return mine === "co_host" && (theirs ?? "guest") === "guest";
}
