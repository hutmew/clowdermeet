import type { ApiFailure } from "../api";
import type { FailureReason, GuestEntry, RecordingAccess, RecordingFile, Role } from "../generated/protocol";
import type { ConnectFailure, EndReason, MediaFailure, MicrophoneProblem } from "../media";
import type { RecordingPhase } from "./recording";

// The sentences that the screens say, and the words that several of them share. A word that stands at one place only,
// such as the label of a button, is written there. The desktop app says the same, and its tests look for them here.

export const roleName: Record<Role, string> = {
  host: "ホスト",
  co_host: "共同ホスト",
  invited: "招待メンバー",
  guest: "ゲスト",
};

/** For a moment, whenever the own role in a call becomes another one. */
export const roleChanged = (role: Role) => `あなたの役割が「${roleName[role]}」に変わりました。`;

export const guestEntryName: Record<GuestEntry, string> = { open: "許可", ask: "リクエスト", closed: "拒否" };

/** What the chosen one means. */
export const guestEntryHint: Record<GuestEntry, string> = {
  open: "許可：リンクを知っている人は、だれでもすぐに参加できます。",
  ask: "リクエスト：ホストか共同ホストが許可した人だけが参加できます。",
  closed: "拒否：招待した人だけが参加できます。",
};

export const accessName: Record<RecordingAccess, string> = {
  hosts: "ホストと共同ホストのみ",
  everyone: "参加者全員",
};

export const accessHint = "参加した人は、このミーティングのすべての録画を見たり保存したりできます。";

export const loggedInAs = (name: string) => `${name}さんでログイン中`;

/** A page that has nothing to show, or not for this account. */
export const pageText = {
  loading: "読み込んでいます",
  failed: "読み込めませんでした",
  forbidden: { title: "このページは表示できません", text: "このアカウントでは開けないページです。" },
};

export const loginText = {
  notNeeded: "ミーティングに参加するだけなら、ログインは要りません。受け取った招待リンクを開いてください。",
  help: "パスワードを忘れた人と、アカウントがない人は、管理者に連絡してください。",
  duringCall: "通話はつながったままです。",
  /** Somebody has logged in during a call, or before it, and stays a guest. */
  notInvited: (name: string) =>
    `${name}さんは、このミーティングに招待されていません。ホストに招待してもらってください。`,
};

export const passwordText = {
  hint: "15文字以上。関係のない言葉をいくつか並べると、覚えやすく、推測されにくくなります。",
  endsOthers: "設定すると、ほかの端末でのログインは終了します。",
  tooShort: "パスワードは15文字以上にしてください。",
  wrongCurrent: "現在のパスワードが違います。",
  changed: "パスワードを変更しました。ほかの端末はすべてログアウトしました。",
  linkUnusable: {
    title: "このリンクは使えません",
    text: "使用済みか、期限が切れています。管理者に新しいリンクを頼んでください。",
  },
};

export const linkCopied = "リンクをコピーしました";
export const copyByHand = "選択したリンクを手動でコピーしてください。";
export const linkUnusable = "招待リンクが無効です。送信者に確認してください。";

export const homeText = {
  loading: "ミーティングを読み込んでいます…",
  failed: "ミーティングを取得できませんでした。",
  stale: "サーバーに接続できません。表示は最新ではない可能性があります。自動でもう一度試します。",
  none: "まだミーティングはありません。「新しいミーティング」から始めるか、招待リンクで参加してください。",
  joinToAnswer: "参加のリクエストには、参加すると答えられます。",
  inCall: (people: number) => `通話中 ${people}人`,
  requests: (count: number) => `リクエスト ${count}件`,
};

/** Creating a meeting, and its settings afterwards. */
export const meetingText = {
  aboutCreating: "作成すると、すぐに参加できます。招待リンクは全員に同じものを送れます。",
  firstTitle: (name: string) => `${name}さんのミーティング`,
  createFailed: "ミーティングを作成できませんでした。もう一度お試しください。",
  created: "ミーティングを作成しました。招待リンクを送って、参加してください。",
  invitedHint:
    "招待した人は、ログインしていれば許可なしで参加できます。共同ホストは、録画、参加のリクエスト、ゲストの退出も操作できます。",
  nobodyToInvite: "ほかのアカウントはまだありません。管理者がアカウントを作ると、ここで選べます。",
  peopleLoading: "読み込んでいます…",
  peopleFailed: "招待できる人を取得できませんでした。",
  invitedFull: "招待できるのは100人までです。",
  coHostsFull: "共同ホストは10人までです。",
  sameLink: "全員に同じリンクを送ってください。ホストと招待した人は、ログインで見分けます。",
  linkReplaced: (when: string, name: string) =>
    `${when}に${name}さんが招待リンクを作り直しました。前のリンクは使えません。`,
  newLink: {
    question: "招待リンクを作り直しますか？",
    text: "今のリンクは使えなくなります。今参加している人はそのまま続けられます。すでに抜けたゲスト、接続が切れているゲスト、許可を待っている人は、新しいリンクがないと参加できません。招待した人は、一覧からいつでも参加できます。",
  },
  hostOnly: "変更できるのはホストだけです。",
  changeFailed: "変更できませんでした。もう一度お試しください。",
};

