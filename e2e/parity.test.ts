// Whatever people can do in the web client they can do in the desktop app. Here somebody does it, from the first login to
// a recording that is played, saved and written down the next day, and the others, who use the web client, see and hear
// what comes of it. scripts/e2e.sh parity
//
// The quick test has what is not here: the app is taken out, logs in during a call, and gets and loses the mark of a
// co-host. These are left to the tests of the windows in apps/desktop/tests/ui:
// - to hide a notice, and to try a microphone or a camera again, for which a device has to fail,
// - to fill the screen, which would be seen,
// - the pages after a call that ended because of a second login with the same place, or because the meeting was closed.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import type {
  Account,
  AccountList,
  LoginList,
  Meeting,
  MeetingList,
  RecordingFileKind,
  RecordingList,
  RecordingSummary,
  RegisteringSettings,
  RegistrationLinkList,
  Transcript,
  WhoMayRegister,
} from "../apps/web/src/generated/protocol.ts";
import { round, say, videoIsRight } from "./lib/finished.ts";
import { Line } from "./lib/line.ts";
import { codeIn } from "./lib/mail.ts";
import { allAreTold, allSee, createMeeting, Files, inviteOf, loudest, notices, recordings } from "./lib/meeting.ts";
import { DesktopPerson, desktopHertz, newLogin, resourceName, WebPerson } from "./lib/people.ts";
import { roleNames } from "./lib/reading.ts";
import { helium, opus, sol } from "./lib/services.ts";
import { root, run, sleep, Stack, until } from "./lib/stack.ts";
import { linesIn, linesShown, stateOf, toldOf } from "./lib/transcript.ts";

const stack = new Stack("parity", 18280);
after(() => stack.stop());

const login = newLogin("sanka-a");
/** 参加者A changes it later. */
const firstEmail = login.email;
const loginOfB = newLogin("sanka-b");
const loginOfC = newLogin("sanka-c");
const loginOfD = newLogin("sanka-d");
const loginOfE = newLogin("sanka-e");
const loginOfF = newLogin("sanka-f");

/** 参加者A, who manages the accounts and is the host. */
let app: DesktopPerson;
let line: Line;
/** The browser of the same person, in no call. */
let own: WebPerson;
/** 参加者B, who registers with a link that the app has made. The co-host. */
let coHost: WebPerson;
/** 参加者C, who has registered in the app and is invited. */
let invited: WebPerson;
/** 参加者D. */
let guest: WebPerson;
/** 参加者E, who has no account and uses the app too. */
let guestApp: DesktopPerson;
let guestLine: Line;

/** To a meeting for everybody who has it. */
let openLink: string;
/** The meeting of all that comes after it is made: its id and its link. */
let room: string;
let link: string;
/** The first recording, with everybody in it. */
let recording: RecordingSummary;
/** What has gone to the services for transcripts and summaries when nobody wanted any yet, but keys were tried. */
let onlyTried: string[];
/** All that has gone to them when somebody wanted the last one. */
let allSent: string[];

/** What the server answers to 参加者A, or to somebody else in a browser. */
async function ask<T>(path: string, { page }: WebPerson = own): Promise<T> {
  const answer = await page.request.get(`/api/${path}`);
  assert.equal(answer.status(), 200, path);
  return (await answer.json()) as T;
}

const isLoggedIn = async ({ page }: WebPerson) => (await page.request.get("/api/account")).ok();

async function accountOf(name: string) {
  const { accounts } = await ask<AccountList>("accounts");
  const account = accounts.find(({ display_name }) => display_name === name);
  assert.ok(account, `the account of ${name}`);
  return account;
}

/** What can be done with the account of somebody, from the button in its line. */
async function manage(name: string, what: "make-administrator" | "take-role-away" | "stop" | "resume") {
  await app.press(`more-${(await accountOf(name)).id}`);
  await app.press(what);
}

const meeting = () => ask<Meeting>(`rooms/${room}`);

/** What the list of the invited calls somebody, once the meeting is made. */
async function entryOf({ email }: { email: string }): Promise<string> {
  const entry = (await meeting()).control!.invited.find((one) => one.email === email);
  assert.ok(entry, `${email} is on the list`);
  return entry.id;
}

/** In the meeting, as their dashboard has it. Undefined if it has none. */
const roleOf = async (person: WebPerson) =>
  (await ask<MeetingList>("rooms", person)).meetings.find(({ room_id }) => room_id === room)?.role;

/** In the settings of the meeting during a call, where every change is saved at once. */
async function changeSettings(person: DesktopPerson, change: () => Promise<unknown>) {
  await person.press("more");
  await person.press("more-settings");
  await change();
  await person.press("settings-done");
  await person.waitUntilGone("settings-dialog");
}

const chooseEntry = (person: DesktopPerson, choice: "open" | "ask" | "closed") =>
  changeSettings(person, async () => {
    await person.press(`guest-entry-${choice}`);
    await until("the server to know", async () => (await meeting()).control!.guest_entry === choice);
  });

/** Where the app tells of a page that it would open in the browser. */
async function opens(id: string): Promise<string> {
  const mark = app.mark();
  await app.press(id);
  const [line] = await until("the page to be told", () => {
    const lines = app.lines(/^page: /, mark);
    return lines.length > 0 && lines;
  });
  return line!.replace("page: ", "");
}

/** Goes to the dashboard, wherever the app is outside of a call. */
async function goHome() {
  await app.press("brand");
  await app.waitFor("home-page");
}

/** All accounts, as they are now. */
async function openAccounts() {
  await goHome();
  await app.chooseInAccount("accounts");
  await app.waitFor("account-list");
}

async function logOut() {
  await app.chooseInAccount("logout");
  await app.waitFor("login-page");
}

/** The own settings, as they are now. */
async function openSettings() {
  await app.chooseInAccount("settings");
  await app.waitFor("login-list");
}

const logins = async () => (await ask<LoginList>("account/logins")).logins;

/** So loud another tone looks at most when it begins or ends. */
const silence = 0.02;

/** Waits until somebody in a browser hears this tone, or does not hear it any more. */
async function hears(person: WebPerson, hertz: number, wanted = true) {
  await until(`${person.name} ${wanted ? "to hear" : "not to hear"} ${hertz} Hz`, async () => {
    const loudness = (await person.hears([hertz]))[hertz]!;
    return wanted ? loudness > 0.05 : loudness < silence;
  });
}

/** The name of a file in the recording. */
function file(kind: RecordingFileKind["type"], name?: string): string {
  const found = recording.files.filter(
    (file) => file.kind.type === kind && (!name || ("display_name" in file.kind && file.kind.display_name === name)),
  );
  assert.equal(found.length, 1, `one file: ${kind} ${name ?? ""}`);
  return found[0]!.name;
}

const filesOf = ({ id }: RecordingSummary) => new Files(join(stack.recordings, id));

/** Plays a file of the recording from its beginning, and waits until it is heard or seen to go on. */
async function play(person: DesktopPerson, name: string) {
  await person.press(`play-${recording.id}-${name}`);
  await until("the file to play", async () => (await person.playsAt()).at >= 1);
}

/** The file that the app has saved is the one that the server has. */
async function saves(name: string) {
  const path = await app.save(recording.id, name);
  assert.ok(readFileSync(path).equals(readFileSync(join(stack.recordings, recording.id, name))), `${name} is the same`);
  assert.equal(await app.label(`size-${recording.id}-${name}`), "保存しました");
}

