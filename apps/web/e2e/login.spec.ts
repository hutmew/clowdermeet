// Logging in, on the web and for the desktop app. Its pages are in src/ui/login and src/ui/appLogin.
import type { Page } from "@playwright/test";
import type { AppLoginResponse } from "../src/generated/protocol";
import { waitLikeTheApp } from "./app";
import { createRoom, emailOf, expect, fillLogin, nameOf, passwordOf, test } from "./fixtures";
import { API_PORT } from "./ports";

const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const alert = (page: Page) => page.getByRole("alert");
const link = (page: Page, name: string) => page.getByRole("link", { name, exact: true });
const account = (page: Page, name: string) => button(page, `アカウント：${name}`);

async function logOut(page: Page, name: string) {
  await account(page, name).click();
  await page.getByRole("menuitem", { name: "ログアウト" }).click();
}

test("every page that needs a login shows the form at its own address, and itself afterwards", async ({ person, mock }) => {
  await createRoom(await person("A"));
  const page = await person();
  const meeting = `/meetings/${mock.lastRoomId}`;
  const addresses = [
    ["/", "ホーム"],
    ["/new", "ミーティングを作成"],
    [meeting, "テスト放送"],
    [`${meeting}/recordings`, "録画一覧"],
    ["/settings", "設定"],
    ["/accounts", "アカウント管理"],
  ] as const;
  for (const [address, title] of addresses) {
    await page.context().clearCookies();
    await page.goto(address);
    await expect(heading(page, "ログイン")).toBeFocused();
    expect(new URL(page.url()).pathname).toBe(address);
    await fillLogin(page, "A");
    await expect(heading(page, title)).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(address);
    await expect(account(page, nameOf("A"))).toBeVisible();
    await page.reload();
    await expect(heading(page, title)).toBeVisible();
  }
});

test("whoever has only received a link needs no login", async ({ person }) => {
  const page = await person();
  await page.goto("/");
  await expect(page.getByText("ミーティングに参加するだけなら、ログインは要りません。")).toBeVisible();
  await page.getByRole("link", { name: "リンクで参加" }).click();
  await expect(heading(page, "ミーティングに参加")).toBeFocused();
});

test("what is wrong with a login is said, and how long to wait", async ({ person, mock }) => {
  const page = await person();
  await page.goto("/");
  const password = page.getByLabel("パスワード", { exact: true });
  await page.getByLabel("メールアドレス").fill(emailOf("A"));
  for (let i = 0; i < 5; i++) {
    await password.fill(`wrong ${i}`);
    const answer = page.waitForResponse("**/api/login");
    await password.press("Enter");
    await answer;
    await expect(alert(page)).toHaveText("メールアドレスかパスワードが違います。");
  }
  // Nothing has to be typed again, and an address that nobody has gets the same answers.
  await expect(password).toHaveValue("wrong 4");
  await fillLogin(page, "A");
  const wait =
    "ログインの試行が続いたため、今は受け付けていません。1分ほど待ってからお試しください。続くときは、サーバーの管理者に連絡してください。";
  await expect(alert(page)).toHaveText(wait);
  mock.putForward(61_000);
  await button(page, "ログイン").click();
  await expect(heading(page, "ホーム")).toBeVisible();
});

test("a server that is away is told, before the form and at it", async ({ person, mock }) => {
  const page = await person();
  const unreachable =
    "サーバーに接続できません。サーバーが起動しているか確認して、もう一度お試しください。";
  // The proxy in front of the mock answers for it.
  await mock.closeApi();
  try {
    await page.goto("/new");
    await expect(heading(page, "読み込めませんでした")).toBeFocused();
    await expect(alert(page)).toHaveText(unreachable);
    await mock.listenApi();
    await button(page, "再読み込み").click();
    await expect(heading(page, "ログイン")).toBeVisible();
    await mock.closeApi();
    await fillLogin(page, "B");
    await expect(alert(page)).toHaveText(unreachable);
  } finally {
    await mock.listenApi();
  }
  await button(page, "ログイン").click();
  await expect(heading(page, "ミーティングを作成")).toBeVisible();
});

