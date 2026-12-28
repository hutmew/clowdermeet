import type { ApiFailure } from "../api";
import type {
  FailureReason,
  GuestEntry,
  RecordingAccess,
  RecordingFile,
  Role,
  WhoMayRegister,
} from "../generated/protocol";
import type { ConnectFailure, EndReason, MediaFailure, MicrophoneProblem } from "../media";
import { waitOf, type Wait } from "./proof";
import type { RecordingPhase } from "./recording";

// The sentences that the screens say, and the words that several of them share. A word that stands at one place only,
// such as the label of a button, can be written there. The desktop app says the same, and its tests look for them here:
// one sentence for each name.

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
  /** The way to `forgotText`, below the login form and wherever the present password is asked for. */
  forgotten: "パスワードを忘れた方はこちら",
  /** In place of the way to `registerText`, on a server that takes nobody. */
  closed: "このサーバーでは、新しい登録を受け付けていません。",
  duringCall: "通話はつながったままです。",
  /** Somebody has logged in during a call, or before it, and stays a guest. */
  notInvited: (name: string) =>
    `${name}さんは、このミーティングに招待されていません。ホストに招待してもらってください。`,
  /** On the pages for registering and for a forgotten password, for whoever is logged in while they open them. */
  willBeReplaced: (name: string) =>
    `${name}さんでログイン中です。最後まで進むと、この端末のログインは新しいものに替わります。`,
};

/** What is wrong with an address that somebody has typed. */
export const addressText = {
  wrong: "メールアドレスが正しくありません。入力を見直してください。",
  /** Letters outside ASCII before the @. Only where a mail has to arrive. */
  notReachable: "このメールアドレスには送れません。@ の前が半角の英数字と記号のアドレスを使ってください。",
};

/** Whom to ask for help, from the settings of the server. */
export const contactLine = (contact: string) => `問い合わせ先：${contact}`;

/** The code that proves an address: when registering, for a forgotten password, and for another address. */
export const codeText = {
  /** The button that sends it. */
  send: "確認コードを送る",
  sending: "送っています…",
  title: "確認コードを入力",
  sent: (email: string) =>
    `${email} にメールを送りました。メールにある8桁の確認コードを入力してください。`,
  field: "確認コード",
  next: "次へ",
  checking: "確認しています…",
  notThere:
    "数分たっても届かないときは、迷惑メールのフォルダーを見るか、「もう一度送る」を押してください。",
  sendAgain: "もう一度送る",
  otherAddress: "別のメールアドレスにする",
  sentAgain: "もう一度送りました。前の確認コードは使えません。",
  /** Told before it is sent. */
  notEightDigits: "確認コードは8桁の数字です。",
  wrong: "確認コードが違います。何度か送ったときは、最後に届いたメールのコードを入力してください。",
  /** Too many wrong ones. */
  over: "間違いが続いたため、この確認コードは使えなくなりました。「もう一度送る」で新しいコードを受け取ってください。",
  /** At the first step, to which it leads back. */
  tooLate: "時間がたったため、続きから進めません。もう一度、確認コードを送ってください。",
};

/** Making an account. The way there has the words of its title. */
export const registerText = {
  title: "アカウントを作る",
  about: "ミーティングを作る人のためのアカウントです。招待リンクで参加するだけなら要りません。",
  /** What administrators hand out, here as a field and in `linksText` as a heading. */
  link: "登録用リンク",
  linkHint:
    "登録用リンクは、このサーバーの管理者から受け取ってください。ミーティングの招待リンクでは登録できません。",
  emailHint: "このメールアドレスに確認コードを送ります。ログインにも使います。",
  /** On a server that sends no mail. */
  emailHintNoMail:
    "ログインに使います。このサーバーはメールを送れないため、確認はありません。間違いがないか見直してください。",
  /** Pages of their own, in place of the form. */
  closed: {
    title: "新しい登録は受け付けていません",
    text: "このサーバーでは、今はアカウントを作れません。アカウントを持っている人は、ログインしてください。",
  },
  linkUnusable: {
    title: "この登録用リンクは使えません",
    text: "期限が切れたか、使える人数に達したか、取り消されています。送ってくれた人に確認してください。",
  },
  /** The same about one that was pasted, at its field. */
  pastedUnusable:
    "この登録用リンクは使えません。期限が切れたか、使える人数に達したか、取り消されています。送ってくれた人に確認してください。",
  /** Told before it is sent, for instance about the invite of a meeting. */
  notALink: "これは登録用リンクではありません。「/register#」が入ったリンクを貼り付けてください。",
  linkNeeded: "登録には登録用リンクが要ります。受け取ったリンクを貼り付けてください。",
  notAllowed:
    "このメールアドレスでは登録できません。登録用リンクを受け取っているときは、そのリンクを貼り付けてください。",
  /** The last step. */
  nameTitle: "名前とパスワードを決める",
  finish: "登録してログイン",
  finishing: "登録しています…",
  taken: "このメールアドレスのアカウントはもうあります。ログインしてください。",
  /** Used up or taken back since the first step. */
  linkGone: "登録用リンクが途中で使えなくなりました。送ってくれた人に確認してください。",
};

