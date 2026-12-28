import { afterEach, describe, expect, test, vi } from "vitest";
import {
  correctLines,
  deleteSummary,
  deleteTranscript,
  endLogin,
  getTranscript,
  joinRoom,
  listMeetings,
  listRecordings,
  logOut,
  makeSummary,
  makeTranscript,
  recordingFileUrl,
  rejoinRoom,
  removeInvited,
  retryTranscript,
  setGuestEntry,
  setInvited,
  startRecording,
  stopSummary,
  stopTranscript,
  toApiFailure,
  transcriptTextUrl,
} from "./api";
import type { TextServices } from "./generated/protocol";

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
    expect.objectContaining({
      method: "POST",
      body: '{"names_services":true}',
      headers: { authorization: "Bearer secret", "content-type": "application/json" },
    }),
  );
});

// Otherwise the server takes it that this client does not say where the audio goes, and the host is warned in vain.
test("joining says that this client names the services", async () => {
  const fetch = answer(new Response("{}"));
  await joinRoom("invite 1", { display_name: "参加者A", request: null });
  expect(fetch).toHaveBeenCalledWith(
    "/api/invites/invite%201/join",
    expect.objectContaining({
      method: "POST",
      body: '{"display_name":"参加者A","request":null,"names_services":true}',
    }),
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

const shown: TextServices = {
  speech: { name: "話す", outside: true },
  summary: { name: "まとめる", outside: true },
};
const order = JSON.stringify({ shown });
const toMake = { terms: ["用語"], summary: true, replace: false, shown };
const correction = { id: 7, text: "カエル", was: "帰る" };

describe.each([undefined, "secret"])("with the session %s", (session) => {
  test.each([
    ["the text", () => getTranscript("r/1", "a?b", session), "GET", "/transcript", undefined],
    ["a transcript", () => makeTranscript("r/1", "a?b", toMake, session), "POST", "/transcript", JSON.stringify(toMake)],
    ["going on", () => retryTranscript("r/1", "a?b", shown, session), "POST", "/transcript/retry", order],
    ["stopping", () => stopTranscript("r/1", "a?b", session), "DELETE", "/transcript/making", undefined],
    ["no transcript", () => deleteTranscript("r/1", "a?b", session), "DELETE", "/transcript", undefined],
    [
      "other words",
      () => correctLines("r/1", "a?b", [correction], session),
      "PUT",
      "/transcript/lines",
      JSON.stringify({ lines: [correction] }),
    ],
    ["a summary", () => makeSummary("r/1", "a?b", shown, session), "POST", "/summary", order],
    ["stopping the summary", () => stopSummary("r/1", "a?b", session), "DELETE", "/summary/making", undefined],
    ["no summary", () => deleteSummary("r/1", "a?b", session), "DELETE", "/summary", undefined],
  ])("asks for %s", async (_, ask, method, address, body) => {
    const fetch = answer(new Response("{}"));
    await ask();
    expect(fetch).toHaveBeenCalledWith(
      `/api/rooms/r%2F1/recordings/a%3Fb${address}`,
      expect.objectContaining({
        method,
        body,
        headers: {
          ...(body && { "content-type": "application/json" }),
          ...(session && { authorization: "Bearer secret" }),
        },
      }),
    );
  });
});

test("an answer without a body is no mistake", async () => {
  for (const ask of [logOut, () => endLogin("l"), () => stopTranscript("r", "a"), () => deleteSummary("r", "a")]) {
    answer(new Response(null, { status: 204 }));
    await expect(ask()).resolves.toBeUndefined();
  }
});

test("the address of a file has no secret in it and keeps the name in its own part", () => {
  expect(recordingFileUrl("rec", "a/b?.wav")).toBe("/api/recordings/rec/files/a%2Fb%3F.wav");
  expect(transcriptTextUrl("a/b?", -210)).toBe("/api/recordings/a%2Fb%3F/transcript.txt?utc_offset=-210");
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