test("the form is filled in with the keyboard, and shows the password if somebody wants to see it", async ({ person }) => {
  const page = await person();
  await page.goto("/settings");
  await expect(heading(page, "ログイン")).toBeFocused();
  const password = page.getByLabel("パスワード", { exact: true });
  await page.keyboard.press("Tab");
  await expect(page.getByLabel("メールアドレス")).toBeFocused();
  await page.keyboard.type(emailOf("C"));
  await page.keyboard.press("Tab");
  await page.keyboard.type(passwordOf("C"));
  await expect(password).toHaveAttribute("type", "password");
  await page.keyboard.press("Tab");
  await expect(button(page, "パスワードを表示")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(password).toHaveAttribute("type", "text");
  await expect(button(page, "パスワードを隠す")).toBeFocused();
  await password.press("Enter");
  await expect(heading(page, "設定")).toBeFocused();
});

test("logging out leads to the form at once, in every tab, and somebody else can log in there", async ({ person }) => {
  const page = await person("A");
  await createRoom(page, { title: "Aの会議", coHosts: [] });
  const other = await page.context().newPage();
  await page.goto("/");
  await other.goto("/settings");
  await expect(page.getByText("Aの会議")).toBeVisible();
  await expect(heading(other, "設定")).toBeVisible();

  await logOut(page, nameOf("A"));
  for (const tab of [page, other]) await expect(heading(tab, "ログイン")).toBeVisible();
  await expect(page.getByLabel("パスワード", { exact: true })).toHaveValue("");
  await fillLogin(page, "B");
  await expect(page.getByText(/^まだミーティングはありません。/)).toBeVisible();
  await expect(page.getByText("Aの会議")).toHaveCount(0);
  await expect(other.getByLabel("名前")).toHaveValue(nameOf("B"));
  await account(other, nameOf("B")).click();
  await expect(other.getByRole("menuitem")).toHaveText(["設定", "ログアウト"]);
});

test("a login that has ended meanwhile leads to the form, and back to the same page", async ({ person, mock }) => {
  const page = await person("A");
  await createRoom(page);
  const meeting = `/meetings/${mock.lastRoomId}`;
  await page.goto(meeting);
  await expect(heading(page, "テスト放送")).toBeVisible();
  mock.forgetLogins();
  await page.getByRole("radio", { name: "拒否", exact: true }).click();
  await expect(heading(page, "ログイン")).toBeVisible();
  await fillLogin(page, "A");
  await expect(heading(page, "テスト放送")).toBeVisible();
  expect(new URL(page.url()).pathname).toBe(meeting);
  // It was refused.
  await expect(page.getByRole("radio", { name: "許可", exact: true })).toBeChecked();

  // The list of recordings is asked for again and again, and is refused in other words.
  await page.goto(`${meeting}/recordings`);
  await expect(page.getByText("完了した録画はまだありません。")).toBeVisible();
  mock.forgetLogins();
  await expect(heading(page, "ログイン")).toBeVisible();
  await fillLogin(page, "A");
  await expect(page.getByText("完了した録画はまだありません。")).toBeVisible();
});

test("the desktop app gets a login only after somebody has allowed it", async ({ person }) => {
  const app = await waitLikeTheApp();
  try {
    const page = await person("A");
    await page.goto(app.address);
    await expect(heading(page, "アプリへのログイン")).toBeFocused();
    await expect(page.getByText(`この Mac の clowdermeet アプリに、${nameOf("A")}さんとしてログイン`)).toBeVisible();
    await button(page, "許可しない").click();
    await expect(page.getByRole("status")).toContainText("許可しませんでした。");
    expect(app.codes).toEqual([]);

    // Another account, with the same port and challenge afterwards.
    await page.goto("/");
    await page.goto(app.address);
    await button(page, "別のアカウントでログイン").click();
    await fillLogin(page, "B");
    await expect(page.getByText(`${nameOf("B")}さんとしてログイン`)).toBeVisible();
    expect(new URL(page.url()).pathname + new URL(page.url()).hash).toBe(app.address);
    expect(app.codes).toEqual([]);
    await button(page, "許可する").click();
    await expect(page.getByRole("heading", { name: "アプリに戻ってください" })).toBeVisible();
    expect(app.codes).toHaveLength(1);

    const token = `http://127.0.0.1:${API_PORT}/api/app-logins/token`;
    const answer = await page.request.post(token, { data: { code: app.codes[0], verifier: app.verifier } });
    const { account } = (await answer.json()) as AppLoginResponse;
    expect(account.display_name).toBe(nameOf("B"));
    // It appears in the list of the account.
    await page.goto("/settings");
    await expect(page.getByRole("button", { name: "clowdermeet アプリをログアウトさせる" })).toBeVisible();
  } finally {
    app.close();
  }
});

test("whoever has no account yet makes one on the way from the desktop app, and lets it in with that", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const app = await waitLikeTheApp();
  try {
    const page = await person();
    await page.goto(app.address);
    await link(page, "アカウントを作る").click();
    await expect(heading(page, "アカウントを作る")).toBeVisible();
    // What the app has asked for is not in the address here.
    expect(new URL(page.url()).href).toBe(new URL("/register", page.url()).href);
    await page.getByLabel("メールアドレス").fill("g@example.com");
    await button(page, "確認コードを送る").click();
    await page.getByLabel("確認コード").fill(mock.registering.codeFor("g@example.com"));
    await button(page, "次へ").click();
    await page.getByLabel("名前", { exact: true }).fill("参加者G");
    await page.getByLabel("パスワード", { exact: true }).fill("seven quiet lanterns G");
    await button(page, "登録してログイン").click();
    await expect(page.getByText("この Mac の clowdermeet アプリに、参加者Gさんとしてログイン")).toBeVisible();
    expect(new URL(page.url()).pathname + new URL(page.url()).hash).toBe(app.address);
    expect(app.codes).toEqual([]);
    await button(page, "許可する").click();
    await expect.poll(() => app.codes.length).toBe(1);
  } finally {
    app.close();
  }
});

