// What an administrator does about accounts, and the page where a password link leads.
import type { Page } from "@playwright/test";
import {
  accountOf,
  createRoom,
  emailOf,
  expect,
  fillLogin,
  join,
  nameOf,
  passwordOf,
  test,
  type Letter,
} from "./fixtures";
import { WEB_ORIGIN } from "./ports";

const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const alert = (page: Page) => page.getByRole("alert");
const row = (page: Page, email: string) =>
  page.getByRole("region", { name: "アカウント" }).getByRole("listitem").filter({ hasText: email });
/** What opens the menu of somebody. Two people can have the same name. */
const more = (page: Page, letter: Letter) => button(page, `${nameOf(letter)}さん（${emailOf(letter)}）の操作`);
const chosen = "eleven paper boats on a pond";

async function choose(page: Page, letter: Letter, action: string) {
  await more(page, letter).click();
  await page.getByRole("menuitem", { name: action, exact: true }).click();
}

async function setPassword(page: Page, password: string) {
  await page.getByLabel("新しいパスワード", { exact: true }).fill(password);
  await button(page, "設定してログイン").click();
}

test("only administrators find the page for accounts, and it is for nobody else", async ({ person }) => {
  const [admin, other] = [await person("A"), await person("B")];
  await other.goto("/accounts");
  await expect(heading(other, "このページは表示できません")).toBeFocused();
  await expect(other.getByText("このアカウントでは開けないページです。")).toBeVisible();
  await other.getByRole("link", { name: "ホームに戻る" }).click();
  await button(other, `アカウント：${nameOf("B")}`).click();
  await expect(other.getByRole("menuitem")).toHaveText(["設定", "ログアウト"]);
  await admin.goto("/");
  await button(admin, `アカウント：${nameOf("A")}`).click();
  await admin.getByRole("menuitem", { name: "アカウント管理" }).click();
  await expect(heading(admin, "アカウント管理")).toBeFocused();
  await expect(row(admin, emailOf("A"))).toContainText("管理者");
});