describe("logging in", () => {
  before(async () => {
    // Nobody has set who makes transcripts and summaries. The other tests have other services than this one.
    await stack.start();
    own = await WebPerson.open(stack, "参加者A", { hertz: 600, colour: "red" });
    await own.setPassword(await stack.command("admin-link", login.email), login);
    await own.nameAccount();
    openLink = await createMeeting(own, { title: "だれでも", guestEntry: "許可" });
    line = await Line.lay(stack);
    app = new DesktopPerson(stack, "参加者A", { line });
  }, { timeout: 180_000 });

  it("starts where somebody can log in", async () => {
    await app.waitFor("login-page");
    for (const id of ["email", "パスワード", "log-in", "login-browser", "by-link"]) assert.ok(await app.shows(id), id);
    const source = own.page.getByRole("link", { name: "ソースコード" });
    assert.equal(await opens("source"), await source.getAttribute("href"));
  });

  it("refuses a wrong password, in the words of the web client", async () => {
    await app.logInWith({ ...login, password: loginOfB.password });
    await app.waitForWords("login-problem", "メールアドレスかパスワードが違います。");
    assert.equal(await app.shows("login-page"), true);
  });

  it("logs in with address and password", async () => {
    await app.logInWith(login);
    await app.waitFor("home-page");
    assert.equal(await app.label("account"), "アカウント：参加者A");
  });

  it("quits and starts again: without the Keychain nobody is logged in", async () => {
    await app.quit();
    app = new DesktopPerson(stack, "参加者A", { line });
    await app.waitFor("login-page");
  });

  it("logs out, and the login has ended for the server too", async () => {
    const ofApps = async () => (await logins()).filter(({ kind }) => kind === "app").length;
    const before = await ofApps();
    await app.logInWith(login);
    await app.waitFor("home-page");
    assert.equal(await ofApps(), before + 1);
    await app.chooseInAccount("logout");
    await app.waitFor("login-page");
    await until("the login to have ended", async () => (await ofApps()) === before);
  });

  it("logs in through the browser", async () => {
    await app.logIn(own);
    await app.waitFor("home-page");
    assert.equal(await app.label("account"), "アカウント：参加者A");
    await app.chooseInAccount("logout");
    await app.waitFor("login-page");
  });

  it("says so if a link does not work", async () => {
    await app.press("by-link");
    await app.fill("link", "これはリンクではありません");
    await app.waitForWords("link-problem", "招待リンクが無効です。送信者に確認してください。");
    assert.equal((await app.find("join-by-link"))!.disabled, true);
    const invite = inviteOf(openLink);
    await app.fill("link", openLink.replace(invite, "0".repeat(invite.length)));
    await app.press("join-by-link");
    await app.waitForWords("title", "この招待リンクは使えません");
    // The link may work by now, and then this leads on.
    await app.press("check-again");
    await app.waitForWords("title", "この招待リンクは使えません");
    await app.press("to-login");
    await app.waitFor("login-page");
  });

  it("joins by a link without a login, as a guest", async () => {
    await app.press("by-link");
    await app.fill("link", openLink);
    await app.press("join-by-link");
    await app.fill("name", "参加者A");
    await app.press("join");
    await app.waitFor("leave");
    assert.equal(await app.label("own-role"), roleNames.guest);
    await app.press("leave");
    await app.waitFor("ended-page");
    assert.equal(await app.shows("home"), false, "there is no dashboard without a login");
    await app.press("brand");
    await app.waitFor("login-page");
  });
});

describe("the accounts of others", () => {
  /** With the link that the app has made last. */
  let made = "";

  async function makeLink(): Promise<string> {
    await app.press("make-link");
    const before = made;
    return until("the new link", async () => (made = await app.copy("copy-link")) !== before && made);
  }

  before(async () => {
    await app.logInWith(login);
    await app.waitFor("home-page");
    await openAccounts();
    coHost = await WebPerson.open(stack, "参加者B", { hertz: 1000, colour: "blue" });
  });

  it("changes who may register, and the web client knows it at once", async () => {
    const { page } = coHost;
    const settings = () => ask<RegisteringSettings>("registering");
    const counts = async (who: WhoMayRegister, title: string, fieldsForLinks: number) => {
      await until("the server to know", async () => (await settings()).who === who);
      await page.goto("/register");
      await page.getByRole("heading", { name: title }).waitFor();
      assert.equal(await page.getByLabel("登録用リンク", { exact: true }).count(), fieldsForLinks, who);
    };
    const open = "アカウントを作る";
    await app.press("who-nobody");
    await counts("nobody", "新しい登録は受け付けていません", 0);
    await app.press("who-domains");
    await app.fill("domains", "example.org sales.example.org");
    await app.press("save-domains");
    await counts("domains", open, 0);
    await app.press("who-anybody");
    await app.waitFor("anybody-question");
    assert.equal((await settings()).who, "domains", "nothing changes before the question is answered");
    await app.press("account-confirm");
    await counts("anybody", open, 0);
    await app.press("who-link");
    await counts("link", open, 1);
    assert.deepEqual((await settings()).domains, ["example.org", "sales.example.org"], "they are kept");
  });

  it("makes a link, with which somebody registers in the web client", async () => {
    await coHost.register(await makeLink(), loginOfB);
    const { is_admin, email_proven } = await accountOf("参加者B");
    assert.deepEqual([is_admin, email_proven], [false, true]);
  });

  it("takes a link back, and it does not work any more", async () => {
    await app.press("uses-10");
    const link = await makeLink();
    const { links } = await ask<RegistrationLinkList>("registration-links");
    const { id } = links.find(({ max_uses }) => max_uses === 10)!;
    await app.press(`end-link-${id}`);
    await app.waitUntilGone(`link-${id}`);
    await coHost.page.goto(link);
    await coHost.page.getByRole("heading", { name: "この登録用リンクは使えません" }).waitFor();
  });

  it("makes somebody an administrator with the own password, and takes the role away again", async () => {
    const mayManage = async () => (await coHost.page.request.get("/api/accounts")).ok();
    await openAccounts();
    await manage("参加者B", "make-administrator");
    await app.fill("現在のパスワード", loginOfB.password);
    await app.press("account-confirm");
    await app.waitForWords("dialog-problem", "現在のパスワードが違います。");
    assert.equal(await mayManage(), false);
    await app.fill("現在のパスワード", login.password);
    await app.press("account-confirm");
    await app.waitUntilGone("make-administrator-question");
    assert.equal(await mayManage(), true);
    await manage("参加者B", "take-role-away");
    await app.press("account-confirm");
    await app.waitUntilGone("take-role-away-question");
    assert.equal(await mayManage(), false);
  });

  it("stops an account, and its owner is a guest at once", async () => {
    await coHost.join(await createMeeting(own, { title: "停止", invited: [loginOfB.email] }));
    assert.deepEqual(await coHost.people(), { 参加者B: roleNames.invited });
    await manage("参加者B", "stop");
    await app.press("account-confirm");
    await until("the account to be stopped", async () => (await accountOf("参加者B")).disabled);
    await until("its owner to be a guest", async () => (await coHost.people()).参加者B === roleNames.guest, 5);
    assert.equal(await isLoggedIn(coHost), false);
    await coHost.leave();
  });

  it("lets them in again, with another password, for which they have a mail", async () => {
    await manage("参加者B", "resume");
    await app.waitForWords(
      "toast",
      "再開しました。本人が「パスワードを忘れた方はこちら」から、新しいパスワードを決められます。",
    );
    const answer = await coHost.page.request.post("/api/login", { data: loginOfB, headers: { origin: stack.origin } });
    assert.equal((await answer.json()).code, "login_failed", "the old one stays without effect");
    Object.assign(loginOfB, { password: newLogin("sanka-b").password });
    await coHost.resetPassword(loginOfB);
    assert.equal(await isLoggedIn(coHost), true);
  });
});

