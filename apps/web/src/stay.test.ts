import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  claim,
  forgetRequest,
  forgetStay,
  keepRequest,
  readRequest,
  readStay,
  remember,
  saveStay,
  wasAwayTooLong,
  type Asked,
  type Stay,
} from "./stay";

const stay: Stay = {
  invite: "one",
  roomId: "r",
  participantId: "p",
  session: "s",
  name: "参加者E",
  joinedAt: 1000,
  hasBeenIn: true,
  microphone: true,
  camera: false,
  devices: { audioinput: "mic-1" },
};

beforeEach(() => {
  const items = new Map<string, string>();
  vi.stubGlobal("sessionStorage", {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => void items.set(key, value),
    removeItem: (key: string) => void items.delete(key),
  });
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

test("a stay is found again for the link it was made with, and no other", () => {
  saveStay(stay);
  expect(readStay("one")).toEqual(stay);
  expect(readStay("two")).toBeNull();
  forgetStay();
  expect(readStay("one")).toBeNull();
});

test("what is switched is remembered, and nothing once the person has left", () => {
  saveStay(stay);
  remember({ camera: true });
  remember({ devices: { videoinput: "cam-2" } });
  expect(readStay("one")).toEqual({ ...stay, camera: true, devices: { audioinput: "mic-1", videoinput: "cam-2" } });
  forgetStay();
  remember({ microphone: false });
  expect(readStay("one")).toBeNull();
});

test("a tab that is opened again after a long time does not come back", () => {
  vi.useFakeTimers();
  saveStay(stay);
  // As long as the page is there, it says so.
  for (let minute = 0; minute < 60; minute++) {
    vi.advanceTimersByTime(60_000);
    remember({});
  }
  vi.advanceTimersByTime(4 * 60_000);
  expect(readStay("one")).toEqual(stay);
  expect(wasAwayTooLong()).toBe(false);
  vi.advanceTimersByTime(2 * 60_000);
  expect(readStay("one")).toBeNull();
  // Nor does a computer that slept with the page open.
  remember({ camera: true });
  expect(readStay("one")).toBeNull();
  expect(wasAwayTooLong()).toBe(true);
  forgetStay();
  expect(wasAwayTooLong()).toBe(false);
});

test("a request to come in is found again for its link, for as long as the server may have it", () => {
  vi.useFakeTimers();
  const { microphone, camera, devices } = stay;
  const asked: Asked = { invite: "one", request: "q", name: "参加者E", askedAt: Date.now(), microphone, camera, devices };
  expect(readRequest("one")).toBeNull();
  keepRequest(asked);
  expect(readRequest("one")).toEqual(asked);
  expect(readRequest("two")).toBeNull();
  // Nobody is a participant because of it.
  expect(readStay("one")).toBeNull();
  vi.advanceTimersByTime(59 * 60_000);
  expect(readRequest("one")).toEqual(asked);
  vi.advanceTimersByTime(60_000);
  expect(readRequest("one")).toBeNull();
  keepRequest({ ...asked, askedAt: Date.now() });
  forgetRequest();
  expect(readRequest("one")).toBeNull();
});

test("a participant that another page holds is not claimed, and one's own stays claimed", async () => {
  const held = new Set(["clowdermeet:taken"]);
  vi.stubGlobal("navigator", {
    locks: {
      request: (name: string, _: unknown, granted: () => Promise<void>) => {
        // What the browser does when the signal runs out while another page holds the lock.
        if (held.has(name)) return Promise.reject(new DOMException("timed out", "TimeoutError"));
        held.add(name);
        return granted();
      },
    },
  });
  expect(await claim("taken")).toBe(false);
  expect(await claim("free")).toBe(true);
  expect(await claim("free")).toBe(true);
});
