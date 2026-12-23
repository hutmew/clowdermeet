import { afterEach, expect, test, vi } from "vitest";
import { joinRoom, recordingFileUrl, rejoinRoom, startRecording, toApiFailure } from "./api";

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

test("the address of a file has no secret in it and keeps the name in its own part", () => {
  expect(recordingFileUrl("rec", "a/b?.wav")).toBe("/api/recordings/rec/files/a%2Fb%3F.wav");
});

test.each([
  ["no network", new TypeError("fetch failed"), { kind: "unreachable" }],
  ["a proxy with nothing behind it", new Response("", { status: 502 }), { kind: "unreachable" }],
  ["the server's own 503", new Response('{"code":"unavailable","message":""}', { status: 503 }), { kind: "api", code: "unavailable" }],
  ["a refusal", new Response('{"code":"forbidden","message":""}', { status: 403 }), { kind: "api", code: "forbidden" }],
  ["a web page instead of JSON", new Response("<html>"), { kind: "unreachable" }],
])("%s", async (_, response, expected) => {
  answer(response);
  expect(await failure(joinRoom("i", { display_name: "n" }))).toEqual(expected);
});
