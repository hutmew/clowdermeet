import { afterEach, expect, test, vi } from "vitest";
import {
  endLogin,
  joinRoom,
  listMeetings,
  listRecordings,
  logOut,
  recordingFileUrl,
  rejoinRoom,
  removeInvited,
  setGuestEntry,
  setInvited,
  startRecording,
  toApiFailure,
} from "./api";

afterEach(() => void vi.unstubAllGlobals());

const answer = (response: Response | Error) => {
  const fetch = vi.fn(async () => {
    if (response instanceof Error) throw response;
    return response;
  });
  vi.stubGlobal("fetch", fetch);
  return fetch;
};

const failure = (promise: Promise<unknown>) => promise.then(() => null, toApiFailure);

test("sends the session token and the mode, and nothing about a role", async () => {
  const fetch = answer(new Response('{"status":"starting"}'));
  await startRecording("room 1", "secret", "audio");
  expect(fetch).toHaveBeenCalledWith(
    "/api/rooms/room%201/recording",
    expect.objectContaining({
      method: "PUT",
      body: '{"mode":"audio"}',
      headers: { authorization: "Bearer secret", "content-type": "application/json" },
    }),
  );
});

test("coming back sends the session and no name", async () => {
  const fetch = answer(new Response("{}"));
  await rejoinRoom("room 1", "secret");
  expect(fetch).toHaveBeenCalledWith(
    "/api/rooms/room%201/rejoin",
    expect.objectContaining({ method: "POST", body: undefined, headers: { authorization: "Bearer secret" } }),
  );
});

test("a request that the login decides about says nothing about it", async () => {
  // The browser adds the cookie by itself.
  for (const session of [undefined, "secret"]) {
    const fetch = answer(new Response("{}"));
    await listRecordings("room 1", session);
    expect(fetch).toHaveBeenCalledWith(
      "/api/rooms/room%201/recordings",
      expect.objectContaining({ method: "GET", headers: session ? { authorization: "Bearer secret" } : {} }),
    );
  }
});

test.each([
  ["the last meetings", () => listMeetings(40), "GET", "/api/rooms?count=40", undefined],
  ["somebody on the list", () => setInvited("r/1", "a?b", true), "PUT", "/api/rooms/r%2F1/invited/a%3Fb", '{"co_host":true}'],
  ["somebody off the list", () => removeInvited("r", "a"), "DELETE", "/api/rooms/r/invited/a", undefined],
  ["guest entry", () => setGuestEntry("r", "ask"), "PUT", "/api/rooms/r/guest-entry", '{"guest_entry":"ask"}'],
])("asks for %s", async (_, ask, method, address, body) => {
  const fetch = answer(new Response("{}"));
  await ask();
  expect(fetch).toHaveBeenCalledWith(address, expect.objectContaining({ method, body }));
});

test("an answer without a body is no mistake", async () => {
  for (const ask of [logOut, () => endLogin("l")]) {
    answer(new Response(null, { status: 204 }));
    await expect(ask()).resolves.toBeUndefined();
  }
});

test("the address of a file has no secret in it and keeps the name in its own part", () => {
  expect(recordingFileUrl("rec", "a/b?.wav")).toBe("/api/recordings/rec/files/a%2Fb%3F.wav");
});

test.each([
  ["no network", new TypeError("fetch failed"), { kind: "unreachable" }],
  ["a proxy with nothing behind it", new Response("", { status: 502 }), { kind: "unreachable" }],
  ["the server's own 503", new Response('{"code":"unavailable","message":""}', { status: 503 }), { kind: "api", code: "unavailable" }],
  ["a login that has ended", new Response('{"code":"login_required","message":""}', { status: 401 }), { kind: "api", code: "login_required" }],
  ["a refusal", new Response('{"code":"forbidden","message":""}', { status: 403 }), { kind: "api", code: "forbidden" }],
  ["a web page instead of JSON", new Response("<html>"), { kind: "unreachable" }],
])("%s", async (_, response, expected) => {
  answer(response);
  expect(await failure(joinRoom("i", { display_name: "n", request: null }))).toEqual(expected);
});
