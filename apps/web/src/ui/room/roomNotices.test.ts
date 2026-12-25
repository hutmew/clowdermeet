import { describe, expect, test } from "vitest";
import type { RecordingState } from "../../generated/protocol";
import { roomNotices } from "./roomNotices";

const nothing = () => {};
const quiet: Parameters<typeof roomNotices>[0] = {
  call: { status: { kind: "connected" }, audioBlocked: false, micProblem: null },
  cameraProblem: null,
  connectionClosed: false,
  recording: { status: "idle" },
  mayList: true,
  problem: null,
  onCloseConnection: nothing,
  onStartAudio: nothing,
  onRetryMicrophone: nothing,
  onOnlyListen: nothing,
  onRetryCamera: nothing,
  onCloseCamera: nothing,
  onCloseProblem: nothing,
  onOpenRecords: nothing,
};
const labels = (known: Partial<typeof quiet>) =>
  roomNotices({ ...quiet, ...known })[0]!.actions?.map(({ label }) => label);
const failed = (reason: "could_not_start" | "video_lost", mayList = true) => {
  const recording: RecordingState = { status: "failed", reason };
  return labels({ recording, mayList });
};

describe("notices in the room", () => {
  test("none while everything is well", () => expect(roomNotices(quiet)).toEqual([]));

  test("all of them, the connection first and what the person has just tried last", () => {
    const all = roomNotices({
      ...quiet,
      call: { status: { kind: "reconnecting" }, audioBlocked: true, micProblem: "denied" },
      cameraProblem: "denied",
      recording: null,
      problem: "だめでした。",
    });
    expect(all.map(({ id }) => id)).toEqual([
      "connection", "audio", "microphone", "camera", "recording-problem", "problem",
    ]);
  });

  test("a refused camera is told like a refused microphone", () => {
    const [microphone] = roomNotices({ ...quiet, call: { ...quiet.call, micProblem: "denied" } });
    const [camera] = roomNotices({ ...quiet, cameraProblem: "denied" });
    const shown = (notice = microphone) => [
      notice!.text.replaceAll("カメラ", "マイク"),
      notice!.problem,
      notice!.actions!.map(({ label }) => label),
    ];
    expect(shown(camera)).toEqual(shown(microphone));
    expect(shown(camera)).toEqual(["マイクが使えません。設定でマイクを許可してください。", false, ["閉じる", "もう一度試す"]]);
  });

  test("a bad connection can be closed", () => {
    const call = { ...quiet.call, status: { kind: "reconnecting" as const } };
    expect(labels({ call })).toEqual(["閉じる"]);
    expect(roomNotices({ ...quiet, call, connectionClosed: true })).toEqual([]);
  });

  test("a microphone is offered to be tried again only if the app does not do it by itself", () => {
    const actions = (micProblem: "denied" | "not_found" | "in_use") =>
      labels({ call: { ...quiet.call, micProblem } });
    expect(actions("denied")).toEqual(["閉じる", "もう一度試す"]);
    expect(actions("not_found")).toEqual(["もう一度試す"]);
    expect(actions("in_use")).toEqual([]);
  });

  test("a failed recording leads to the list if there is something in it, and the list may be seen", () => {
    expect(failed("video_lost")).toEqual(["録画一覧"]);
    expect(failed("video_lost", false)).toEqual([]);
    expect(failed("could_not_start")).toEqual([]);
  });
});