test("somebody without a password sets one with a link from the server, once, and is in", async ({ person, mock }) => {
  const admin = await person("A");
  const account = mock.accounts.add("new@example.com", "新しい人");
  const link = new URL(`/password#${mock.accounts.passwordLink(account)}`, WEB_ORIGIN).href;
  await admin.goto("/accounts");
  await expect(row(admin, "new@example.com")).toContainText("パスワード未設定");

  const page = await person();
  await page.goto(link);
  await expect(heading(page, "パスワードの設定")).toBeFocused();
  await expect(page.getByText("新しい人さん（new@example.com）")).toBeVisible();
  // Whoever sees the address bar cannot use it.
  expect(page.url()).toBe(link.replace(/#.*/, ""));
  await page.reload();
  await setPassword(page, "short");
  await expect(alert(page)).toHaveText("パスワードは15文字以上にしてください。");
  await setPassword(page, "aaaaaaaaaaaaaaaa");
  await expect(alert(page)).toContainText("このパスワードは推測されやすいため使えません。");
  await setPassword(page, chosen);
  await expect(heading(page, "ホーム")).toBeVisible();
  await expect(button(page, "アカウント：新しい人")).toBeVisible();

  // It works once, and is not kept anywhere on the way back.
  await page.goBack();
  await expect(heading(page, "パスワードの設定")).toHaveCount(0);
  const another = await person();
  await another.goto(link);
  await expect(heading(another, "このリンクは使えません")).toBeFocused();
  await expect(alert(another)).toHaveText(
    "使用済みか、期限が切れています。このリンクをくれた人に、新しいリンクを頼んでください。",
  );
  await admin.reload();
  await expect(row(admin, "new@example.com")).toBeVisible();
  await expect(row(admin, "new@example.com")).not.toContainText("パスワード未設定");
});

test("a second password link ends the first, and is read in the same tab too", async ({ person, mock }) => {
  const tab = await person();
  const links = [1, 2].map(() => `/password#${mock.accounts.passwordLink(accountOf(mock, "B"))}`);
  await tab.goto(links[0]!);
  await expect(heading(tab, "このリンクは使えません")).toBeVisible();
  // Only what is behind the # is another.
  await tab.goto(links[1]!);
  await expect(heading(tab, "パスワードの設定")).toBeVisible();
  await setPassword(tab, chosen);
  await expect(heading(tab, "ホーム")).toBeVisible();
});

test("a password link that is used elsewhere meanwhile, or cannot be checked, is told", async ({ person, mock }) => {
  const page = await person();
  const token = mock.accounts.passwordLink(accountOf(mock, "B"));
  await mock.closeApi();
  try {
    await page.goto(`/password#${token}`);
    await expect(heading(page, "読み込めませんでした")).toBeVisible();
  } finally {
    await mock.listenApi();
  }
  await button(page, "再読み込み").click();
  await expect(heading(page, "パスワードの設定")).toBeVisible();
  mock.accounts.usePasswordLink(token, passwordOf("C"), { label: "", login: null });
  await setPassword(page, chosen);
  await expect(heading(page, "このリンクは使えません")).toBeFocused();
  await page.goto("/password");
  await expect(heading(page, "このリンクは使えません")).toBeVisible();
});

test("a stopped account is out until it goes on, and nobody shuts themselves out", async ({ person, mock }) => {
  const [admin, page] = [await person("A"), await person("B")];
  const link = await createRoom(page, { coHosts: [] });
  await join(page, link, "司会");
  const tab = await page.context().newPage();
  await tab.goto("/");
  await admin.goto("/accounts");
  await expect(more(admin, "B")).toBeVisible();
  await expect(more(admin, "A")).toHaveCount(0);

  await choose(admin, "B", "停止する");
  const question = admin.getByRole("dialog", { name: "アカウントを停止" });
  await expect(question).toContainText(
    "参加者Bさん（b@example.com）はログインできなくなり、参加中のミーティングではゲストになります。今のパスワードは、再開したあとも使えません。ミーティングと録画は残ります。停止しますか？",
  );
  await question.getByRole("button", { name: "やめる" }).press("Enter");
  await expect(question).toHaveCount(0);
  await expect(more(admin, "B")).toBeFocused();
  await expect(row(admin, emailOf("B"))).not.toContainText("停止中");
  await choose(admin, "B", "停止する");
  await question.getByRole("button", { name: "停止する" }).click();
  await expect(question).toHaveCount(0);
  await expect(row(admin, emailOf("B"))).toContainText("停止中");

  await expect(heading(tab, "ログイン")).toBeVisible({ timeout: 15_000 });
  const refused = "メールアドレスかパスワードが違います。";
  await fillLogin(tab, "B");
  await expect(alert(tab)).toHaveText(refused);
  await expect.poll(() => mock.participants(mock.lastRoomId)).toMatchObject([{ name: "司会", role: "guest" }]);
  await expect(button(page, "退出")).toBeVisible();
  await choose(admin, "B", "再開する");
  await expect(row(admin, emailOf("B"))).not.toContainText("停止中");
  // Whoever knew the password from before does not get in with it.
  await expect(row(admin, emailOf("B"))).toContainText("パスワード未設定");
  const answer = tab.waitForResponse("**/api/login");
  await button(tab, "ログイン").click();
  await answer;
  await expect(alert(tab)).toHaveText(refused);
  await tab.goto(`/password#${mock.accounts.passwordLink(accountOf(mock, "B"))}`);
  await setPassword(tab, chosen);
  await expect(tab.getByText("テスト放送")).toBeVisible();
});

test("what does not work in the list is told there", async ({ person, mock }) => {
  const admin = await person("A");
  accountOf(mock, "C").disabled = true;
  await admin.goto("/accounts");
  await expect(row(admin, emailOf("B"))).toBeVisible();
  const question = admin.getByRole("dialog");
  const unreachable = "サーバーに接続できません。";
  await mock.closeApi();
  try {
    await choose(admin, "C", "再開する");
    await expect(alert(admin)).toContainText(unreachable);
    await choose(admin, "B", "停止する");
    await question.getByRole("button", { name: "停止する" }).click();
    await expect(question.getByRole("alert")).toContainText(unreachable);
    await question.getByRole("button", { name: "やめる" }).click();
  } finally {
    await mock.listenApi();
  }
  await choose(admin, "C", "再開する");
  await expect(row(admin, emailOf("C"))).not.toContainText("停止中");
  await expect(alert(admin)).toHaveCount(0);
});

// Who may register

const card = (page: Page, name: string) => page.getByRole("region", { name, exact: true });
const choice = (page: Page, name: string) =>
  card(page, "登録できる人").getByRole("radio", { name, exact: true });
const domains = (page: Page) => page.getByLabel("ドメイン", { exact: true }).and(page.getByRole("textbox"));
const links = (page: Page) => card(page, "登録用リンク");
const linkField = (page: Page) => links(page).getByRole("textbox", { name: "登録用リンク" });
const changed = (page: Page) => page.getByText("登録できる人を変更しました。");
const dialog = (page: Page) => page.getByRole("dialog");
const unreachable = "サーバーに接続できません。";

test("who may register counts as soon as it is chosen, and everybody only after a question", async ({ person, mock }) => {
  const [admin, stranger] = [await person("A"), await person()];
  await admin.goto("/accounts");
  await expect(choice(admin, "リンク")).toBeChecked();
  await expect(card(admin, "登録できる人")).toContainText("リンク：登録用リンクを受け取った人だけが登録できます。");
  await choice(admin, "拒否").check();
  await expect(changed(admin)).toBeVisible();
  await expect(links(admin)).toContainText("登録を受け付けていないため、リンクは使えません。");
  await expect(button(admin, "リンクを作る")).toHaveCount(0);
  await stranger.goto("/register");
  await expect(heading(stranger, "新しい登録は受け付けていません")).toBeVisible();

  const question = admin.getByRole("dialog", { name: "登録できる人" });
  await choice(admin, "だれでも").click();
  await expect(question).toContainText(
    "インターネットから開けるサーバーでは、知らない人も登録できます。だれでも登録できるようにしますか？",
  );
  await question.getByRole("button", { name: "やめる" }).press("Enter");
  await expect(question).toHaveCount(0);
  await expect(choice(admin, "拒否")).toBeChecked();
  expect(mock.registering.who).toBe("nobody");

  await choice(admin, "だれでも").click();
  await mock.closeApi();
  try {
    await question.getByRole("button", { name: "変更する" }).click();
    await expect(question.getByRole("alert")).toContainText(unreachable);
  } finally {
    await mock.listenApi();
  }
  await question.getByRole("button", { name: "変更する" }).click();
  await expect(question).toHaveCount(0);
  await expect(choice(admin, "だれでも")).toBeChecked();
  expect(mock.registering.who).toBe("anybody");
  await stranger.reload();
  await expect(heading(stranger, "アカウントを作る")).toBeVisible();
  await expect(stranger.getByLabel("登録用リンク")).toHaveCount(0);
  await admin.reload();
  await expect(choice(admin, "だれでも")).toBeChecked();
});

test("whoever comes past everybody with the arrow keys and refuses is back at what counts", async ({ person, mock }) => {
  const admin = await person("A");
  await admin.goto("/accounts");
  const question = admin.getByRole("dialog", { name: "登録できる人" });
  await choice(admin, "リンク").focus();
  await admin.keyboard.press("ArrowRight");
  await expect(choice(admin, "ドメイン")).toBeChecked();
  await expect(domains(admin)).toBeVisible();
  // Nobody has typed one yet, so this one does not count.
  await admin.keyboard.press("ArrowRight");
  await expect(question).toBeVisible();
  await admin.keyboard.press("Escape");
  await expect(question).toHaveCount(0);
  await expect(choice(admin, "リンク")).toBeChecked();
  await expect(choice(admin, "リンク")).toBeFocused();
  await expect(domains(admin)).toHaveCount(0);
  await expect(card(admin, "登録できる人")).toContainText("リンク：登録用リンクを受け取った人だけが登録できます。");
  expect(mock.registering.who).toBe("link");

  // The fourth is on the other side.
  await admin.keyboard.press("ArrowLeft");
  await expect(changed(admin)).toBeVisible();
  await expect(choice(admin, "拒否")).toBeChecked();
  expect(mock.registering.who).toBe("nobody");
  await admin.keyboard.press("ArrowLeft");
  await question.getByRole("button", { name: "変更する" }).press("Enter");
  await expect(question).toHaveCount(0);
  await expect(choice(admin, "だれでも")).toBeChecked();
  await expect(choice(admin, "だれでも")).toBeFocused();
  expect(mock.registering.who).toBe("anybody");
});

test("a choice that could not be saved is taken back", async ({ person, mock }) => {
  const admin = await person("A");
  await admin.goto("/accounts");
  await expect(choice(admin, "リンク")).toBeChecked();
  await mock.closeApi();
  try {
    await choice(admin, "拒否").click();
    await expect(alert(admin)).toContainText(unreachable);
    await expect(choice(admin, "リンク")).toBeChecked();
  } finally {
    await mock.listenApi();
  }
  await choice(admin, "拒否").click();
  await expect(changed(admin)).toBeVisible();
  await expect(alert(admin)).toHaveCount(0);
  expect(mock.registering.who).toBe("nobody");
});

test("domains count once there is one, and what is no domain is told at the field", async ({ person, mock }) => {
  const admin = await person("A");
  await admin.goto("/accounts");
  await choice(admin, "ドメイン").check();
  await expect(domains(admin)).toBeVisible();
  // Not yet: nobody could register then.
  await expect(changed(admin)).toHaveCount(0);
  expect(mock.registering.who).toBe("link");
  for (const [typed, text] of [
    ["  ", "ドメインを1つ以上入力してください。"],
    ["example", "ドメインは example.com のように書いてください。"],
    ["someone@example.com", "ドメインは example.com のように書いてください。"],
    [Array.from({ length: 21 }, (_, i) => `d${i}.example.com`).join(" "), "ドメインは20個までです。"],
  ] as const) {
    await domains(admin).fill(typed);
    await domains(admin).press("Enter");
    await expect(alert(admin)).toHaveText(text);
    await expect(domains(admin)).toBeFocused();
    await expect(domains(admin)).toHaveAttribute("aria-invalid", "true");
    await expect(domains(admin)).toHaveValue(typed);
  }
  expect(mock.registering.who).toBe("link");
  // People write commas too.
  for (const typed of [
    "example.com,office.example.com",
    "example.com、office.example.com，",
    " Example.com　office.example.com\texample.com, ",
  ]) {
    mock.registering.domains = [];
    await domains(admin).fill(typed);
    await button(admin, "保存する").click();
    await expect(domains(admin)).toHaveValue("example.com office.example.com");
    await expect(changed(admin)).toBeVisible();
    await expect(alert(admin)).toHaveCount(0);
    expect(mock.registering).toMatchObject({ who: "domains", domains: ["example.com", "office.example.com"] });
  }

  // They are kept while something else is chosen.
  await choice(admin, "リンク").check();
  await expect(domains(admin)).toHaveCount(0);
  await expect.poll(() => mock.registering.who).toBe("link");
  await choice(admin, "ドメイン").check();
  await expect.poll(() => mock.registering.who).toBe("domains");
  await admin.reload();
  await expect(domains(admin)).toHaveValue("example.com office.example.com");
});

test("without mail there are two choices left, and the page says what follows from that", async ({ person, mock }) => {
  Object.assign(mock.registering, { mail: false, who: "anybody" });
  accountOf(mock, "C").disabled = true;
  const admin = await person("A");
  await admin.goto("/accounts");
  const who = card(admin, "登録できる人");
  await expect(who).toContainText(
    "このサーバーはメールを送れないため、「だれでも」は今は働きません。登録には、登録用リンクが要ります。",
  );
  await expect(who).toContainText("このサーバーはメールを送れないため、「リンク」と「拒否」だけを選べます。");
  await expect(choice(admin, "だれでも")).toBeChecked();
  for (const name of ["ドメイン", "だれでも"]) await expect(choice(admin, name)).toBeDisabled();
  const accounts = card(admin, "アカウント");
  await expect(accounts).toContainText("サーバーのコマンド password-link で、本人に渡すリンクを作れます。");
  await expect(accounts).not.toContainText("「メール未確認」の人は");
  await choose(admin, "C", "再開する");
  await expect(
    admin.getByText("再開しました。ログインするには、サーバーのコマンド password-link で作るリンクが要ります。"),
  ).toBeVisible();
  await choice(admin, "リンク").check();
  await expect(changed(admin)).toBeVisible();
  await expect(who).not.toContainText("今は働きません");
  // The links work here too.
  await button(admin, "リンクを作る").click();
  await expect(linkField(admin)).toBeFocused();
});

test("a link for registering is shown once, says how it stands, and is dead once it is taken back", async ({ person, mock }) => {
  const [admin, stranger] = [await person("A"), await person()];
  await admin.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await admin.goto("/accounts");
  const rows = links(admin).getByRole("listitem");
  await expect(links(admin)).toContainText("使えるリンクはありません。");
  await expect(links(admin).getByRole("radio", { name: "1人", exact: true })).toBeChecked();
  await button(admin, "リンクを作る").press("Enter");
  await expect(linkField(admin)).toBeFocused();
  const first = await linkField(admin).inputValue();
  await expect(links(admin)).toContainText("使えるのは1人だけで、期限は7日です。");
  await links(admin).getByRole("button", { name: "コピー" }).click();
  await expect(admin.getByText("リンクをコピーしました")).toBeVisible();
  expect(await admin.evaluate(() => navigator.clipboard.readText())).toBe(first);

  await links(admin).getByRole("radio", { name: "10人", exact: true }).check();
  await button(admin, "リンクを作る").click();
  await expect(linkField(admin)).not.toHaveValue(first);
  await expect(linkField(admin)).toBeFocused();
  const second = await linkField(admin).inputValue();
  await expect(links(admin)).toContainText("10人まで使えて、期限は7日です。");
  // The newest one first.
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText(`末尾が ${second.slice(-4)} のリンク`);
  await expect(rows.first()).toContainText(/0 \/ 10人が登録・期限 (\d+年)?\d+月\d+日/);
  await expect(rows.last()).toContainText(`末尾が ${first.slice(-4)} のリンク`);
  await expect(rows.last()).toContainText("0 / 1人が登録");
  await expect(rows.last()).toContainText(`・${nameOf("A")}`);

  // Nobody can read it off the page later, not even who has made it.
  await admin.reload();
  await expect(rows).toHaveCount(2);
  await expect(linkField(admin)).toHaveCount(0);
  const secrets = [first, second].map((url) => url.split("#")[1]!);
  expect(secrets.filter((secret) => secret.length === 64)).toHaveLength(2);
  const page = await admin.content();
  expect(secrets.filter((secret) => page.includes(secret))).toEqual([]);

  await stranger.goto(second);
  await expect(heading(stranger, "アカウントを作る")).toBeVisible();
  const end = (url: string) => button(admin, `末尾が ${url.slice(-4)} のリンクを取り消す`);
  await end(second).press("Enter");
  await expect(admin.getByText("登録用リンクを取り消しました。")).toBeVisible();
  await expect(rows).toHaveCount(1);
  await expect(end(first)).toBeFocused();
  await stranger.reload();
  await expect(heading(stranger, "この登録用リンクは使えません")).toBeVisible();
  await end(first).press("Enter");
  await expect(rows).toHaveCount(0);
  await expect(links(admin)).toContainText("使えるリンクはありません。");
  await expect(admin.getByRole("heading", { name: "登録用リンク" })).toBeFocused();
  expect(mock.registering.listLinks()).toEqual([]);
});

test("the link that has just been made goes with its row", async ({ person }) => {
  const admin = await person("A");
  await admin.goto("/accounts");
  await button(admin, "リンクを作る").click();
  await expect(linkField(admin)).toBeVisible();
  await links(admin).getByRole("button", { name: /のリンクを取り消す$/ }).click();
  await expect(linkField(admin)).toHaveCount(0);
  await expect(links(admin)).not.toContainText("使えるのは1人だけ");
});

test("there are fifty links at most, also when somebody else makes the last one", async ({ person, mock }) => {
  const make = (count: number) => {
    for (let i = 0; i < count; i++) mock.registering.makeLink(accountOf(mock, "A"), 1);
  };
  make(49);
  const admin = await person("A");
  await admin.goto("/accounts");
  const rows = links(admin).getByRole("listitem");
  await expect(rows).toHaveCount(49);
  make(1);
  const full = links(admin).getByText("登録用リンクは50個までです。使わないものを取り消してください。");
  await expect(full).toHaveCount(0);
  await button(admin, "リンクを作る").press("Enter");
  await expect(full).toBeVisible();
  await expect(rows).toHaveCount(50);
  await expect(button(admin, "リンクを作る")).toHaveCount(0);
  await expect(admin.getByRole("heading", { name: "登録用リンク" })).toBeFocused();
  await rows.first().getByRole("button").click();
  await expect(full).toHaveCount(0);
  await button(admin, "リンクを作る").click();
  await expect(linkField(admin)).toBeVisible();
  await expect(full).toBeVisible();
});

// Administrators

test("only who knows the own password makes somebody an administrator, and what they did ends with it", async ({ person, mock }) => {
  const [admin, other, stranger] = [await person("A"), await person("C"), await person()];
  await admin.goto("/accounts");
  await choose(admin, "C", "管理者にする");
  await expect(admin.getByRole("dialog", { name: "管理者にする" })).toContainText(
    `${nameOf("C")}さん（${emailOf("C")}）は、登録できる人を決めたり、ほかの人のアカウントを停止したりできるようになります。管理者にしますか？`,
  );
  const password = dialog(admin).getByLabel("現在のパスワード", { exact: true });
  const confirm = dialog(admin).getByRole("button", { name: "管理者にする" });
  await expect(password).toBeFocused();
  await confirm.click();
  expect(await password.evaluate((input: HTMLInputElement) => input.validity.valueMissing)).toBe(true);
  await password.fill(passwordOf("C"));
  await confirm.click();
  await expect(dialog(admin).getByRole("alert")).toHaveText("現在のパスワードが違います。");
  await expect(password).toBeFocused();
  expect(accountOf(mock, "C").is_admin).toBe(false);
  await password.fill(passwordOf("A"));
  await password.press("Enter");
  await expect(dialog(admin)).toHaveCount(0);
  await expect(row(admin, emailOf("C"))).toContainText("管理者");
  await expect(more(admin, "C")).toBeFocused();

  await other.goto("/accounts");
  await button(other, "リンクを作る").click();
  const url = await linkField(other).inputValue();
  await stranger.goto(url);
  await expect(heading(stranger, "アカウントを作る")).toBeVisible();
  await admin.reload();
  await expect(links(admin).getByRole("listitem")).toHaveCount(1);
  await choose(admin, "C", "管理者から外す");
  await expect(dialog(admin)).toContainText(
    `${nameOf("C")}さん（${emailOf("C")}）は、このページを開けなくなります。${nameOf("C")}さんが作った登録用リンクも使えなくなります。管理者から外しますか？`,
  );
  await dialog(admin).getByRole("button", { name: "やめる" }).click();
  await expect(row(admin, emailOf("C"))).toContainText("管理者");
  await choose(admin, "C", "管理者から外す");
  await dialog(admin).getByRole("button", { name: "外す" }).click();
  await expect(row(admin, emailOf("C"))).not.toContainText("管理者");
  await expect(links(admin).getByRole("listitem")).toHaveCount(0);
  await stranger.reload();
  await expect(heading(stranger, "この登録用リンクは使えません")).toBeVisible();
  // Their page is still open. It goes with the next thing that they try.
  await choice(other, "拒否").click();
  await expect(heading(other, "このページは表示できません")).toBeVisible();
  expect(mock.registering.who).toBe("link");
  await other.goto("/accounts");
  await expect(heading(other, "このページは表示できません")).toBeVisible();
});

test("the links of an administrator who is stopped end too", async ({ person, mock }) => {
  accountOf(mock, "C").is_admin = true;
  const { url } = mock.registering.makeLink(accountOf(mock, "C"), 10);
  const [admin, stranger] = [await person("A"), await person()];
  await admin.goto("/accounts");
  await expect(links(admin).getByRole("listitem")).toContainText(`・${nameOf("C")}`);
  await choose(admin, "C", "停止する");
  await expect(dialog(admin)).toContainText(
    `${nameOf("C")}さん（${emailOf("C")}）はログインできなくなり、参加中のミーティングではゲストになります。今のパスワードは、再開したあとも使えません。管理者からも外れます。${nameOf("C")}さんが作った登録用リンクも使えなくなります。ミーティングと録画は残ります。停止しますか？`,
  );
  await dialog(admin).getByRole("button", { name: "停止する" }).click();
  await expect(links(admin).getByRole("listitem")).toHaveCount(0);
  await expect(row(admin, emailOf("C"))).not.toContainText("管理者");
  // And it stays so when the account goes on.
  await choose(admin, "C", "再開する");
  await expect(row(admin, emailOf("C"))).not.toContainText("停止中");
  await expect(row(admin, emailOf("C"))).not.toContainText("管理者");
  expect(accountOf(mock, "C")).toMatchObject({ disabled: false, is_admin: false });
  await stranger.goto(url);
  await expect(heading(stranger, "この登録用リンクは使えません")).toBeVisible();
});

test("the list says whose address is not proven, and what somebody needs who goes on", async ({ person, mock }) => {
  Object.assign(accountOf(mock, "C"), { disabled: true });
  Object.assign(accountOf(mock, "D"), { disabled: true, email_proven: false });
  const admin = await person("A");
  await admin.goto("/accounts");
  await expect(row(admin, emailOf("D"))).toContainText("メール未確認");
  await expect(row(admin, emailOf("C"))).not.toContainText("メール未確認");
  await expect(card(admin, "アカウント")).toContainText("自分の名前やメールアドレスは「設定」で変えられます。");
  await expect(card(admin, "アカウント")).toContainText(
    "「メール未確認」の人は、パスワードを忘れても、メールでは再設定できません。本人が「設定」の「確認する」で確認できます。",
  );
  await choose(admin, "C", "再開する");
  await expect(
    admin.getByText("再開しました。本人が「パスワードを忘れた方はこちら」から、新しいパスワードを決められます。"),
  ).toBeVisible();
  await choose(admin, "D", "再開する");
  await expect(
    admin.getByText("再開しました。ログインするには、サーバーのコマンド password-link で作るリンクが要ります。"),
  ).toBeVisible();
});