describe("the own account", () => {
  before(async () => {
    await openSettings();
  });

  it("changes the name, which the web client shows", async () => {
    for (const name of ["参加者F", "参加者A"]) {
      await app.fill("own-name", name);
      await app.press("save-name");
      await app.waitForWords("toast", "名前を変更しました。");
      await app.waitForWords("account", `アカウント：${name}`);
      await own.page.goto("/");
      await own.page.getByRole("button", { name: `アカウント：${name}` }).waitFor();
      await app.waitUntilGone("toast");
    }
  });

  it("proves the address with the code from a mail", async () => {
    assert.equal((await ask<Account>("account")).email_proven, false);
    await app.waitForWords("own-email", `${login.email} 未確認`);
    await app.prove(login.email, "prove-email");
    await app.waitForWords("toast", "メールアドレスを確認しました。");
    await app.waitForWords("own-email", login.email);
    assert.equal((await ask<Account>("account")).email_proven, true);
  });

  it("changes the address with the password and a code, and a mail to the old one says so", async () => {
    const { email } = newLogin("sanka-a.new");
    const mailsToTheOldOne = stack.mail.to(login.email).length;
    await app.press("change-email");
    await app.fill("new-email", email);
    // The page below has a field for the present password too.
    await app.key("tab");
    await app.type(login.password);
    await app.prove(email, "email-send");
    await app.waitForWords("toast", "メールアドレスを変更しました。");
    await app.waitForWords("own-email", email);
    const { subject } = await stack.mail.wait(login.email, mailsToTheOldOne + 1);
    assert.match(subject, /メールアドレスが変更されました$/);
    assert.deepEqual(await ask<Account>("account").then(({ email, email_proven }) => [email, email_proven]), [email, true]);
    Object.assign(login, { email });
  });

  it("changes the password: the browser is logged out, and the app stays", async () => {
    const { password } = newLogin("sanka-a");
    await app.fill("現在のパスワード", login.password);
    await app.fill("新しいパスワード", password);
    await app.press("change-password");
    await app.waitForWords("password-changed", "パスワードを変更しました。ほかの端末はすべてログアウトしました。");
    assert.equal(await isLoggedIn(own), false);
    Object.assign(login, { password });
    await own.logIn(login);
  });

  it("lists the logins, with a mark at its own", async () => {
    await goHome();
    await openSettings();
    const [here, there, ...more] = (await logins()).toSorted((a, b) => a.kind.localeCompare(b.kind));
    assert.deepEqual([here!.kind, there!.kind, more.length], ["app", "browser", 0]);
    for (const { id, label } of [here!, there!]) assert.ok((await app.label(`entry-${id}`))!.startsWith(label), label);
    assert.deepEqual([await app.shows(`end-${here!.id}`), await app.shows(`end-${there!.id}`)], [false, true]);
    await until("the mark to be seen", async () => (await app.text(`entry-${here!.id}`)).join(" ").includes("この端末"));
  });

  it("ends one of them", async () => {
    const there = (await logins()).find(({ current }) => current)!;
    await app.press(`end-${there.id}`);
    await app.waitUntilGone(`entry-${there.id}`);
    assert.equal(await isLoggedIn(own), false);
    await own.logIn(login);
  });

  it("ends all others after a question", async () => {
    const answer = await fetch(`${stack.api}/api/login`, {
      method: "POST",
      headers: { origin: stack.origin, "content-type": "application/json" },
      body: JSON.stringify(login),
    });
    const cookie = answer.headers.getSetCookie().map((cookie) => cookie.split(";")[0]).join("; ");
    const isThere = async () => (await fetch(`${stack.api}/api/account`, { headers: { cookie } })).ok;
    assert.equal(await isThere(), true);
    await goHome();
    await openSettings();
    await app.press("end-others");
    assert.equal(await isThere(), true, "nothing ends before the question is answered");
    await app.press("end-others-confirm");
    await app.waitUntilGone("end-others");
    assert.deepEqual([await isThere(), await isLoggedIn(own)], [false, false]);
    await own.logIn(login);
    await goHome();
  });
});

describe("the services for transcripts and summaries", () => {
  const { services } = stack;
  type Page = "/server" | "/settings";
  const none = "設定していません。";
  const ending = "API キーの末尾 ests";

  async function open(page: Page) {
    await goHome();
    if (page === "/settings") return openSettings();
    await app.chooseInAccount("server");
    await app.waitFor("speech-service");
  }

  /** Both clients say this about the two of them, on the page for all or in the own settings. */
  async function bothShow(page: Page, speech: string, summary: string) {
    await own.page.goto(page);
    await open(page);
    assert.deepEqual([await own.serviceSet("speech"), await own.serviceSet("summary")], [speech, summary]);
    assert.deepEqual([await app.label("speech-service"), await app.label("summary-service")], [speech, summary]);
  }

  /** The app says that both keys work. */
  async function triesBoth(speech: string, summary: string) {
    for (const [kind, service] of [["speech", speech], ["summary", summary]] as const) {
      await app.press(`${kind}-try`);
      await app.waitForWords(`${kind}-said`, `${service} でこの API キーを使えます。`);
    }
  }

  it("are set for everybody in the app with the own password, and the web client shows them", async () => {
    await bothShow("/server", none, none);
    await app.startSettingService("elevenlabs", loginOfB);
    await app.waitForWords("dialog-problem", "現在のパスワードが違います。");
    await app.fill("現在のパスワード", login.password, "service-dialog");
    await app.press("service-save", "service-dialog");
    await app.waitUntilGone("service-dialog");
    await app.setService("anthropic", login);
    await triesBoth("ElevenLabs", "Anthropic");
    await bothShow(
      "/server",
      `ElevenLabs ${ending}・1日20時間まで`,
      `Anthropic ${ending}・モデル ${opus}・1日2,500,000トークンまで`,
    );
  });

  it("cannot be replaced by anybody's own ones then, and both clients say so", async () => {
    await bothShow("/settings", "ElevenLabs", "Anthropic");
    const isFixed = "このサーバー全体で設定されているため、変更できません。";
    await coHost.page.goto("/settings");
    for (const kind of ["speech", "summary"] as const) {
      assert.equal(await app.label(`${kind}-fixed`), isFixed);
      assert.equal(await app.shows(`${kind}-change`), false);
      const text = await coHost.allOfService(kind);
      assert.ok(text.endsWith(isFixed), text);
    }
    // The page for all is not for everybody.
    await coHost.page.goto("/server");
    await coHost.page.getByRole("heading", { name: "このページは表示できません" }).waitFor();
  });

  it("are taken away, one in each client, and the web client sets own ones, which the app shows", async () => {
    await own.page.goto("/server");
    await own.removeService("speech", login);
    await open("/server");
    await app.removeService("summary", login);
    await bothShow("/server", none, none);
    await own.setService("/settings", "elevenlabs", login, loginOfB);
    await own.setService("/settings", "openai", login);
    // Only this one: the app tries the four others, and an account may try five a minute.
    assert.equal(await own.tryKey("summary"), "OpenAI でこの API キーを使えます。");
    await bothShow("/settings", `ElevenLabs ${ending}`, `OpenAI ${ending}・モデル ${sol}`);
  });

  it("are set in the app for the own meetings, and nobody else has them", async () => {
    for (const kind of ["speech", "summary"] as const) await app.removeService(kind, login);
    await bothShow("/settings", none, none);
    await app.setService("azure", login);
    await app.setService("google", login);
    await triesBoth("Microsoft Azure", "Google");
    await bothShow(
      "/settings",
      `Microsoft Azure ${ending}・リソース ${resourceName}`,
      `Google ${ending}・モデル ${helium}`,
    );
    await coHost.page.goto("/settings");
    assert.deepEqual([await coHost.serviceSet("speech"), await coHost.serviceSet("summary")], [none, none]);
    assert.deepEqual(services.complaints, []);
    onlyTried = services.sent;
    assert.deepEqual(onlyTried, [
      "elevenlabs: trying",
      "anthropic: counting",
      "openai: counting",
      "azure: trying",
      "google: counting",
    ]);
    await goHome();
  });
});

describe("whoever has no login yet, or no password any more", () => {
  it("registers with a link, and only the code of the last mail counts", async () => {
    const link = await own.makeRegistrationLink();
    await logOut();
    await app.startRegistering(link, loginOfC.email);
    const first = codeIn(await stack.mail.wait(loginOfC.email, 1));
    assert.equal((await app.waitFor("code-again")).disabled, true, "the mail may still be on its way");
    await until("a minute to be over", async () => !(await app.find("code-again"))!.disabled, 70);
    await app.press("code-again");
    await app.waitForWords("code-sent-again", "もう一度送りました。前の確認コードは使えません。");
    const second = codeIn(await stack.mail.wait(loginOfC.email, 2));
    // Once in a hundred million times they are the same.
    if (first !== second) {
      await app.fill("code", first);
      await app.press("code-next");
      await app.waitForWords(
        "code-problem",
        "確認コードが違います。何度か送ったときは、最後に届いたメールのコードを入力してください。",
      );
    }
    await app.fill("code", second);
    await app.press("code-next");
    await app.finishRegistering("参加者C", loginOfC);
    await app.waitFor("home-page");
    assert.equal(await app.label("account"), "アカウント：参加者C");
    invited = await WebPerson.open(stack, "参加者C", { hertz: 1200, colour: "green" });
    await invited.logIn(loginOfC);
  });

  it("was invited before it registered, and the meeting is there at once", async () => {
    await createMeeting(own, { title: "招待が先", invited: [loginOfF.email] });
    const link = await own.makeRegistrationLink();
    await logOut();
    await app.startRegistering(link, loginOfF.email);
    await app.fill("code", codeIn(await stack.mail.wait(loginOfF.email, 1)));
    await app.press("code-next");
    await app.finishRegistering("参加者F", loginOfF);
    await app.waitFor("home-page");
    const [invitation, ...others] = (await ask<MeetingList>("rooms")).meetings.filter(({ title }) => title === "招待が先");
    assert.equal(others.length, 0);
    const line = await app.label(`meeting-${invitation!.room_id}`);
    assert.ok(line?.startsWith(`招待が先　ホスト：参加者A・${roleNames.invited}・`), line ?? "not in the list");
  });

  it("gets another password with a code, and the browser is logged out", async () => {
    await logOut();
    Object.assign(login, { password: newLogin("sanka-a").password });
    await app.resetPassword(login);
    await app.waitFor("home-page");
    assert.equal(await app.label("account"), "アカウント：参加者A");
    assert.equal(await isLoggedIn(own), false);
    await own.logIn(login);
  });
});

