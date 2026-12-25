import { expect, test } from "vitest";
import type { RecordingFile, RecordingFileKind } from "../generated/protocol";
import { deviceProblems, fileLabels } from "./messages";

test("devices that work are not talked about", () => {
  expect(deviceProblems({})).toEqual([]);
  expect(deviceProblems({ microphone: null, camera: null })).toEqual([]);
});

test("refused devices are one message, and joining works without them", () => {
  expect(deviceProblems({ microphone: "denied", camera: "denied" })).toEqual([
    "マイクとカメラが許可されていません。聞くだけで参加できます。",
  ]);
  expect(deviceProblems({ microphone: "denied" })).toEqual(["マイクが許可されていません。聞くだけで参加できます。"]);
});

test("whatever else is wrong is said for each device", () => {
  const problems = deviceProblems({ microphone: "not_found", camera: "denied" });
  expect(problems).toHaveLength(2);
  expect(problems[0]).toMatch(/^マイクが見つかりません。.*聞くだけで参加できます。$/);
  expect(problems[1]).toMatch(/^カメラの使用が許可されていません。/);
  expect(deviceProblems({ camera: "in_use" })).toHaveLength(1);
});

test("files are only numbered if they would have the same name", () => {
  const voice = (display_name: string): RecordingFileKind => ({
    type: "participant_audio",
    participant_id: display_name,
    display_name,
  });
  const video: RecordingFileKind = { type: "composite_video" };
  const labels = (...kinds: RecordingFileKind[]) =>
    fileLabels(kinds.map((kind, i): RecordingFile => ({ name: `${i}`, size_bytes: 1, kind })));

  expect(labels(video, { type: "mixed_audio" }, voice("司会"), { type: "manifest" })).toEqual([
    "映像（全員）", "全員の音声（ミックス）", "司会の音声", "録画情報（manifest）",
  ]);
  expect(labels(video, video, voice("相方"), voice("司会"), voice("相方"))).toEqual([
    "映像（全員）その1", "映像（全員）その2", "相方の音声その1", "司会の音声", "相方の音声その2",
  ]);
});
