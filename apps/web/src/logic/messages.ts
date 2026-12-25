import type { ApiFailure } from "../api";
import type { FailureReason, RecordingAccess, RecordingFile, Role } from "../generated/protocol";
import type { ConnectFailure, EndReason, MediaFailure, MicrophoneProblem } from "../media";
import type { RecordingPhase } from "./recording";

export const roleName: Record<Role, string> = {
  host: "ホスト",
  co_host: "共同ホスト",
  guest: "ゲスト",
};

export const accessName: Record<RecordingAccess, string> = {
  hosts: "ホストと共同ホストのみ",
  everyone: "参加者全員",
};

/** On the mark in the bar of a call, as its tooltip and for screen readers, and above its menu. */
export const recordingMark: Record<RecordingPhase, { text: string; title: string; menu?: string }> = {
  idle: { text: "録画", title: "録画を開始" },
  starting: { text: "録画開始中", title: "録画開始中" },
  audio: { text: "録音中", title: "音声のみを録音中", menu: "音声のみ" },
  preparing: { text: "録音中・映像準備中", title: "録音中・映像準備中" },
  video: { text: "録画中", title: "映像と音声を録画中", menu: "映像と音声" },
  stopping: { text: "録画停止中", title: "録画停止中" },
  failed: { text: "録画失敗", title: "録画失敗", menu: "録画を開始" },
  unknown: { text: "録画状態不明", title: "録画状態不明" },
};

/** `inList` points to the list of recordings, so it is only for those who may see that. */
export const failureMessage: Record<FailureReason, { text: string; inList: string }> = {
  could_not_start: { text: "録画を開始できませんでした。何も記録されていません。", inList: "" },
  audio_incomplete: {
    text: "音声の一部が保存できませんでした。今は録画されていません。",
    inList: "保存できた分は録画一覧から確認できます。",
  },
  interrupted: {
    text: "録画が途中で終了しました。今は録画されていません。",
    inList: "そこまでの音声は録画一覧から確認できます。",
  },
  video_lost: {
    text: "映像の一部または全部が保存できませんでした。音声はすべて保存されています。今は録画されていません。",
    inList: "録画一覧から確認できます。",
  },
};

const unreachable = "サーバーに接続できません。サーバーが起動しているか確認して、もう一度お試しください。";

export function apiMessage(failure: ApiFailure): string {
  if (failure.kind === "unreachable") return unreachable;
  switch (failure.code) {
    case "invalid_request":
      return "入力内容を確認してください。";
    case "unauthorized":
      return "参加の有効期限が切れています。招待リンクから参加し直してください。";
    case "forbidden":
      return "この操作は許可されていません。";
    case "not_found":
      return "見つかりません。リンクが正しいか確認してください。";
    case "conflict":
      return "今はこの操作ができません。少し待ってからもう一度お試しください。";
    case "unavailable":
      return "通話または録画の仕組みが応答していません。少し待ってからもう一度お試しください。";
    case "internal":
      return "サーバーでエラーが起きました。もう一度お試しください。";
  }
}

function fileLabel({ kind }: RecordingFile): string {
  switch (kind.type) {
    case "participant_audio":
      return `${kind.display_name}の音声`;
    case "mixed_audio":
      return "全員の音声（ミックス）";
    case "composite_video":
      return "映像（全員）";
    case "manifest":
      return "録画情報（manifest）";
  }
}

/**
 * What the files of one recording are called. Those that would have the same name are numbered: the parts of a video
 * that was lost and added again, or two people of the same name.
 */
export function fileLabels(files: RecordingFile[]): string[] {
  const labels = files.map(fileLabel);
  return labels.map((label, i) => {
    const same = labels.filter((other) => other === label);
    return same.length > 1 ? `${label}その${labels.slice(0, i + 1).filter((other) => other === label).length}` : label;
  });
}

export const awayTooLong = "長い間接続できませんでした。もう一度参加してください。";

export type MediaDevice = "microphone" | "camera" | "screen" | "speaker";

const deviceName: Record<MediaDevice, string> = {
  microphone: "マイク",
  camera: "カメラ",
  screen: "画面共有",
  speaker: "スピーカー",
};

export function mediaMessage(device: MediaDevice, failure: MediaFailure): string {
  const name = deviceName[device];
  if (device === "screen" && failure === "denied") {
    return "画面共有は開始されませんでした。";
  }
  switch (failure) {
    case "denied":
      return `${name}の使用が許可されていません。アドレスバー付近の権限設定で許可してから、もう一度オンにしてください。`;
    case "not_found":
      return `${name}が見つかりません。機器の接続を確認してください。`;
    case "in_use":
      return `${name}を使えません。ほかのアプリが使用中かもしれません。`;
    case "other":
      return `${name}を使えませんでした。`;
  }
}

/** During a call, in the design's words for the microphone. */
const refused = (name: string) => `${name}が使えません。設定で${name}を許可してください。`;

/** Why the camera of somebody in a call did not go on. */
export const cameraMessage = (failure: MediaFailure) =>
  failure === "denied" ? refused(deviceName.camera) : mediaMessage("camera", failure);

/** What is wrong with the devices of somebody who is about to join, and that joining works without them. */
export function deviceProblems({
  microphone,
  camera,
}: Partial<Record<"microphone" | "camera", MediaFailure | null>>): string[] {
  const listenOnly = "聞くだけで参加できます。";
  if (microphone === "denied" && camera === "denied") return [`マイクとカメラが許可されていません。${listenOnly}`];
  const problems: string[] = [];
  if (microphone === "denied") problems.push(`マイクが許可されていません。${listenOnly}`);
  else if (microphone) problems.push(mediaMessage("microphone", microphone) + listenOnly);
  if (camera) problems.push(mediaMessage("camera", camera));
  return problems;
}

/** Shown for as long as nobody hears somebody whose microphone is meant to be on. */
export const microphoneMessage: Record<MicrophoneProblem, string> = {
  undecided:
    "マイクの使用がまだ許可されていません。ブラウザの確認画面で許可するまで、あなたの声は届きません。",
  denied: refused(deviceName.microphone),
  not_found: "マイクが見つからないため、あなたの声は誰にも届いていません。機器を接続してから、もう一度お試しください。",
  in_use:
    "マイクを使えないため、あなたの声は誰にも届いていません。ほかのアプリが使用中かもしれません。自動でもう一度試します。",
  other: "マイクの音声を送信できていないため、あなたの声は誰にも届いていません。自動でもう一度試します。",
};

export function connectMessage(failure: ConnectFailure): string {
  switch (failure) {
    case "unreachable":
      return "通話サーバーに接続できません。通話サーバーが起動しているか確認してください。";
    case "rejected":
      return "通話サーバーに参加を拒否されました。招待リンクから参加し直してください。";
    case "other":
      return "接続できませんでした。もう一度お試しください。";
  }
}

export function endMessage(reason: EndReason): string {
  switch (reason) {
    case "left":
      return "会議から退出しました";
    case "duplicate":
      return "別の端末で参加しています";
    case "removed":
      return "ホストにより退出しました";
    case "room_closed":
      return "会議が終了しました";
    case "lost":
      return "接続が切れました";
  }
}