describe("the dashboard and a meeting", () => {
  it("makes a meeting with a co-host and somebody who is invited", async () => {
    await app.press("new-meeting");
    await app.waitFor("meeting-title");
    await app.type("機能の確認");
    // One of them was invited before, to the meeting that the browser has made.
    await app.press("add-person");
    await app.press(`add-${loginOfB.email}`);
    await app.waitFor(`invited-${loginOfB.email}`);
    await app.press(`co-host-${loginOfB.email}`);
    await app.fill("invite-email", loginOfC.email);
    await app.press("invite-add");
    await app.waitFor(`invited-${loginOfC.email}`);
    await app.press("create");
    await app.waitFor("meeting-page");
    const [newest] = (await ask<MeetingList>("rooms")).meetings;
    assert.equal(newest!.title, "機能の確認");
    [room, link] = [newest!.room_id, newest!.url];
    assert.deepEqual([newest!.role, await roleOf(coHost), await roleOf(invited)], ["host", "co_host", "invited"]);
  });

  it("copies the link, on the page of the meeting and on the dashboard", async () => {
    assert.equal(await app.copy("copy-link"), link);
    await goHome();
    assert.equal(await app.copy(`copy-${room}`), link);
  });

  it("changes who comes in without an invitation", async () => {
    await app.press(`settings-${room}`);
    await app.waitForWords("title", "機能の確認");
    guest = await WebPerson.open(stack, "参加者D", { hertz: 820, colour: "red" });
    await guest.page.goto(link);
    for (const [choice, sees] of [
      ["guest-entry-open", guest.page.getByRole("button", { name: "参加する", exact: true })],
      ["guest-entry-closed", guest.page.getByRole("heading", { name: "招待された人だけが参加できます" })],
      ["guest-entry-ask", guest.page.getByRole("button", { name: "参加をリクエスト", exact: true })],
    ] as const) {
      await app.press(choice);
      await sees.waitFor();
    }
  });

  it("takes somebody off the list and puts them on it again", async () => {
    await app.press(`uninvite-${await entryOf(loginOfC)}`);
    await until("the meeting to be gone for them", async () => (await roleOf(invited)) === undefined);
    await app.press("add-person");
    await app.press(`add-${loginOfC.email}`);
    await until("the meeting to be back", async () => (await roleOf(invited)) === "invited");
    const mark = `co-host-${await entryOf(loginOfC)}`;
    await app.press(mark);
    await until("them to be a co-host", async () => (await roleOf(invited)) === "co_host");
    await app.press(mark);
    await until("them to be none any more", async () => (await roleOf(invited)) === "invited");
  });

  it("changes who sees the recordings", async () => {
    for (const access of ["everyone", "hosts"] as const) {
      await app.press(`recording-access-${access}`);
      await until("the server to know", async () => (await meeting()).recording_access === access);
    }
  });

  it("makes a new link after a question, and the old one does not work any more", async () => {
    await app.press("new-link");
    assert.equal((await meeting()).url, link, "nothing ends before the question is answered");
    await app.press("new-link-confirm");
    await app.waitFor("link-replaced");
    const old = link;
    link = (await meeting()).url;
    assert.notEqual(link, old);
    assert.equal(await app.copy("copy-link"), link);
    await guest.page.goto(old);
    await guest.page.getByRole("heading", { name: "この招待リンクは使えません" }).waitFor();
  });

  it("shows more meetings when somebody wants to see them", async () => {
    for (let n = 1; n <= 20; n++) {
      const data = { title: `過去の集まり${n}`, invited: [], guest_entry: "ask", recording_access: "hosts" };
      assert.ok((await own.page.request.post("/api/rooms", { data, headers: { origin: stack.origin } })).ok());
    }
    await goHome();
    await app.waitFor("more-meetings");
    assert.equal(await app.shows(`meeting-${room}`), false);
    await app.press("more-meetings");
    await app.waitFor(`meeting-${room}`);
  });
});

describe("before joining", () => {
  it("shows the own camera", async () => {
    await app.press(`join-${room}`);
    await app.waitForWords("logged-in-as", "参加者Aさんでログイン中");
    await app.press("camera");
    const seen = await until("the clock in the preview", () => app.seesItself());
    assert.equal(seen.colour, "yellow");
    await until("the clock to go on", async () => ((await app.seesItself())?.made ?? 0) > seen.made);
  });

  it("lets somebody choose each of the devices", async () => {
    await app.press("device-settings");
    for (const [kind, name] of [["microphone", "マイク"], ["camera", "カメラ"], ["speaker", "スピーカー"]] as const) {
      await app.press(`device-${kind}`);
      // The first line stands for whatever the system uses.
      await app.press("device-2");
      await app.waitForWords(`device-${kind}`, `${name}：Synthetic ${kind} 2`);
    }
    assert.equal((await until("the other camera", () => app.seesItself())).colour, "yellow");
  });

  it("joins with the microphone off and the camera on", async () => {
    await app.press("microphone");
    await app.waitForWords("microphone", "マイクをオン");
    await app.press("join");
    await app.waitFor("leave");
    assert.deepEqual([await app.shows("unmute"), await app.shows("camera-off")], [true, true]);
    assert.equal(await app.label("own-role"), roleNames.host);
  });
});

