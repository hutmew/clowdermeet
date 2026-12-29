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

/** What "everyone" means. `texts` is what it means where recordings get some, see `Meeting.texts`. */
const accessHints = {
  recordings: "参加した人は、このミーティングのすべての録画を見たり保存したりできます。",
  texts: "発言録と要約があれば、それも読めます。",
};

export const accessHint = (texts: boolean) => accessHints.recordings + (texts ? accessHints.texts : "");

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

/**
 * The two services that make the texts of recordings: for the own meetings in the settings, and for all meetings on the
 * page of the server. They are called as in the README.
 */
export const servicesText = {
  title: "発言録と要約のサービス",
  speech: "音声を文章にするサービス",
  summary: "要約を作るサービス",
  /** What the card is for. */
  own: "ここで両方のサービスを設定すると、自分がホストのミーティングの録画から、発言録と要約を作れます。作るときは、録画した音声や発言の文章がそのサービスへ送られます。料金は、API キーのアカウントにかかります。",
  server:
    "ここで設定したサービスは、このサーバーのすべてのミーティングで使います。それぞれの人は変更できません。設定しないサービスは、それぞれの人が自分の「設定」で決められます。発言録と要約には、両方のサービスが要ります。",
  keys: "API キーはこのサーバーに保存されます。サーバーを運用する人は、読むことができます。",
  none: "設定していません。",
  // What is known of a setting. They stand in one line.
  ending: (ending: string) => `API キーの末尾 ${ending}`,
  resourceName: (name: string) => `リソース ${name}`,
  modelName: (name: string) => `モデル ${name}`,
  hoursPerDay: (hours: string) => `1日${hours}時間まで`,
  tokensPerDay: (tokens: string) => `1日${tokens}トークンまで`,
  /** Nobody can change it here. */
  fixed: "このサーバー全体で設定されているため、変更できません。",
  fixedInEnv:
    "サーバーの .env で設定されているため、ここでは変更できません。変えるには、.env を書き直して、サーバーを起動し直してください。",
  unused: (service: string) => `保存してある ${service} の設定は、今は使われません。`,
  lost: "保存した API キーを開けなくなりました。「変更」で、もう一度入力してください。",
  /** For the own meetings, below the two, as long as only one of them is set. */
  needsBoth: "発言録と要約は、もう一方のサービスも設定すると作れます。",
  otherModel: (service: string) =>
    `モデルの名前が ${service} のもののようです。このままでは、要約を作れないことがあります。`,
  set: "設定する",
  change: "変更",
  test: "試す",
  testing: "試しています…",
  remove: "削除",
  /** The name of a button for those who do not see which of the two it belongs to. */
  buttonOf: (part: string, button: string) => `${part}：${button}`,
  // What came of trying a key.
  works: (service: string) => `${service} でこの API キーを使えます。`,
  refusedSpeech: (service: string) =>
    `${service} が受け付けませんでした。API キーと、キーに許可した操作を確認してください。`,
  refusedSummary: (service: string) => `${service} が受け付けませんでした。API キーとモデルを確認してください。`,
  usedUp: (service: string) => `${service} の残高か利用枠が足りません。`,
  unanswered: (service: string) =>
    `${service} から、確かめられる返事がありませんでした。しばらく待ってから、もう一度お試しください。`,
  unansweredResource: (service: string) =>
    `${service} から、確かめられる返事がありませんでした。リソースの名前を確認するか、しばらく待ってから、もう一度お試しください。`,
  // The dialog.
  service: "サービス",
  resource: "リソースの名前",
  resourceHint: "リソースのアドレス https://名前.cognitiveservices.azure.com の、「名前」のところです。",
  model: "モデル",
  modelHint: "空のときは、このサーバーが選んだモデルを使います。",
  key: "API キー",
  keep: (ending: string) => `空のときは、保存してある末尾 ${ending} のキーを使い続けます。`,
  showKey: "API キーを表示",
  hideKey: "API キーを隠す",
  hours: "1日に送る音声の上限（時間）",
  hoursHint: "1から1000まで。空のときは20時間です。",
  tokens: "1日の要約に使うトークンの上限",
  tokensHint: "100万から10億まで。返事の分は5倍に数えます。空のときは250万です。",
  save: "保存する",
  saved: "サービスを保存しました。",
  // What is wrong in it.
  wrongResource: "リソースの名前を確認してください。アドレスではなく、名前だけを半角で入力します。",
  wrongModel: "モデルの名前を確認してください。半角で、空白を入れずに入力します。",
  wrongKey: "API キーを確認してください。16文字以上で、半角の英数字と記号だけです。",
  wrongHours: "上限は、1から1000までの整数にしてください。",
  wrongTokens: "上限は、1,000,000から1,000,000,000までの整数にしてください。",
  /** Somebody has set it for the whole server while the dialog was open. */
  tooLate: "このサーバー全体で設定されたため、保存できませんでした。",
  // Before a setting is removed.
  removeTitle: "サービスの設定を削除",
  removeConfirm: "削除する",
  removeQuestion: (service: string) =>
    `${service} の API キーと設定を、このサーバーから消します。できている発言録と要約は残ります。削除しますか？`,
  /** What else it means, if it is in use. */
  thenNone: "作りかけの分は止まり、もう一度設定するまで、新しいものは作れません。",
  thenOwn: "これからは、それぞれの人が自分の「設定」で決めたサービスを使います。作りかけの分は、止まることがあります。",
  removed: "サービスの設定を削除しました。",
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

/**
 * What may leave this server when something is recorded, by which of the two services belong to somebody else. For
 * everybody, before they come into a recording and when one begins. `toldSentence` chooses.
 */
export const toldText = {
  both: (speech: string, summary: string) =>
    `録画した音声、発言の文章、参加者の名前、ミーティングの名前は、発言録と要約を作るために、外部のサービス（${speech}、${summary}）へ送られることがあります。`,
  onlySpeech: (speech: string) =>
    `録画した音声、参加者の名前、ミーティングの名前は、発言録を作るために、外部のサービス（${speech}）へ送られることがあります。`,
  onlySummary: (summary: string) =>
    `発言の文章、参加者の名前、ミーティングの名前は、要約を作るために、外部のサービス（${summary}）へ送られることがあります。`,
};

/** What was said in a recording, as text. `summaryText` has the words for its summary. */
export const transcriptText = {
  title: "発言録",
  back: "録画一覧に戻る",
  open: "開く",
  /** For screen readers, as `make`, `saveThis` and the like: the word on the button alone does not say of what. */
  openThis: "発言録を開く",
  save: "保存",
  saveThis: "発言録を保存",
  stop: "やめる",
  cancel: "キャンセル",
  close: "閉じる",
  tryAgain: "もう一度試す",
  more: "その他の操作",
  /** The button in the list. */
  makeIt: "作る",
  /** The title of the dialog too. */
  make: "発言録を作る",
  /** The same dialog for a new one in place of one that is there. */
  makeAgain: "発言録を作り直す",
  /** On its button, and in the question about a new summary. */
  makeAgainIt: "作り直す",

  /** The row in the list of recordings, in short. `rowText` chooses. */
  row: {
    notMade: "まだ作っていません",
    waiting: "順番を待っています",
    working: (percent: number) => `作っています… ${percent}%`,
    lines: (count: number) => `${count}件の発言`,
    linesAndSummary: (count: number) => `要約と${count}件の発言`,
    silent: "話している声が見つかりませんでした",
    /** There is no line at all, and not because nobody has spoken. */
    nothingWritten: "一部を文章にできませんでした",
    failed: "作れませんでした",
    againWaiting: "作り直す順番を待っています",
    againWorking: (percent: number) => `作り直しています… ${percent}%`,
    againFailed: "作り直せませんでした",
    partsWorking: (percent: number) => `抜けている部分を作っています… ${percent}%`,
  },

  /** In place of the lines, and above them. */
  loading: "発言録を読み込んでいます…",
  loadFailed: "発言録を読み込めませんでした。",
  reload: "再読み込み",
  none: "この録画の発言録はまだありません。",
  waiting: "順番を待っています。",
  working: (percent: number) => `発言録を作っています… ${percent}%`,
  /** Below both, and in the dialog. */
  goesOn: "この画面を閉じても、サーバーで続きます。",
  silent: "話している声が見つかりませんでした。",
  /** `holesText` puts them together. */
  holes: (which: string) => `次の部分は文章にできませんでした：${which}`,
  hole: (name: string, from: string, to: string) => `${name} ${from}〜${to}`,
  byAi: "発言録と要約は AI が作ったもので、間違いがあることがあります。大事なところは録画で確認してください。",

  /** A whole new one beside the one that is there. */
  again: {
    waiting: "発言録を作り直す順番を待っています。",
    working: (percent: number) => `発言録を作り直しています… ${percent}%`,
    /** Below both. */
    keeps: "できるまでは今のものが残ります。",
    failed: "発言録を作り直せませんでした。",
    /** Takes away what has failed. */
    keep: "今のものを残す",
  },
  /** Missing parts of the one that is there. */
  parts: {
    waiting: "抜けている部分を作る順番を待っています。",
    working: (percent: number) => `抜けている部分を作っています… ${percent}%`,
    failed: "抜けている部分を作れませんでした。",
  },

  /** The lines, searching in them and correcting them. */
  lines: {
    title: "発言",
    /** With the time as `describeDuration` writes it. */
    playFrom: (time: string) => `${time}から再生`,
    corrected: "修正済み",
    search: "発言を検索",
    found: (count: number) => `${count}件`,
    notFound: "見つかりませんでした。",
    /** Brings a line that was found into view among the others. */
    around: "前後を見る",
    correct: "この発言を直す",
    save: "変更する",
    emptyHint: "空にして変更すると、この発言は消えます。",
    /** Somebody else was quicker, with what it is now. */
    late: (text: string) => `ほかの人が先にこの発言を直しました。今の内容：「${text}」`,
  },
  /** One word for another, wherever it was found. */
  replace: {
    open: "まとめて直す",
    field: "直したあとの言葉",
    hint: "印の付いたところを、すべてこの言葉に置き換えます。",
    confirm: (count: number) => `${count}件を直す`,
    done: (count: number) => `${count}件の発言を直しました。`,
    /** After `done`. */
    notDone: (count: number) => `${count}件は直せませんでした。`,
  },

  /** The dialog before something is sent. */
  ask: {
    about: "それぞれの参加者の音声から、話した内容を文章にします。",
    /** `speechUse` chooses. */
    sends: (speech: string) =>
      `話している部分の音声と、参加者の名前、ミーティングの名前、下の欄に書いた名前や用語を、${speech}へ送ります。`,
    staysHere: "このサーバーの中で文章にします。",
    untold:
      "この録画を始めたとき、音声を外部のサービスへ送ることが、参加者全員の画面には出ていませんでした。先に本人たちに確認してください。",
    /** Only for a new one in place of one that is there. */
    replaces: "今の発言録と要約は、新しいものができると、直したところも含めて消えます。",
    terms: "名前や用語（任意）",
    termsHint:
      "番組名、人の名前、専門用語など、聞き間違えられやすい言葉を、1行に1つ書いてください。参加者の名前とミーティングの名前は、書かなくても使われます。",
    summaryToo: "要約も作る",
    /** Somebody else has pressed the same button. */
    others: "ほかの人が先に始めました。",
    /** The dialog has the names of the services of today by then. */
    otherServices: "送り先のサービスが変わりました。内容をもう一度確かめてください。",
  },
  /** What is wrong with the terms. `termsProblem` chooses. */
  terms: {
    tooMany: "名前や用語は80個までです。",
    tooLong: "1つの言葉は50文字までです。",
    tooManyWords: "1つの行に書ける単語は5つまでです。長いものは、行を分けてください。",
    wrongSign: "名前や用語には < > { } [ ] \\ を使えません。",
  },

  /** Before a first one that is being made is stopped, and before a new one is. */
  stopFirst: {
    question: "発言録を作るのをやめますか？",
    text: "ここまでに作った分は消えます。",
    confirm: "作るのをやめる",
  },
  stopAgain: {
    question: "発言録を作り直すのをやめますか？",
    /** After `stopFirst.text`. */
    text: "今の発言録はそのまま残ります。",
    confirm: "作り直すのをやめる",
  },
  delete: {
    open: "発言録と要約を削除",
    question: "発言録と要約を削除しますか？",
    text: "直した内容も消え、元に戻せません。録画は残ります。",
    /** Not on a server that makes none. */
    canMakeAgain: "発言録は、あとからもう一度作れます。",
    confirm: "削除する",
    done: "発言録を削除しました。",
  },
};

/** The summary of a transcript. */
export const summaryText = {
  title: "要約",
  /** With the time as `dateAndTime` writes it. */
  made: (when: string) => `${when}に作成`,
  topics: "話したこと",
  mentions: "話に出てきたもの",
  decisions: "決定事項",
  actions: "次のアクション",
  outdated: "この要約は、今の発言録より前のものです。",
  working: "要約を作っています…",
  none: "要約はまだありません。",
  make: "要約を作る",
  /** Below the button, below the tick in the dialog of the transcript, and in the question. `summaryUse` chooses. */
  sends: (summary: string) =>
    `発言の文章と、参加者の名前、ミーティングの名前、名前や用語を、${summary}へ送ります。`,
  staysHere: "このサーバーの中で作ります。",
  untold:
    "この録画を始めたとき、発言の文章を外部のサービスへ送ることが、参加者全員の画面には出ていませんでした。先に本人たちに確認してください。",
  failed: "要約を作れませんでした。",
  makeAgain: "要約を作り直す",
  again: {
    question: "要約を作り直しますか？",
    /** After `sends`. */
    replaces: "今の要約は、新しいものができると消えます。",
  },
  delete: {
    open: "要約を削除",
    question: "要約を削除しますか？",
    text: "元に戻せません。発言録は残ります。",
  },
};

/** Why a transcript or a summary was not made. `reasonText` chooses, and `wayOn` has the button. */
export const textFailureMessage = {
  service_refused: (service: string) =>
    `${service}が、このサーバーの設定を受け付けませんでした。サーバーの管理者に連絡してください。`,
  service_limit: (service: string) =>
    `${service}の残高か利用枠が足りません。サーバーの管理者に連絡してください。`,
  /** With a key of the host. No administrator can do anything about that one. */
  host_refused: (service: string) =>
    `${service}が、ホストの保存した API キーを受け付けませんでした。ホストが「設定」で確認してください。`,
  host_limit: (service: string) =>
    `${service}の残高か利用枠が足りません。API キーを保存したホストが、${service}で確認してください。`,
  service_unavailable: (service: string) =>
    `${service}を利用できませんでした。しばらく待ってから、もう一度お試しください。`,
  service_changed: "このサーバーが使うサービスが変わったため、続きを作れません。新しく作ることはできます。",
  host_changed: "ホストが使うサービスが変わったため、続きを作れません。新しく作ることはできます。",
  no_speech_service: "このミーティングでは、今は発言録を作れません。",
  no_summary_service: "このミーティングでは、今は要約を作れません。",
  daily_limit: (when: string) =>
    `このサーバーで1日に作れる量に達しました。${when}を過ぎてから、もう一度お試しください。`,
  daily_limit_over: "このサーバーで1日に作れる量に達したため、途中で止まりました。もう一度お試しください。",
  files_missing: "この録画の音声ファイルが見つかりません。",
  too_long: "発言録が長すぎるため、要約を作れません。",
  declined: (service: string) => `${service}が、この内容の要約を断りました。`,
  internal: "サーバーで問題が起きました。もう一度お試しください。",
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
    case "key_of_another":
      return "この API キーは、ほかのサービスのもののようです。サービスとキーを確認してください。";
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
    case "secret_unreadable":
      return "サーバーにある、API キーを守るためのファイルを読めないため、保存できません。サーバーを運用する人に連絡してください。";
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