test("the form leads to a new account and to a new password, unless this server takes nobody", async ({ person, mock }) => {
  const page = await person();
  const forgotten = link(page, "パスワードを忘れた方はこちら");
  const register = link(page, "アカウントを作る");
  const closed = page.getByText("このサーバーでは、新しい登録を受け付けていません。");
  await page.goto("/new");
  await expect(forgotten).toHaveAttribute("href", "/forgot");
  await expect(register).toHaveAttribute("href", "/register");
  await expect(closed).toHaveCount(0);

  // A new tab begins there without what is on this page.
  await page.getByLabel("メールアドレス").fill(emailOf("B"));
  const opened = page.context().waitForEvent("page");
  await forgotten.click({ modifiers: ["ControlOrMeta"] });
  const tab = await opened;
  await expect(heading(tab, "パスワードの再設定")).toBeVisible();
  await expect(tab.getByLabel("メールアドレス")).toHaveValue("");
  await expect(heading(page, "ログイン")).toBeVisible();

  mock.registering.who = "nobody";
  await page.reload();
  await expect(closed).toBeVisible();
  await expect(register).toHaveCount(0);
  await expect(forgotten).toBeVisible();
  // Not known yet, or not to be found out: whoever presses it is told there.
  await page.route("**/api/login", (route) => (route.request().method() === "GET" ? route.abort() : route.continue()));
  await page.reload();
  await expect(register).toBeVisible();
  await expect(closed).toHaveCount(0);
  await fillLogin(page, "B");
  await expect(heading(page, "ミーティングを作成")).toBeVisible();
});

test("an address that the app has not made asks nothing", async ({ person }) => {
  const page = await person("A");
  const challenge = "0".repeat(64);
  for (const wrong of [
    "",
    `#port=80&challenge=${challenge}`,
    `#port=65536&challenge=${challenge}`,
    `#port=50000.example.com&challenge=${challenge}`,
    "#port=50000&challenge=short",
  ]) {
    await page.goto("/");
    await page.goto(`/app-login${wrong}`);
    await expect(page.getByRole("status"), wrong).toHaveText("アプリの「ブラウザでログイン」から開き直してください。");
    await expect(button(page, "許可する")).toHaveCount(0);
  }
});

test("a problem with letting the app in is told, and can be tried again", async ({ person, mock }) => {
  const app = await waitLikeTheApp();
  try {
    const page = await person("A");
    await page.goto(app.address);
    await expect(button(page, "許可する")).toBeVisible();
    await mock.closeApi();
    try {
      await button(page, "許可する").click();
      await expect(alert(page)).toContainText("サーバーに接続できません。");
    } finally {
      await mock.listenApi();
    }
    await button(page, "許可する").click();
    await expect.poll(() => app.codes.length).toBe(1);
  } finally {
    app.close();
  }
});