describe("the call", () => {
  before(async () => {
    await coHost.join(link);
  });

  it("is heard as soon as the microphone is on, and mutes itself", async () => {
    await until("the co-host to see the app", async () => (await coHost.sees("参加者A")) !== null);
    await hears(coHost, desktopHertz, false);
    await app.press("unmute");
    await hears(coHost, desktopHertz);
    await app.press("mute");
    await hears(coHost, desktopHertz, false);
    await app.press("unmute");
    await hears(coHost, desktopHertz);
  });

  it("is seen, and switches the camera off and on", async () => {
    const isSeen = async () => {
      const seen = await coHost.sees("参加者A");
      return seen?.colour === "yellow" && seen.ageMs < 1000;
    };
    await until("the co-host to see the app", isSeen);
    await app.press("camera-off");
    await until("the co-host to see nothing", async () => (await coHost.sees("参加者A")) === null);
    await app.press("camera-on");
    await until("the co-host to see the app again", isSeen);
  });

  it("hears and sees the others", async () => {
    const mark = app.mark();
    await until("the app to hear the co-host", () => app.heard(mark).参加者B?.includes(coHost.hertz));
    const seen = await until("the app to see the co-host", () => app.sees("参加者B"));
    assert.equal(seen.colour, "blue");
    await until("the picture to go on", async () => ((await app.sees("参加者B"))?.made ?? 0) > seen.made);
  });

  it("changes the devices, from the buttons and in the dialog", async () => {
    for (const kind of ["microphone", "camera"]) {
      await app.press(`choose-${kind}`);
      await app.press("device-1");
      await app.waitForWords("toast", "機器を変更しました");
      await app.waitUntilGone("toast");
    }
    // The dialog has a button in the bar, and in a small window only the line in the menu.
    for (const [number, open] of [[1, ["open-devices"]], [2, ["more", "more-devices"]]] as const) {
      for (const id of open) await app.press(id);
      await app.press("device-speaker");
      await app.press(`device-${number}`);
      await app.waitForWords("device-speaker", `スピーカー：Synthetic speaker ${number}`);
      await app.press("devices-done");
      await app.waitUntilGone("devices-dialog");
    }
    await hears(coHost, desktopHertz);
    await until("the co-host to see the camera", async () => ((await coHost.sees("参加者A"))?.ageMs ?? Infinity) < 1000);
  });

  it("shares its screen, which the web client shows beside the camera", async () => {
    await app.press("share");
    await app.waitFor("stop-sharing");
    const seen = await until("the co-host to see the screen", () => coHost.sees("参加者A", "画面"));
    assert.equal(seen.colour, "yellow");
    say(`the screen of the app is ${seen.ageMs} ms late`);
    await until("the co-host to go on seeing both", async () => {
      const [screen, camera] = [await coHost.sees("参加者A", "画面"), await coHost.sees("参加者A")];
      return screen && camera && screen.ageMs < 2000 && camera.ageMs < 1000 && screen.made > seen.made;
    });
    await app.press("stop-sharing");
    await until("the screen to be gone", async () => (await coHost.sees("参加者A", "画面")) === null);
  });

  it("sees the screen that somebody shares in the web client", async () => {
    await coHost.share();
    const screen = await until("the app to see the screen", () => app.sees("参加者B", "画面"));
    const camera = await until("the app to see the camera", () => app.sees("参加者B"));
    assert.deepEqual([screen.colour, camera.colour], ["blue", "blue"]);
    await until("the screen to go on", async () => ((await app.sees("参加者B", "画面"))?.made ?? 0) > screen.made);
    await coHost.press("共有を停止");
    await until("the screen to be gone", async () => (await app.sees("参加者B", "画面")) === null);
  });

  const sizes = async () => {
    const [other] = (await app.named("参加者Bの映像")).filter(({ path }) => path.at(-1)!.startsWith("camera-"));
    const [us] = (await app.named("参加者A（あなた）の映像")).filter(({ path }) => path.at(-1)!.startsWith("camera-"));
    return { other: other!.bounds.width, us: us!.bounds.width };
  };
  const oneIsLarge = () =>
    until("one of them to be large", async () => {
      const { other, us } = await sizes();
      return Math.max(other, us) > 1.5 * Math.min(other, us);
    });
  const bothAreAlike = () =>
    until("both to be of the same size", async () => {
      const { other, us } = await sizes();
      return Math.abs(other - us) < 2;
    });

  it("shows everybody in a grid, or one of them large", async () => {
    await app.press("more");
    await app.press("more-layout");
    await app.press("choose-stage");
    await oneIsLarge();
    await app.press("grid");
    await bothAreAlike();
    // The button is there for whoever points at the picture.
    const id = (await app.named("参加者Bの映像")).map(({ path }) => path.at(-1)!).find((id) => id.startsWith("camera-"))!;
    await app.pointAt(id);
    await app.press(id.replace("camera-", "pin-"));
    await until("the other one to be large", async () => {
      const { other, us } = await sizes();
      return other > 1.5 * us;
    });
    await app.press("grid");
  });

  it("does the same with the keys 1 and 2, and closes the panel with Escape", async () => {
    await app.key("2");
    await oneIsLarge();
    await app.key("1");
    await bothAreAlike();
    await app.press("people");
    await app.waitFor("panel");
    await app.key("escape");
    await app.waitUntilGone("panel");
    assert.equal(await app.shows("leave"), true);
  });

  it("goes on while somebody looks at the settings in a second window", async () => {
    const [call] = await app.windows();
    await app.press("brand");
    const second = await until("the second window", async () => (await app.windows()).find(({ id }) => id !== call!.id));
    await app.goTo(second);
    await app.waitFor("home-page");
    await app.chooseInAccount("settings");
    await app.waitFor("login-list");
    await hears(coHost, desktopHertz);
    await app.goTo(call!);
    assert.equal(await app.shows("leave"), true);
  });
});

describe("asking to come in", () => {
  before(async () => {
    guestLine = await Line.lay(stack);
    guestApp = new DesktopPerson(stack, "参加者E", { link, colour: "green", line: guestLine });
  });

  it("the app as a guest asks, takes it back, asks again and is let in from the web client", async () => {
    await guestApp.press("ask");
    await until("the co-host to be asked", async () => (await coHost.whoAsks()).join() === "参加者E");
    await guestApp.press("ask-cancel");
    await until("the request to be gone", async () => (await coHost.whoAsks()).length === 0);
    await guestApp.press("ask");
    await coHost.letIn("参加者E");
    await guestApp.waitFor("leave");
    assert.equal(await guestApp.label("own-role"), roleNames.guest);
    await guestApp.press("leave");
    await guestApp.waitForWords("title", "会議から退出しました");
  });

  it("the app as the host lets one of two in and refuses the other", async () => {
    await guestApp.press("join-again");
    await guestApp.press("ask");
    await guest.ask(link);
    await app.waitForWords("requests-notice", "参加のリクエストが2件あります。");
    await app.press("show-requests");
    const { requests } = await ask<{ requests: { id: string; display_name: string }[] }>(`rooms/${room}/requests`);
    const idOf = (name: string) => requests.find(({ display_name }) => display_name === name)!.id;
    await app.press(`refuse-${idOf("参加者E")}`);
    await app.press(`let-in-${idOf("参加者D")}`);
    await guest.isInside();
    await guestApp.waitForWords("entry-state", "参加は許可されませんでした。");
    assert.equal(await guestApp.shows("leave"), false);
  });

  it("the app as the host takes somebody out", async () => {
    if (!(await app.shows("people-list"))) await app.press("people");
    await app.press(`remove-${guest.joined!.participant_id}`);
    await app.press("remove-confirm");
    await guest.page.getByRole("heading", { name: "会議から退出させられました" }).waitFor();
    await until("them to be gone", async () => !("参加者D" in (await app.people())));
  });

  it("the app as a guest finds the door closed, and open again", async () => {
    await chooseEntry(app, "closed");
    await guestApp.waitForWords("title", "招待された人だけが参加できます");
    await chooseEntry(app, "open");
    await guestApp.press("join");
    await guestApp.waitFor("leave");
    await guest.join(link);
    const { host, co_host: coHostName, guest: guestName } = roleNames;
    const everybody = { 参加者A: host, 参加者B: coHostName, 参加者D: guestName, 参加者E: guestName };
    await allSee(everybody, [app, guestApp, coHost, guest]);
  });
});

describe("recording", () => {
  it("starts with sound alone", async () => {
    await allAreTold([app, coHost, guest, guestApp], "");
    await app.press("record");
    await app.press("record-audio");
    await allAreTold([app, coHost, guest, guestApp], notices.audio);
    await sleep(4000);
  });

  it("everybody is told where sound and words may go, until they close it", async () => {
    for (const person of [app, coHost, guest, guestApp]) {
      await until(`${person.name} to be told`, async () => (await person.noticeOfTexts()) === toldOf("Microsoft Azure", "Google"));
    }
    await app.press("close-told");
    await app.waitUntilGone("told-notice");
  });

  it("adds video", async () => {
    await app.press("recording");
    await app.press("record-video");
    await allAreTold([app, coHost, guest, guestApp], notices.video);
    await sleep(14_000);
  });

  it("stops", async () => {
    await app.press("recording");
    await app.press("record-stop");
    await allAreTold([app, coHost, guest, guestApp], "");
  });

  it("has the sound and the picture of the app", async () => {
    [recording] = (await recordings(own, room)) as [RecordingSummary];
    assert.equal(recording.video, "complete");
    const files = filesOf(recording);
    const { sound } = files.only("参加者A");
    assert.ok(loudest(sound, desktopHertz) > 0.1, "its tone");
    for (const hertz of [coHost.hertz, guest.hertz]) assert.ok(loudest(sound, hertz) < 0.01, `and not ${hertz} Hz`);
    await videoIsRight(files, 0, [{ person: app }, { person: coHost }, { person: guest }]);
  });
});

