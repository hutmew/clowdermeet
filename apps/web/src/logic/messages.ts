import type { ApiFailure } from "../api";
import type { FailureReason, RecordingAccess, Role } from "../generated/protocol";
import type { ConnectFailure, EndReason, MediaFailure, MicrophoneProblem } from "../media";

export const roleName: Record<Role, string> = {
  host: "ホスト",
  co_host: "共同ホスト",
  guest: "ゲスト",
};

export const accessName: Record<RecordingAccess, string> = {
  hosts: "ホストと共同ホストのみ",
  everyone: "参加者全員",
};

/** `inList` points to the list of recordings, so it is only for those who may see that. */
export const failureMessage: Record<FailureReason, { text: string; inList: string }> = {
  could_not_start: { text: "録画を開始できませんでした。何も記録されていません。", inList: "" },
  audio_incomplete: {
    text: "音声の一部が保存できませんでした。今は録画されていません。",
    inList: "保存できた分は録画一覧で確認できます。",
  },
  interrupted: {
    text: "録画が途中で終了しました。今は録画されていません。",
    inList: "そこまでの音声は録画一覧で確認できます。",
  },
  video_lost: {
    text: "映像の一部または全部が保存できませんでした。音声はすべて保存されています。今は録画されていません。",
    inList: "録画一覧で確認できます。",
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

/** Shown for as long as nobody hears somebody whose microphone is meant to be on. */
export const microphoneMessage: Record<MicrophoneProblem, string> = {
  undecided:
    "マイクの使用がまだ許可されていません。ブラウザの確認画面で許可するまで、あなたの声は届きません。",
  denied:
    "マイクの使用が許可されていません。今は聞くことだけができます。アドレスバー付近の権限設定で許可してから、もう一度お試しください。",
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
      return "通話に接続できませんでした。もう一度お試しください。";
  }
}

export function endMessage(reason: EndReason): string {
  switch (reason) {
    case "left":
      return "ミーティングから退出しました。";
    case "duplicate":
      return "同じ参加者が別の画面で接続したため、この画面は切断されました。";
    case "removed":
      return "ミーティングから退出させられました。";
    case "room_closed":
      return "ミーティングは終了しました。";
    case "lost":
      return "通話サーバーとの接続が切れ、再接続できませんでした。";
  }
}
