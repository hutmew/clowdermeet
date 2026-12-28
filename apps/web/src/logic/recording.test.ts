import { describe, expect, test } from "vitest";
import type { FailureReason, GuestEntry, RecordingState, RoomMetadata } from "../generated/protocol";
import {
  canSeeRecordings,
  clockOffset,
  describeDuration,
  formatDuration,
  guestEntry,
  isActive,
  isHostOrCoHost,
  parseRecordingMetadata,
  recordingAccess,
  recordingChoices,
  recordingPhase,
  recordingProblem,
} from "./recording";

const started = { status: "recording", started_at: 1000, video_started_at: null, video_lost: false } as const;
const audio: RecordingState = { ...started, mode: "audio" };
const video: RecordingState = { ...started, mode: "video" };
const reasons: FailureReason[] = ["could_not_start", "audio_incomplete", "interrupted", "video_lost"];
const failed = (reason: FailureReason, mayList = true) => recordingProblem({ status: "failed", reason }, mayList);

describe("room metadata", () => {
  test("never set means idle", () => expect(parseRecordingMetadata("")).toEqual({ status: "idle" }));
  test("reads the server's JSON", () => {
    const metadata: RoomMetadata = { recording: audio, recording_access: "hosts", guest_entry: "ask", text_services: null };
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

test("a recording that begins or ends counts as one, and one that failed does not", () => {
  const begun: RecordingState[] = [{ status: "starting" }, audio, video, { status: "stopping" }];
  expect(begun.filter(isActive)).toEqual(begun);
  const none: RecordingState[] = [{ status: "idle" }, { status: "failed", reason: "interrupted" }];
  expect(none.filter(isActive)).toEqual([]);
});

describe("who sees the recordings", () => {
  test("the room's word counts over what was said on joining", () => {
    const metadata: RoomMetadata = { recording: audio, recording_access: "everyone", guest_entry: "ask", text_services: null };
    expect(recordingAccess(JSON.stringify(metadata), "hosts")).toBe("everyone");
    expect(recordingAccess(JSON.stringify({ ...metadata, recording_access: "hosts" }), "everyone")).toBe("hosts");
  });
  test.each(["", "{", "null", '{"recording_access":"new"}'])("%s leaves what was said on joining", (metadata) => {
    expect(recordingAccess(metadata, "hosts")).toBe("hosts");
    expect(recordingAccess(metadata, "everyone")).toBe("everyone");
  });
  test("guests and invited people only if everybody may", () => {
    for (const role of ["guest", "invited"] as const) {
      expect(canSeeRecordings(role, "hosts")).toBe(false);
      expect(canSeeRecordings(role, "everyone")).toBe(true);
    }
    for (const role of ["host", "co_host"] as const) expect(canSeeRecordings(role, "hosts")).toBe(true);
  });
});

test("an invited person has none of the buttons of a co-host, and neither has somebody without a role", () => {
  expect((["host", "co_host", "invited", "guest", null] as const).filter(isHostOrCoHost)).toEqual(["host", "co_host"]);
});

describe("guest entry", () => {
  const all: GuestEntry[] = ["open", "ask", "closed"];
  test("the room's word counts over what was said on joining", () => {
    for (const said of all) {
      const metadata: RoomMetadata = { recording: audio, recording_access: "hosts", guest_entry: said, text_services: null };
      for (const atJoin of all) expect(guestEntry(JSON.stringify(metadata), atJoin)).toBe(said);
    }
  });
  test("a room that has not said anything yet leaves what was said on joining", () => {
    for (const atJoin of all) expect(guestEntry("", atJoin)).toBe(atJoin);
  });
  test.each(["{", "null", "{}", '{"guest_entry":"new"}'])("%s is not an open door", (metadata) => {
    expect(guestEntry(metadata, "open")).toBe("ask");
  });
});

describe("phases", () => {
  test("video that is still being prepared is not recorded yet", () => {
    expect(recordingPhase(audio)).toBe("audio");
    expect(recordingPhase(video)).toBe("preparing");
    expect(recordingPhase({ ...video, video_started_at: 2000 })).toBe("video");
  });
  test("a state that cannot be read is unknown, and nothing can be done about it", () => {
    expect(recordingPhase(null)).toBe("unknown");
    expect(recordingChoices.unknown).toEqual([]);
  });
  test("it can be started, and started again after a failure", () => {
    for (const phase of ["idle", "failed"] as const) expect(recordingChoices[phase]).toEqual(["audio", "video"]);
  });
  test("whatever is running can be stopped, and only a recording of the sound can have video added", () => {
    for (const phase of ["starting", "audio", "preparing", "video"] as const) {
      expect(recordingChoices[phase]).toContain("stop");
      expect(recordingChoices[phase].includes("add_video")).toBe(phase === "audio");
    }
  });
});

describe("problems", () => {
  test("none while it is idle or runs well", () => {
    for (const state of [{ status: "idle" } as const, audio, video]) expect(recordingProblem(state, true)).toBeNull();
  });
  test("an unreadable state is one", () => expect(recordingProblem(null, true)).toContain("確認できません"));
  test("lost video is told while the audio goes on, also after video was added again", () => {
    for (const state of [audio, video]) {
      expect(recordingProblem({ ...state, video_lost: true }, true)).toBe(
        "失われた映像があります。音声の録音は続いています。",
      );
    }
  });
  test("every failure reason has its own message in Japanese", () => {
    const texts = reasons.map((reason) => failed(reason)!);
    expect(new Set(texts).size).toBe(reasons.length);
    for (const text of texts) expect(text).not.toMatch(/[a-z_]/i);
  });
  test("only a failure to start says that nothing was recorded", () => {
    expect(failed("could_not_start")).toContain("何も記録されていません");
    for (const reason of reasons.slice(1)) expect(failed(reason)).toContain("録画一覧");
  });
  test("who may not see the list is not sent there", () => {
    for (const reason of reasons) expect(failed(reason, false)).not.toContain("録画一覧");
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

test.each([
  [-5000, "0秒"],
  [9_999, "9秒"],
  [852_000, "14分12秒"],
  [3_723_000, "1時間2分3秒"],
])("%i ms is described as %s", (ms, text) => expect(describeDuration(ms)).toBe(text));
