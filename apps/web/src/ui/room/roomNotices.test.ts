import { describe, expect, test } from "vitest";
import type { RecordingState } from "../../generated/protocol";
import { toldSentence } from "../../logic/transcript";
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
const recorded: Extract<RecordingState, { status: "recording" }> = {
  status: "recording",
  mode: "audio",
  started_at: 1000,
  video_started_at: null,
  video_lost: false,
};
const told = {
  text: toldSentence({ speech: { name: "ElevenLabs", outside: true }, summary: null }),
  closed: null,
  onClose: nothing,
};
const failed = (reason: "could_not_start" | "video_lost", mayList = true) => {
  const recording: RecordingState = { status: "failed", reason };
  return labels({ recording, mayList });
};

describe("notices in the room", () => {
  test("none while everything is well", () => expect(roomNotices(quiet)).toEqual([]));

  test("all of them, the connection first and where the audio may go last", () => {
    const all = roomNotices({
      ...quiet,
      call: { status: { kind: "reconnecting" }, audioBlocked: true, micProblem: "denied" },
      cameraProblem: "denied",
      recording: { ...recorded, video_lost: true },
      requests: { count: 2, onOpen: nothing, onClose: nothing },
      problem: "だめでした。",
      told,
    });
    expect(all.map(({ id }) => id)).toEqual([
      "connection", "audio", "microphone", "camera", "recording-problem", "requests", "problem", "told",
    ]);
  });

  test("everybody hears where the audio may go for as long as it is recorded, until they have closed it", () => {
    const states: RecordingState[] = [{ status: "starting" }, recorded, { status: "stopping" }];
    for (const recording of states) {
      for (const mayList of [true, false]) {
        const [notice, ...others] = roomNotices({ ...quiet, recording, mayList, told });
        expect(notice).toMatchObject({ id: "told", calm: true, addition: "told" });
        expect(notice!.text).toBe(
          "録画した音声、参加者の名前、ミーティングの名前は、発言録を作るために、外部のサービス（ElevenLabs）へ送られることがあります。",
        );
        expect(notice!.problem).toBeUndefined();
        expect(notice!.actions!.map(({ label }) => label)).toEqual(["閉じる"]);
        expect(others).toEqual([]);
      }
      expect(roomNotices({ ...quiet, recording, told: { ...told, closed: told.text } })).toEqual([]);
      // Another service than the one that they have closed.
      const another = { ...told, closed: toldSentence({ speech: { name: "Microsoft Azure", outside: true }, summary: null }) };
      expect(roomNotices({ ...quiet, recording, told: another })).toHaveLength(1);
      // Nothing leaves this server.
      expect(roomNotices({ ...quiet, recording, told: { ...told, text: null } })).toEqual([]);
    }
    const others: RecordingState[] = [{ status: "idle" }, { status: "failed", reason: "could_not_start" }];
    for (const recording of [...others, null]) {
      expect(roomNotices({ ...quiet, recording, told }).map(({ id }) => id)).not.toContain("told");
    }
  });

  test("somebody who asks to come in is told about without a name, and does not interrupt", () => {
    const requests = { count: 3, onOpen: nothing, onClose: nothing };
    const [notice] = roomNotices({ ...quiet, requests });
    expect(notice).toMatchObject({ text: "参加のリクエストが3件あります。", calm: true });
    expect(notice!.problem).toBeUndefined();
    expect(labels({ requests })).toEqual(["確認する", "閉じる"]);
    expect(roomNotices({ ...quiet, requests: { ...requests, count: 0 } })).toEqual([]);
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
