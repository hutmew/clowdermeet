import type { MouseEvent } from "react";
import type { RecordingId, RoomId } from "../generated/protocol";
import type { NewEmailState, ProofState } from "./proof";

/** The addresses of the pages. */
export const pages = {
  home: "/",
  /** For joining with a link that somebody has received. */
  link: "/?link",
  create: "/new",
  settings: "/settings",
  accounts: "/accounts",
  /** What administrators set for the whole server. */
  server: "/server",
  password: "/password",
  /** For making an account. The secret of a link for it stands behind the #, and is taken out at once. */
  register: "/register",
  /** For whoever has forgotten their password. */
  forgot: "/forgot",
  /** The desktop app opens it. */
  appLogin: "/app-login",
  meeting: (room: RoomId) => `/meetings/${encodeURIComponent(room)}`,
  /** The same right after it was made. */
  created: (room: RoomId) => `/meetings/${encodeURIComponent(room)}#created`,
  recordings: (room: RoomId) => `/meetings/${encodeURIComponent(room)}/recordings`,
  /** What was said in one of them. */
  transcript: (room: RoomId, recording: RecordingId) =>
    `/meetings/${encodeURIComponent(room)}/recordings/${encodeURIComponent(recording)}`,
};

/** What a page of a proof can be given on the way there. */
type Along = Partial<Pick<ProofState, "email" | "link" | "next">>;

/**
 * Opens a page of this client, and gives it something that is for this tab only. It is not in the address, where others
 * would see it. App.tsx loads the page that belongs to it when somebody goes back or forward.
 */
export function goTo(address: string, along: Along) {
  window.history.pushState(along, "", address);
  window.location.reload();
}

type Press = Pick<MouseEvent, "button" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey">;

/** Not one that opens a new tab or saves the page behind the link. */
const isPlain = ({ button, metaKey, ctrlKey, shiftKey, altKey }: Press) =>
  button === 0 && !metaKey && !ctrlKey && !shiftKey && !altKey;

/**
 * For a real link, which can also be opened in a new tab and then begins there without `along`. A plain press takes
 * that with it.
 */
export const linkWith = (address: string, along: Along) => ({
  href: address,
  onClick: (event: MouseEvent) => {
    if (!isPlain(event)) return;
    event.preventDefault();
    goTo(address, along);
  },
});

/** Keeps for this tab how far somebody is on this page. It is there again after a reload. */
export const keepProof = (state: Partial<ProofState>) =>
  window.history.replaceState({ ...window.history.state, ...state }, "");

/** The same for another address of the own account. Null when there is nothing to come back to. */
export const keepNewEmail = (newEmail: NewEmailState | null) =>
  window.history.replaceState(newEmail && { newEmail }, "");

/**
 * For as long as a page of a proof is open: whoever leaves it by one of its links takes the proof and the address out
 * of what it has kept. Otherwise the next person at this computer would only have to go back to set the password of
 * the one before, even after that one has logged in and out again. Returns how to stop.
 */
export function forgetOnLeaving(): () => void {
  const leave = (event: globalThis.MouseEvent) => {
    const to = event.target instanceof Element && event.target.closest<HTMLAnchorElement>("a[href]");
    if (!to || to.target || event.defaultPrevented || !isPlain(event)) return;
    const { link, next } = (window.history.state ?? {}) as Along;
    window.history.replaceState({ link, next }, "");
  };
  // Some browsers keep the whole page in memory, and show it again with all that it knew then.
  const comeBack = ({ persisted }: PageTransitionEvent) => persisted && window.location.reload();
  document.addEventListener("click", leave);
  window.addEventListener("pageshow", comeBack);
  return () => {
    document.removeEventListener("click", leave);
    window.removeEventListener("pageshow", comeBack);
  };
}

/** Leaves this page for good, at the end of what it was for. Whoever goes back finds nothing of what it has kept. */
export function finishAt(address: string) {
  window.history.replaceState(null, "");
  window.location.replace(address);
}