describe("recordings during the call", () => {
  before(async () => {
    // From now on nobody in the call has this tone.
    await guest.leave();
  });

  it("lists them in the panel", async () => {
    await app.press("more");
    await app.press("more-records");
    await app.waitForWords(`video-${recording.id}`, "映像あり");
    for (const { name } of recording.files) assert.ok(await app.shows(`file-${recording.id}-${name}`), name);
  });

  it("plays what somebody has said, and only the app hears it", async () => {
    const mark = app.mark();
    await play(app, file("participant_audio", "参加者D"));
    await until("the app to hear it", () => app.heard(mark).recording?.includes(guest.hertz));
    const loudness = (await coHost.hears([guest.hertz]))[guest.hertz]!;
    assert.ok(loudness < silence, `the co-host hears it: ${loudness}`);
    assert.deepEqual(guestApp.heard().recording, undefined);
  });

  it("is not in a recording that is made meanwhile", async () => {
    await app.press("record");
    await app.press("record-audio");
    await allAreTold([app, coHost], notices.audio);
    const mark = app.mark();
    await app.goToSecond(0);
    if ((await app.label("player-toggle")) === "再生を再開") await app.press("player-toggle");
    await sleep(8000);
    assert.ok(app.heard(mark).recording!.filter((hertz) => hertz === guest.hertz).length >= 4, "it was played");
    await app.press("recording");
    await app.press("record-stop");
    await allAreTold([app, coHost], "");
    const files = filesOf((await recordings(own, room))[1]!);
    assert.ok(loudest(files.mixed, desktopHertz) > 0.05 && loudest(files.mixed, coHost.hertz) > 0.05, "both can be heard");
    for (const [what, sound] of [["mix", files.mixed], ["app", files.only("参加者A").sound]] as const) {
      const found = loudest(sound, guest.hertz);
      say(`${what}: ${guest.hertz} Hz at ${found.toFixed(4)}`);
      assert.ok(found < 0.01, what);
    }
  });

  it("plays the video, in which the clocks go on", async () => {
    const mark = app.mark();
    await play(app, file("composite_video"));
    const colours = async () => Object.fromEntries((await app.seesInPlayer()).map(({ colour, made }) => [colour, made]));
    const first = await until("all three clocks", async () => {
      const seen = await colours();
      return Object.keys(seen).length === 3 && seen;
    });
    assert.deepEqual(Object.keys(first).toSorted(), ["blue", "red", "yellow"]);
    await until("them to go on", async () => (await colours()).yellow! > first.yellow!);
    assert.ok(app.heard(mark).recording!.length > 0, "it has sound");
  });

  it("goes to a place in it, and stays there", async () => {
    const zero = filesOf(recording).manifest.videos[0]!.started_at;
    if ((await app.label("player-toggle")) === "再生を一時停止") await app.press("player-toggle");
    const { end } = await app.playsAt();
    for (const second of [end - 2, 3, Math.floor(end / 2)]) {
      await app.goToSecond(second);
      const { at } = await app.playsAt();
      let late: number[] = [];
      await until(`the pictures of second ${at}`, async () => {
        const seen = await app.seesInPlayer();
        late = seen.map(({ made }) => zero + at * 1000 - made);
        return late.length === 3 && late.every((ms) => Math.abs(ms) < 150);
      }).catch(({ message }) => assert.fail(`${message}, but they are ${late} ms late`));
      say(`at ${at} s the player shows pictures that are ${late.map(Math.round).join(", ")} ms late`);
    }
  });

  it("fills the window with it", async () => {
    const small = (await app.waitFor("player-picture")).bounds.width;
    await app.press("player-full");
    await app.waitFor("leave-full");
    assert.ok((await app.waitFor("player-picture")).bounds.width > 1.5 * small);
    await app.press("leave-full");
    await app.waitFor("player-full");
    assert.equal(await app.shows("leave"), true, "the call goes on");
  });

  it("stops saving it when somebody has seen enough, and nothing is left of it", async () => {
    const id = `${recording.id}-${file("composite_video")}`;
    const size = await app.label(`size-${id}`);
    line.slowDown(50_000);
    await app.press(`save-${id}`);
    await until("it to be on its way", async () => (await app.label(`size-${id}`))!.startsWith("保存しています"));
    // The same button stops it now.
    await app.press(`save-${id}`);
    await app.waitForWords(`size-${id}`, size!);
    line.slowDown(Infinity);
    await sleep(500);
    assert.deepEqual(readdirSync(app.saved), []);
  });

  it("saves it, and what somebody has said", async () => {
    for (const name of [file("composite_video"), file("participant_audio", "参加者B")]) await saves(name);
  });

  it("a guest in the app sees them as long as the host wants it, and what plays stops with that", async () => {
    const mayOpen = async () => {
      await guestApp.press("more");
      const has = await guestApp.shows("more-records");
      await guestApp.key("escape");
      return has;
    };
    assert.equal(await mayOpen(), false);
    await app.press("recording-access-everyone");
    await until("the guest to have the way there", mayOpen);
    await guestApp.press("more");
    await guestApp.press("more-records");
    const mark = guestApp.mark();
    await play(guestApp, file("participant_audio", "参加者D"));
    await until("the guest to hear it", () => guestApp.heard(mark).recording?.includes(guest.hertz));
    await app.press("recording-access-hosts");
    await guestApp.waitUntilGone("player", 5);
    assert.equal(await guestApp.shows(`recording-${recording.id}`), false);
    // Each second is told when it is over.
    await sleep(1200);
    const later = guestApp.mark();
    await sleep(2500);
    assert.equal(guestApp.heard(later).recording, undefined, "nothing of it is heard any more");
    assert.equal(await mayOpen(), false);
    await guestApp.press("leave");
    await guestApp.waitFor("ended-page");
    assert.equal(await guestApp.shows("open-records"), false);
  });
});

describe("the app as somebody who is invited, and then as a co-host", () => {
  /** 参加者F, who has an account and is not invited. */
  let stranger: WebPerson;

  before(async () => {
    stranger = await WebPerson.open(stack, "参加者F", { hertz: 740, colour: "red" });
    await stranger.logIn(loginOfF);
  });

  it("logs in at the closed door, first with an account that has no place there", async () => {
    await chooseEntry(app, "closed");
    await guestApp.press("join-again");
    await guestApp.waitForWords("title", "招待された人だけが参加できます");
    await guestApp.press("login");
    await guestApp.logInWith(loginOfF);
    await guestApp.waitForWords(
      "not-invited",
      "参加者Fさんは、このミーティングに招待されていません。ホストに招待してもらってください。",
    );
    await guestApp.press("login-close");
    await guestApp.waitForWords(
      "page-text",
      "参加者Fさんは、このミーティングに招待されていません。ホストに確認してください。",
    );
    // The button for another account.
    await guestApp.press("login");
    await guestApp.logInWith(loginOfC);
    await guestApp.waitForWords("logged-in-as", "参加者Cさんでログイン中");
    await guestApp.fill("name", "参加者C");
    await guestApp.press("join");
    // It has the same tone as the other one.
    await guestApp.press("mute");
    const { host, co_host: coHostName, invited: invitedName } = roleNames;
    await allSee({ 参加者A: host, 参加者B: coHostName, 参加者C: invitedName }, [app, guestApp, coHost]);
  });

  it("becomes a co-host, and answers everybody who asks at once", async () => {
    const mark = `co-host-${await entryOf(loginOfC)}`;
    await changeSettings(app, () => app.press(mark));
    await guestApp.waitForWords("own-role", roleNames.co_host);
    await chooseEntry(app, "ask");
    const bothAsk = async () => {
      await Promise.all([guest.ask(link), stranger.ask(link)]);
      await guestApp.waitForWords("requests-notice", "参加のリクエストが2件あります。");
      await guestApp.press("show-requests");
    };
    await bothAsk();
    await guestApp.press("refuse-all");
    for (const { page } of [guest, stranger]) await page.getByText("参加は許可されませんでした。").waitFor();
    await guestApp.waitUntilGone("requests-notice");
    await bothAsk();
    await guestApp.press("let-in-all");
    for (const person of [guest, stranger]) await person.isInside();
  });

  it("takes somebody out, and from then on guests have to ask", async () => {
    await chooseEntry(guestApp, "open");
    if (!(await guestApp.shows("people-list"))) await guestApp.press("people");
    await guestApp.press(`remove-${stranger.joined!.participant_id}`);
    assert.equal((await guestApp.waitFor("remove-ask")).checked, true, "both clients suggest it");
    await guestApp.press("remove-confirm");
    await stranger.page.getByRole("heading", { name: "会議から退出させられました" }).waitFor();
    await until("guests to have to ask", async () => (await meeting()).control!.guest_entry === "ask");
    await guest.leave();
    await stranger.page.context().close();
  });
});