/** The page before a call: who may come in, and asking for it. */
export const entryText = {
  logIn: "ホストと招待された人は、ログインしてください。",
  mustAsk: "参加にはホストの許可が必要です。",
  waiting: "参加をリクエストしました。ホストか共同ホストが許可すると、そのまま通話に入ります。このままお待ちください。",
  late: "まだ返事がありません。急ぐときは、招待してくれた人に連絡してください。",
  offline: "サーバーに接続できません。自動でもう一度試します。リクエストは2分ほど残ります。",
  letIn: "参加が許可されました。",
  refused: "参加は許可されませんでした。",
  ended: "リクエストの期限が切れました。もう一度リクエストしてください。",
  full: "参加のリクエストが多いため、今は受け付けられません。少し待ってから、もう一度お試しください。",
  closed: {
    title: "招待された人だけが参加できます",
    text: "ホストが、ゲストの参加を受け付けていません。招待された人は、ログインしてください。",
    stranger: (name: string) =>
      `${name}さんは、このミーティングに招待されていません。ホストに確認してください。`,
  },
  linkUnusable: "リンクが新しくなったか、途中で切れている可能性があります。送ってくれた人に確認してください。",
};

/** Requests to come in, as the host and the co-hosts see them in the call. */
export const requestText = {
  /** Without a name, because that is whatever a stranger has typed. */
  line: (count: number) => `参加のリクエストが${count}件あります。`,
  /** Of the browser's tab, as long as somebody waits. */
  tabTitle: (count: number) => `(${count}) 参加のリクエスト - clowdermeet`,
  typed: "ゲスト（名前は本人が入力）",
  loggedIn: "ログイン中のアカウント：",
  answerFailed: "返事を送れませんでした。もう一度お試しください。",
};

/** Taking somebody out of the call. */
export const removalText = {
  question: (name: string) => `${name}さんを退出させますか？`,
  /** What it means, by guest entry. */
  effect: {
    open: "今はゲストの参加が「許可」のため、同じリンクからまたすぐに参加できます。",
    ask: "もう一度参加するには、ホストか共同ホストの許可が必要です。",
    closed: "同じリンクからは、もう参加できません。",
  } satisfies Record<GuestEntry, string>,
  askFromNowOn: "ゲストの参加を「リクエスト」に変える",
  askFromNowOnHint:
    "次からは、ホストか共同ホストが許可した人だけが参加できます。今参加しているほかの人は、そのまま続けられます。",
  alsoOffTheList: "招待する人からも外れます。ほかの端末で参加している場合は、その端末も退出します。",
  done: (name: string) => `${name}さんを退出させました。`,
  doneAndAsking: (name: string) => `${name}さんを退出させ、ゲストの参加を「リクエスト」に変えました。`,
};

export const settingsText = {
  nameIsSeen: "ほかの人にも表示されます。",
  nameSaved: "名前を変更しました。",
  nameTaken: "この名前はほかの人が使っています。別の名前にしてください。",
  changingEmail: "メールアドレスの変更は、管理者に頼んでください。",
  loginDates: (used: string, created: string) => `最終利用 ${used}・ログイン ${created}`,
  endOthers: "この端末のほかは、すべてログアウトします。通話中の端末は、ゲストになります。よろしいですか？",
  loginEnded: "ログアウトさせました。",
};

export const accountsText = {
  passwordLinkOf: (name: string) => `${name}さんのパスワード設定用リンク`,
  passwordLinkOnce:
    "このリンクを本人だけに送ってください。使えるのは一度だけで、期限は3日です。この画面を離れると、もう一度表示することはできません。",
  stop: (name: string) =>
    `${name}さんはログインできなくなり、参加中のミーティングではゲストになります。ミーティングと録画は残ります。停止しますか？`,
  /** For an account that has a password. */
  newLink: (name: string) =>
    `${name}さんの今のパスワードはすぐに使えなくなり、すべての端末がログアウトします。参加中のミーティングではゲストになります。リンクを発行しますか？`,
  taken: "同じメールアドレスか名前のアカウントがあります。",
};

/** Letting the desktop app in to an account. */
export const appLoginText = {
  question: (name: string) => `この Mac の clowdermeet アプリに、${name}さんとしてログインすることを許可しますか？`,
  warning: "自分でアプリの「ブラウザでログイン」を押していないときは、許可しないでください。",
  noReturn: "アプリに戻らないときは、アプリの「ブラウザでログイン」からやり直してください。",
  refused: "許可しませんでした。このページは閉じてかまいません。",
  broken: "アプリの「ブラウザでログイン」から開き直してください。",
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
    case "weak_password":
      return "このパスワードは推測されやすいため使えません。ほかでは使っていない、長いものにしてください。";
    case "unauthorized":
      return "この会議への参加は終わっています。参加してから24時間が過ぎたか、招待リンクが新しくなったか、ホストか共同ホストが退出させたためです。もう一度参加したいときは、招待してくれた人に確認してください。";
    case "login_required":
      return "ログインしてください。";
    case "login_failed":
      return "メールアドレスかパスワードが違います。";
    case "too_many_attempts":
      return "ログインの試行が続いたため、今は受け付けていません。1分ほど待ってからお試しください。続くときは管理者に連絡してください。";
    case "must_ask":
      return entryText.mustAsk;
    case "entry_closed":
      return "招待された人だけが参加できます。";
    case "waiting_full":
      return entryText.full;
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

/** Below the heading of somebody who was taken out of the call. */
export const removedHint =
  "ホストか共同ホストの操作によるか、参加してから24時間が過ぎたためです。もう一度参加したいときは、招待してくれた人に確認してください。";

export function endMessage(reason: EndReason): string {
  switch (reason) {
    case "left":
      return "会議から退出しました";
    case "duplicate":
      return "別の端末で参加しています";
    case "removed":
      return "会議から退出させられました";
    case "room_closed":
      return "会議が終了しました";
    case "lost":
      return "接続が切れました";
  }
}