/** A new password for whoever has forgotten theirs. */
export const forgotText = {
  title: "パスワードの再設定",
  about: "登録したメールアドレスを入力してください。確認コードを送ります。",
  /** In place of the form. */
  noMail: {
    title: "ここからは再設定できません",
    text: "このサーバーはメールを送れません。サーバーを動かしている人に、パスワード設定用リンクを頼んでください。",
  },
  /** Unlike `codeText.sent` it does not say that there is a mail: a stranger may be reading it. */
  sent: (email: string) =>
    `${email} のアカウントがあれば、メールを送りました。メールにある8桁の確認コードを入力してください。`,
  passwordTitle: "新しいパスワードを決める",
};

/** Too many mails, by how long it takes until the next one goes out. */
export const tooOften: Record<Wait, string> = {
  minute: "メールの送信が続いたため、今は送れません。1分ほど待ってから、もう一度お試しください。",
  hour: "メールの送信が続いたため、今は送れません。1時間ほど待ってから、もう一度お試しください。",
  day: "メールの送信が続いたため、今は送れません。明日、もう一度お試しください。",
};

/** The same on a server without mail, where nobody has sent anything. */
export const tooOftenNoMail: Record<Wait, string> = {
  minute: "短い間に続いたため、今は受け付けていません。1分ほど待ってから、もう一度お試しください。",
  hour: "短い間に続いたため、今は受け付けていません。1時間ほど待ってから、もう一度お試しください。",
  day: "短い間に続いたため、今は受け付けていません。明日、もう一度お試しください。",
};