describe("after the call", () => {
  it("shows the page after the call, on which a video that is still being made becomes complete by itself", async () => {
    await app.press("record");
    await app.press("record-both");
    await allAreTold([app, coHost], notices.video);
    await sleep(8000);
    await app.press("recording");
    // A video as short as this one is ready before anybody could look.
    const egress = await stack.container("egress");
    await run("docker", ["pause", egress]);
    let video: string;
    try {
      await app.press("record-stop");
      await app.press("leave");
      await app.waitForWords("title", "会議から退出しました");
      const { id } = await until("the recording to be in the list", async () => {
        const { recordings } = await ask<RecordingList>(`rooms/${room}/recordings`);
        return recordings.find(({ video }) => video === "finishing");
      });
      video = `video-${id}`;
      await app.waitForWords(video, "映像を処理中");
    } finally {
      await run("docker", ["unpause", egress]);
    }
    await app.waitForWords(video, "映像あり", 60);
  });

  it("opens the list of recordings, and goes back", async () => {
    await app.press("open-records");
    await app.waitFor("records-page");
    await app.waitFor(`recording-${recording.id}`);
    await app.press("back-to-end");
    await app.waitForWords("title", "会議から退出しました");
  });

  it("joins again", async () => {
    await app.press("join-again");
    await app.press("join");
    await app.waitFor("leave");
    if (await app.shows("camera-on")) await app.showCamera();
    await until("the co-host to see the app", async () => (await coHost.sees("参加者A"))?.colour === "yellow");
  });

  it("makes a new link during the call, and copies it from the panel", async () => {
    await changeSettings(app, async () => {
      await app.press("new-link");
      assert.equal((await meeting()).url, link, "nothing ends before the question is answered");
      await app.press("new-link-confirm");
      await until("the new link", async () => (await meeting()).url !== link);
    });
    link = (await meeting()).url;
    if (!(await app.shows("people-list"))) await app.press("people");
    assert.equal(await app.copy("copy-invite"), link);
  });
});

describe("the network goes for a while", () => {
  it("comes back by itself, with its camera, unless somebody gives up", async () => {
    await app.press("mute");
    await hears(coHost, desktopHertz, false);
    const begin = Date.now();
    for (const cut of [line, guestLine]) cut.cut();
    await until("the app to say so", async () => (await app.connection()) !== "", 60);
    say(`told after ${round((Date.now() - begin) / 1000)} s`);
    await app.waitFor("returning-page", 90);
    say(`the app takes over after ${round((Date.now() - begin) / 1000)} s`);
    await guestApp.press("give-up");
    await guestApp.waitUntilGone("returning-page");
    for (const cut of [line, guestLine]) cut.mend();
    await app.waitFor("leave", 60);
    await app.waitFor("camera-off");
    await app.waitForWords("unmute", "ミュートを解除");
    await until("the co-host to see the app", async () => ((await coHost.sees("参加者A"))?.ageMs ?? Infinity) < 1000);
    await hears(coHost, desktopHertz, false);
    await app.press("unmute");
    await hears(coHost, desktopHertz);
    // The media server usually notices after 20 s that somebody is gone who could not say so, but now and then only after
    // minutes. The app has closed its connection long before.
    await until("the other one to be gone", async () => !("参加者C" in (await coHost.people())), 300);
    assert.equal((await coHost.peopleListed()).length, 2, "once");
    assert.equal(await guestApp.shows("leave"), false, "it stays away");
  });
});

describe("the next day", () => {
  before(async () => {
    await app.press("leave");
    await coHost.leave();
    await stack.nextDay();
  });

  it("says so when it cannot reach the server, and loads the list again", async () => {
    await app.press("home");
    await app.waitFor(`recordings-${room}`);
    line.cut();
    await app.press(`recordings-${room}`);
    await app.waitFor("reload");
    line.mend();
    await app.press("reload");
    await app.waitFor(`recording-${recording.id}`);
  });

  it("plays and saves a recording from the dashboard", async () => {
    await goHome();
    await app.press(`recordings-${room}`);
    await app.waitFor("records-page");
    const mix = file("mixed_audio");
    await play(app, mix);
    await saves(mix);
    await saves(file("manifest"));
  });

  it("plays and saves a video from the page of the meeting", async () => {
    await goHome();
    await app.press(`settings-${room}`);
    await app.waitFor("meeting-page");
    await app.press(`recordings-${room}`);
    await app.waitFor("records-page");
    const video = file("composite_video");
    await play(app, video);
    const seen = await until("the clocks", async () => {
      const seen = await app.seesInPlayer();
      return seen.length === 3 && seen;
    });
    assert.deepEqual(seen.map(({ colour }) => colour).toSorted(), ["blue", "red", "yellow"]);
    await saves(video);
  });
});

describe("what was said in a recording", () => {
  const { services } = stack;
  let state: string;
  /** The same recording, in the list of the co-host. */
  let row: ReturnType<WebPerson["page"]["locator"]>;
  const texts = () => ask<Transcript>(`rooms/${room}/recordings/${recording.id}/transcript`);
  const notMade = "まだ作っていません";

  /** From the list. */
  async function makeTranscript() {
    await app.press(`make-texts-${recording.id}`);
    await app.waitFor("ask-dialog");
    for (const [id, service] of [["ask-about", "Microsoft Azure"], ["ask-lines", "Google"]] as const) {
      assert.ok((await app.label(id))!.endsWith(`、${service}へ送ります。`), id);
    }
    await app.fill("terms", "通し稽古");
    await app.press("ask-confirm");
    await app.waitUntilGone("ask-dialog");
  }

  before(async () => {
    state = `texts-state-${recording.id}`;
    await coHost.page.goto(`/meetings/${room}/recordings`);
    row = coHost.page.getByRole("main").locator("li:has(h3)").last();
  });

  it("is not made before somebody wants it, and the app stops it again", async () => {
    await app.waitForWords(state, notMade);
    assert.deepEqual(services.sent, onlyTried);
    services.misbehave("transcript", ...Array(4).fill("silence"));
    await makeTranscript();
    await until("the sound of all four to be on its way", () => services.of("transcript").length === 4);
    await until("the co-host to see it", async () => /^作っています… 0%$/.test(await stateOf(row)));
    await app.waitForWords(state, "作っています… 0%");
    await app.press(`stop-texts-${recording.id}`);
    await app.press("stop-confirm");
    await app.waitForWords(state, notMade);
    await until("the co-host to see that too", async () => (await stateOf(row)) === notMade);
    // Until these four are answered or cut off the server sends nothing else: they still cost something.
    await services.stop();
    await services.start();
  });

  it("says why it was not made, and tries again", async () => {
    services.misbehave("transcript", { status: 401 });
    await makeTranscript();
    await app.waitForWords(state, "作れませんでした");
    await app.press(`open-texts-${recording.id}`);
    await app.waitForWords(
      "transcript-state",
      "Microsoft Azureが、ホストの保存した API キーを受け付けませんでした。ホストが「設定」で確認してください。",
    );
    await app.press("transcript-retry");
    await app.waitFor("search-lines");
    const { lines, speakers, recording: now } = await texts();
    assert.equal(now.texts.transcript.status, "complete");
    assert.deepEqual(new Set(speakers.map(({ display_name }) => display_name)).size, 4);
    assert.deepEqual(new Set(lines.map(({ participant_id }) => participant_id)).size, 4, "everybody has said something");
    await row.getByRole("button", { name: "発言録を開く" }).click();
    await coHost.page.locator("[data-line]").first().waitFor();
    assert.deepEqual(await linesShown(coHost.page), linesIn(await texts()));
  });

  it("finds a line, plays it and corrects it, and the web client shows that", async () => {
    const { lines } = await texts();
    const { id, text, start_ms } = lines.findLast((line) => line.text.startsWith("one, two"))!;
    await app.fill("search-lines", text);
    await app.waitForWords("lines-found", `${lines.filter((line) => line.text.includes(text)).length}件`);
    assert.ok((await app.label(`line-${id}`))!.endsWith(`　${text}`));
    await app.press(`play-${id}`);
    // It would need longer to get there from the beginning.
    await until("the recording to play from there", async () => Math.abs((await app.playsAt()).at - start_ms / 1000) < 3, 5);
    assert.ok(start_ms > 8000, `${start_ms} ms`);
    await app.press("player-toggle");

    await app.press(`pen-${id}`);
    await app.fill("correction", "ここは直しました。");
    await app.press("correction-save");
    await until("the co-host to see it", async () =>
      (await linesShown(coHost.page)).some(({ text }) => text === "ここは直しました。"),
    );
    assert.deepEqual(await linesShown(coHost.page), linesIn(await texts()));
  });

  it("replaces a word wherever it was said", async () => {
    const count = (await texts()).lines.filter(({ text }) => text.includes("ふたつ")).length;
    assert.ok(count > 0);
    await app.fill("search-lines", "ふたつ");
    await app.press("replace-open");
    await app.fill("replace-word", "二つ");
    await app.press("replace-confirm");
    await until("the server to have it", async () => {
      const { lines } = await texts();
      return !lines.some(({ text }) => text.includes("ふたつ")) && lines.filter(({ text }) => text.includes("二つ")).length === count;
    });
    await until("the co-host to see it", async () => (await linesShown(coHost.page)).some(({ text }) => text.includes("二つ")));
  });

  it("saves it as a text, which is the one of the server", async () => {
    const path = await app.saveWith("save-transcript");
    const offset = -new Date().getTimezoneOffset();
    const answer = await own.page.request.get(`/api/recordings/${recording.id}/transcript.txt?utc_offset=${offset}`);
    assert.equal(answer.status(), 200);
    const text = readFileSync(path, "utf8");
    assert.equal(text, await answer.text());
    assert.ok(text.includes("ここは直しました。"), text);
  });

  it("deletes the summary, stops one that is being made, and makes it again", async () => {
    const isThere = async () => /^4人が\d+行を話しました。$/.test((await app.label("summary-text")) ?? "");
    const none = "要約はまだありません。";
    await until("the summary that came with the lines", isThere);
    await app.press("summary-delete");
    await app.press("delete-confirm");
    await app.waitForWords("summary-state", none);

    services.misbehave("counting", "silence");
    await app.press("summary-make");
    await app.waitForWords("summary-state", "要約を作っています…");
    await app.press("summary-stop");
    await app.waitForWords("summary-state", none);

    await app.press("summary-make");
    await until("the summary", isThere);
    const before = (await texts()).summary!.made_at;
    await app.press("summary-again");
    await app.press("again-confirm");
    await until("another one", async () => ((await texts()).summary?.made_at ?? 0) > before);
    await until("the co-host to see it", async () => /4人が\d+行を話しました。/.test(await coHost.page.locator(".summary").innerText()));
    allSent = services.sent;
    // Of all the services only those of the host have got anything.
    const sent = new Set(allSent.slice(onlyTried.length));
    assert.deepEqual(sent, new Set(["azure: transcript", "google: counting", "google: summary"]));
  });

  it("deletes all of it after a question, and it is gone for everybody", async () => {
    await app.press("transcript-more");
    await app.press("transcript-delete");
    assert.equal((await texts()).lines.length > 0, true, "nothing goes before the question is answered");
    await app.press("delete-confirm");
    await app.waitForWords("toast", "発言録を削除しました。");
    await app.waitForWords(state, notMade);
    const { lines, summary, recording: now } = await texts();
    assert.deepEqual([lines, summary, now.texts.transcript.status], [[], null, "none"]);
    await coHost.page.goto(`/meetings/${room}/recordings`);
    await until("the co-host to see that", async () => (await stateOf(row)) === notMade);
    assert.deepEqual(services.complaints, []);
  });
});

