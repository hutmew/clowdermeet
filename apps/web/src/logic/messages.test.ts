import { expect, test } from "vitest";
import type { RecordingFile, RecordingFileKind } from "../generated/protocol";
import {
  addressMessage,
  addressText,
  apiMessage,
  deviceProblems,
  fileLabels,
  tooOften,
  tooOftenNoMail,
} from "./messages";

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

test("a refused address is spoken of as an address, and of mails only where there are some", () => {
  const refused = { kind: "api", code: "invalid_request" } as const;
  expect(addressMessage(refused, true)).toBe(addressText.wrong);
  const late = { kind: "api", code: "too_often", waitSeconds: 3000 } as const;
  expect(addressMessage(late, true)).toBe(tooOften.hour);
  expect(addressMessage(late, false)).toBe(tooOftenNoMail.hour);
  expect(apiMessage(late)).toBe(tooOften.hour);
  const closed = { kind: "api", code: "registering_closed" } as const;
  for (const failure of [closed, { kind: "unreachable" } as const]) {
    expect(addressMessage(failure, false)).toBe(apiMessage(failure));
  }
});

test("without mail the host reads which address nobody has", () => {
  const unknown = { kind: "api", code: "address_unknown", email: "new@example.com" } as const;
  expect(apiMessage(unknown)).toBe(
    "new@example.com のアカウントはまだありません。このサーバーでは、登録した人だけを招待できます。",
  );
});
