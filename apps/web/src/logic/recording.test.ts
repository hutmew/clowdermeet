import { describe, expect, test } from "vitest";
import type { FailureReason, RecordingState, RoomMetadata } from "../generated/protocol";
import {
  canSeeRecordings,
  clockOffset,
  formatDuration,
  parseRecordingMetadata,
  recordingAccess,
  recordingControls,
  recordingNotice,
} from "./recording";

const started = { status: "recording", started_at: 1000, video_started_at: null, video_lost: false } as const;
const audio: RecordingState = { ...started, mode: "audio" };
const video: RecordingState = { ...started, mode: "video" };
const reasons: FailureReason[] = ["could_not_start", "audio_incomplete", "interrupted", "video_lost"];
const failed = (reason: FailureReason, mayList = true) => recordingNotice({ status: "failed", reason }, mayList);

describe("room metadata", () => {
  test("never set means idle", () => expect(parseRecordingMetadata("")).toEqual({ status: "idle" }));
  test("reads the server's JSON", () => {
    const metadata: RoomMetadata = { recording: audio, recording_access: "hosts" };
    expect(parseRecordingMetadata(JSON.stringify(metadata))).toEqual(audio);
  });
  test.each([
    "{",
    "null",
    "{}",
    '{"status":"idle"}',
    '{"recording":null}',
    '{"recording":{"status":"new"}}',
    '{"recording":{"status":"recording"}}',
    '{"recording":{"status":"failed","reason":"new"}}',
  ])("%s is unknown, not idle", (metadata) => expect(parseRecordingMetadata(metadata)).toBeNull());
});

describe("who sees the recordings", () => {
  test("the room's word counts over what was said on joining", () => {
    const metadata: RoomMetadata = { recording: audio, recording_access: "everyone" };
    expect(recordingAccess(JSON.stringify(metadata), "hosts")).toBe("everyone");
    expect(recordingAccess(JSON.stringify({ ...metadata, recording_access: "hosts" }), "everyone")).toBe("hosts");
  });
  test.each(["", "{", "null", '{"recording_access":"new"}'])("%s leaves what was said on joining", (metadata) => {
    expect(recordingAccess(metadata, "hosts")).toBe("hosts");
    expect(recordingAccess(metadata, "everyone")).toBe("everyone");
  });
  test("guests only if everybody may", () => {
    expect(canSeeRecordings("guest", "hosts")).toBe(false);
    expect(canSeeRecordings("guest", "everyone")).toBe(true);
    for (const role of ["host", "co_host"] as const) expect(canSeeRecordings(role, "hosts")).toBe(true);
  });
});

describe("controls", () => {
  test("guests get none in any state", () => {
    for (const state of [{ status: "idle" } as const, audio, video, null]) {
      expect(recordingControls(state, "guest")).toEqual({ kind: "none" });
    }
  });
  test.each(["host", "co_host"] as const)("%s can start, and start again after a failure", (role) => {
    expect(recordingControls({ status: "idle" }, role)).toEqual({ kind: "start" });
    expect(recordingControls({ status: "failed", reason: "interrupted" }, role)).toEqual({ kind: "start" });
  });
  test("only an audio recording can have video added", () => {
    expect(recordingControls(audio, "host")).toEqual({ kind: "stop", startedAt: 1000, canAddVideo: true });
    expect(recordingControls(video, "host")).toEqual({ kind: "stop", startedAt: 1000, canAddVideo: false });
  });
});

describe("notice", () => {
  test("nothing while idle", () => expect(recordingNotice({ status: "idle" }, true)).toBeNull());
  test("says so while video is still being prepared", () => {
    expect(recordingNotice(video, true)?.text).toContain("準備");
    expect(recordingNotice({ ...video, video_started_at: 2000 }, true)?.text).toContain("録画中");
  });
  test("an unreadable state is reported as a problem", () => expect(recordingNotice(null, true)?.tone).toBe("problem"));
  test("lost video is told while the audio goes on, also after video was added again", () => {
    for (const state of [audio, video]) {
      expect(recordingNotice(state, true)?.text).not.toContain("失われた");
      const notice = recordingNotice({ ...state, video_lost: true }, true);
      expect(notice?.text).toContain("失われた映像があります。音声の録音は続いています");
      expect(notice?.startedAt).toBe(1000);
    }
  });
  test("every failure reason has its own message in Japanese", () => {
    const texts = reasons.map((reason) => failed(reason)!.text);
    expect(new Set(texts).size).toBe(reasons.length);
    for (const text of texts) expect(text).not.toMatch(/[a-z_]/i);
  });
  test("only a failure to start says that nothing was recorded", () => {
    expect(failed("could_not_start")?.text).toContain("何も記録されていません");
    for (const reason of reasons.slice(1)) expect(failed(reason)?.text).toContain("録画一覧");
  });
  test("who may not see the list is not sent there", () => {
    for (const reason of reasons) expect(failed(reason, false)?.text).not.toContain("録画一覧");
  });
});

test("the clock offset comes from the Date header, and is nothing without one", () => {
  const date = "Tue, 22 Dec 2026 10:00:00 GMT";
  expect(clockOffset(date, Date.parse(date) - 300_000)).toBe(300_500);
  expect(clockOffset(null, 1000)).toBe(0);
  expect(clockOffset("soon", 1000)).toBe(0);
});

test.each([
  [-5000, "0:00"],
  [9_999, "0:09"],
  [61_000, "1:01"],
  [3_723_000, "1:02:03"],
])("%i ms is shown as %s", (ms, text) => expect(formatDuration(ms)).toBe(text));