describe("a server that sends no mail, and a host without services for transcripts", () => {
  before(async () => {
    await openSettings();
    for (const kind of ["speech", "summary"] as const) await app.removeService(kind, login);
    await stack.withoutMail();
    await goHome();
  });

  it("says nothing about them: not at a recording, not in a call and not before it", async () => {
    await app.press(`recordings-${room}`);
    await app.waitFor(`recording-${recording.id}`);
    assert.equal(await app.shows(`texts-${recording.id}`), false);
    await coHost.page.goto(`/meetings/${room}/recordings`);
    const main = coHost.page.getByRole("main");
    await main.locator("li:has(h3)").last().waitFor();
    assert.doesNotMatch(await main.innerText(), /発言|要約/);

    await goHome();
    await app.press(`join-${room}`);
    await app.press("join");
    await app.waitFor("leave");
    await coHost.join(link);
    await app.press("record");
    await app.press("record-audio");
    await allAreTold([app, coHost], notices.audio);
    const warning = "この会議は録画中です。参加すると、あなたの音声と映像も記録されます。";
    await own.page.goto(link);
    await until("a warning for who has not joined yet", async () => (await own.warning()) === warning);
    await sleep(1000);
    for (const person of [app, coHost]) assert.equal(await person.noticeOfTexts(), "", person.name);
    await app.press("recording");
    await app.press("record-stop");
    await allAreTold([app, coHost], "");
    await coHost.leave();
    await app.press("leave");
    await app.press("home");
    await app.waitFor("home-page");
  });

  it("needs no code of somebody who registers with a link, in the app and in the web client", async () => {
    const [first, second] = [await own.makeRegistrationLink(), await own.makeRegistrationLink()];
    await logOut();
    await app.startRegistering(first, loginOfE.email);
    await app.finishRegistering("参加者E", loginOfE);
    await app.waitFor("home-page");
    await guest.register(second, loginOfD);
    for (const name of ["参加者D", "参加者E"]) assert.equal((await accountOf(name)).email_proven, false, name);
  });

  it("cannot help whoever has forgotten the password, and both clients say who can", async () => {
    const title = "ここからは再設定できません";
    const text =
      "このサーバーはメールを送れません。サーバーを動かしている人に、パスワード設定用リンクを頼んでください。";
    await logOut();
    await app.press("forgot");
    await app.waitForWords("title", title);
    await app.waitForWords("page-text", text);
    await guest.page.goto("/forgot");
    await guest.page.getByRole("heading", { name: title }).waitFor();
    await guest.page.getByText(text).waitFor();
  });

  it("whoever runs the server makes a link, and the person is back", async () => {
    Object.assign(loginOfE, { password: newLogin("sanka-e").password });
    await guest.setPassword(await stack.command("password-link", loginOfE.email), loginOfE);
    await app.press("to-login");
    await app.logInWith(loginOfE);
    await app.waitFor("home-page");
    assert.equal(await app.label("account"), "アカウント：参加者E");
  });
});

describe("all of it", () => {
  it("has sent everybody the mails that they should have, and no other", () => {
    const [set, proof] = ["【clowdermeet】パスワードが変更されました", "【clowdermeet】メールアドレスの確認コード"];
    const [register, reset] = ["【clowdermeet】登録の確認コード", "【clowdermeet】パスワード再設定の確認コード"];
    assert.deepEqual(stack.mail.subjects(), {
      [firstEmail]: [set, proof, "【clowdermeet】メールアドレスが変更されました"],
      [login.email]: [proof, set, reset, set],
      [loginOfB.email]: [register, reset, set],
      [loginOfC.email]: [register, register],
      [loginOfF.email]: [register],
    });
  });

  it("has sent nothing more to the services for transcripts since the last one that somebody wanted", () => {
    assert.deepEqual(stack.services.sent, allSent);
    assert.deepEqual(stack.services.complaints, []);
  });

  it("has used everything that the server can do for the app", () => {
    const table = readFileSync(join(root, "crates/protocol/src/lib.rs"), "utf8");
    const routes = [...table.matchAll(/^\/\/! \| `([A-Z]+ \/\S+)` \|/gm)].map(([, route]) => route!);
    // With the reason for each.
    const onlyWeb = readFileSync(join(root, "apps/desktop/tests/parity/only-web.txt"), "utf8").split("\n");
    // These are for the media server and for the page that it records.
    const forMedia = ["POST /livekit/webhook", "POST /egress/clock"];
    const forTheApp = routes.filter((route) => !onlyWeb.includes(route) && !forMedia.includes(route));
    say(`${forTheApp.length} of ${routes.length} routes are for the app`);
    assert.ok(forTheApp.length > 30);
    const asked = [...line.asked, ...guestLine.asked];
    const missing = forTheApp.filter((route) => {
      const pattern = new RegExp(`^${route.replace(" ", " /api").replace(/\{\w+\}/g, "[^/]+")}$`);
      return !asked.some((one) => pattern.test(one));
    });
    assert.deepEqual(missing, []);
  });
});