export const passwordText = {
  current: "現在のパスワード",
  /** The button after a password link or a proven address. */
  set: "設定してログイン",
  setting: "設定しています…",
  hint: "15文字以上。関係のない言葉をいくつか並べると、覚えやすく、推測されにくくなります。",
  endsOthers: "設定すると、ほかの端末でのログインは終了します。",
  tooShort: "パスワードは15文字以上にしてください。",
  wrongCurrent: "現在のパスワードが違います。",
  changed: "パスワードを変更しました。ほかの端末はすべてログアウトしました。",
  /** Where a new password was sent and the server has too much to do. */
  busy: "サーバーが混み合っています。1分ほど待ってから、もう一度お試しください。",
  linkUnusable: {
    title: "このリンクは使えません",
    text: "使用済みか、期限が切れています。このリンクをくれた人に、新しいリンクを頼んでください。",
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
    "招待した人は、そのメールアドレスのアカウントでログインすると、許可なしで参加できます。共同ホストは、録画、参加のリクエスト、ゲストの退出も操作できます。",
  peopleLoading: "読み込んでいます…",
  peopleFailed: "前に招待した人を読み込めませんでした。メールアドレスでは追加できます。",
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

/** Inviting people to a meeting by their addresses. `meetingText` has what is said about the whole list. */
export const invitedText = {
  /** Grey in the field, and its name. */
  address: "招待する人のメールアドレス",
  add: "追加",
  withMail:
    "アカウントがまだない人も招待できます。招待のメールは送りません。招待リンクは自分で送ってください。",
  noMail: "登録した人だけを招待できます。招待のメールは送りません。招待リンクは自分で送ってください。",
  choose: "前に招待した人から選ぶ",
  /** Of those to choose from. Whoever has not come yet stands there with the address only. */
  known: (name: string, email: string) => `${name}（${email}）`,
  /** Below the name, when somebody else has the address now. */
  moved: "今は別のメールアドレスを使っています",
  /** In place of the name, if that is not known either. */
  movedAway: "メールアドレスを変更した人",
  /** The last line for a co-host, who sees no addresses. */
  notYetHere: (count: number) => `ほかに、まだ参加していない人が${count}人います。`,
  own: "自分は招待しなくても、ホストとして参加できます。",
  already: "このメールアドレスは、もう招待しています。",
  /** Only on a server without mail. */
  unknown: (email: string) =>
    `${email} のアカウントはまだありません。このサーバーでは、登録した人だけを招待できます。`,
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
  loggedIn: "ログイン中のアカウント（名前は本人が設定）：",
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
  loginDates: (used: string, created: string) => `最終利用 ${used}・ログイン ${created}`,
  endOthers: "この端末のほかは、すべてログアウトします。通話中の端末は、ゲストになります。よろしいですか？",
  loginEnded: "ログアウトさせました。",
};

/** The own address in the settings: another one, and proving the one that is there. */
export const emailText = {
  change: "変更",
  /** Beside an address that no mail has reached yet, and below it. */
  unproven: "未確認",
  unprovenHint: "まだ確認されていません。確認するまで、パスワードを忘れたときにメールで再設定できません。",
  confirm: "確認する",
  /** The dialog for another one. `codeText` has what is not here. */
  title: "メールアドレスを変更",
  field: "新しいメールアドレス",
  noMailHint:
    "このサーバーはメールを送れないため、確認はありません。間違えると、このアカウントにログインできなくなることがあります。",
  save: "変更する",
  sent: (email: string) =>
    `${email} にメールを送りました。メールにある8桁の確認コードを入力してください。変更するまでは、今のメールアドレスのままです。`,
  changed: "メールアドレスを変更しました。",
  taken: "このメールアドレスは使えません。別のメールアドレスにしてください。",
  /** The same dialog for the address that is there. It says `codeText.sent`. */
  confirmTitle: "メールアドレスを確認",
  confirmed: "メールアドレスを確認しました。",
};

export const whoMayRegister: Record<WhoMayRegister, string> = {
  link: "リンク",
  domains: "ドメイン",
  anybody: "だれでも",
  nobody: "拒否",
};

/** What the chosen one means. */
export const whoMayRegisterHint: Record<WhoMayRegister, string> = {
  link: "リンク：登録用リンクを受け取った人だけが登録できます。",
  domains:
    "ドメイン：下のドメインのメールアドレスで登録できます。見るのは登録のときだけです。ほかの人には、登録用リンクが要ります。",
  anybody: "だれでも：このサーバーを開ける人なら、だれでも登録できます。",
  nobody: "拒否：だれも登録できません。登録用リンクも使えません。今あるアカウントは、そのまま使えます。",
};

/** The card in which administrators say who may register. */
export const registeringText = {
  title: "登録できる人",
  anybody:
    "インターネットから開けるサーバーでは、知らない人も登録できます。だれでも登録できるようにしますか？",
  anybodyConfirm: "変更する",
  domainsHint: "example.com のように書きます。いくつかあるときは、空白で区切ってください。",
  noDomain: "ドメインを1つ以上入力してください。",
  notADomain: "ドメインは example.com のように書いてください。",
  tooManyDomains: "ドメインは20個までです。",
  changed: "登録できる人を変更しました。",
  noMail: "このサーバーはメールを送れないため、「リンク」と「拒否」だけを選べます。",
  /** In place of what the chosen one means, if it is from before and does nothing now. */
  withoutEffect: (choice: string) =>
    `このサーバーはメールを送れないため、「${choice}」は今は働きません。登録には、登録用リンクが要ります。`,
};

/** The card with the links for registering. Its heading is `registerText.link`. */
export const linksText = {
  uses: "使える人数",
  people: (count: number) => `${count}人`,
  make: "リンクを作る",
  making: "作っています…",
  /** Below one that was just made, by the number of people. */
  newForOne:
    "登録してほしい人に送ってください。使えるのは1人だけで、期限は7日です。この画面を離れると、もう一度表示することはできません。",
  newForMore: (count: number) =>
    `登録してほしい人に送ってください。${count}人まで使えて、期限は7日です。この画面を離れると、もう一度表示することはできません。`,
  one: (ending: string) => `末尾が ${ending} のリンク`,
  used: (uses: number, most: number, until: string) => `${uses} / ${most}人が登録・期限 ${until}`,
  made: (when: string, name: string) => `作成 ${when}・${name}`,
  end: "取り消す",
  endThis: (ending: string) => `末尾が ${ending} のリンクを取り消す`,
  ended: "登録用リンクを取り消しました。",
  none: "使えるリンクはありません。",
  full: "登録用リンクは50個までです。使わないものを取り消してください。",
  /** In place of everything that makes one. */
  closed: "登録を受け付けていないため、リンクは使えません。",
};

/** The list of all accounts. A name does not tell two of them apart, so the address stands beside it. */
export const accountsText = {
  unproven: "メール未確認",
  actions: (name: string, email: string) => `${name}さん（${email}）の操作`,
  own: "自分の名前やメールアドレスは「設定」で変えられます。",
  makeAdmin: "管理者にする",
  makeAdminQuestion: (name: string, email: string) =>
    `${name}さん（${email}）は、登録できる人を決めたり、ほかの人のアカウントを停止したりできるようになります。管理者にしますか？`,
  removeAdmin: "管理者から外す",
  removeAdminQuestion: (name: string, email: string) =>
    `${name}さん（${email}）は、このページを開けなくなります。${name}さんが作った登録用リンクも使えなくなります。管理者から外しますか？`,
  removeAdminConfirm: "外す",
  stop: (name: string, email: string) =>
    `${name}さん（${email}）はログインできなくなり、参加中のミーティングではゲストになります。今のパスワードは、再開したあとも使えません。ミーティングと録画は残ります。停止しますか？`,
  stopAdmin: (name: string, email: string) =>
    `${name}さん（${email}）はログインできなくなり、参加中のミーティングではゲストになります。今のパスワードは、再開したあとも使えません。管理者からも外れます。${name}さんが作った登録用リンクも使えなくなります。ミーティングと録画は残ります。停止しますか？`,
  /** For a proven address on a server that sends mail. */
  resumed: "再開しました。本人が「パスワードを忘れた方はこちら」から、新しいパスワードを決められます。",
  resumedNeedsLink:
    "再開しました。ログインするには、サーバーのコマンド password-link で作るリンクが要ります。",
  unprovenHint:
    "「メール未確認」の人は、パスワードを忘れても、メールでは再設定できません。本人が「設定」の「確認する」で確認できます。",
  noMail:
    "このサーバーはメールを送れないため、パスワードを忘れた人は、自分では再設定できません。サーバーのコマンド password-link で、本人に渡すリンクを作れます。",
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
      return "ログインの試行が続いたため、今は受け付けていません。1分ほど待ってからお試しください。続くときは、サーバーの管理者に連絡してください。";
    case "code_wrong":
      return codeText.wrong;
    case "code_over":
      return codeText.over;
    case "registering_closed":
      return loginText.closed;
    case "link_needed":
      return registerText.linkNeeded;
    case "address_not_allowed":
      return registerText.notAllowed;
    case "address_taken":
      return registerText.taken;
    case "address_unknown":
      return invitedText.unknown(failure.email ?? "");
    case "too_often":
      return tooOften[waitOf(failure.waitSeconds)];
    case "mail_unavailable":
      return "サーバーが今メールを送れません。しばらく待ってから、もう一度お試しください。続くときは、サーバーの管理者に連絡してください。";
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

/**
 * Why the server has not taken an address: for registering, for a forgotten password, as the own new one, or for the
 * list of a meeting. `mail` is whether this server sends mail.
 */
export function addressMessage(failure: ApiFailure, mail: boolean): string {
  if (failure.kind === "unreachable") return apiMessage(failure);
  if (failure.code === "invalid_request") return addressText.wrong;
  if (failure.code === "too_often" && !mail) return tooOftenNoMail[waitOf(failure.waitSeconds)];
  return apiMessage(failure);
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
