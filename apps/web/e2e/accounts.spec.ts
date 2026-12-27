// What an administrator does about accounts, and the page where a password link leads.
import type { Page } from "@playwright/test";
import { accountOf, createRoom, emailOf, expect, fillLogin, join, nameOf, passwordOf, test } from "./fixtures";

const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const alert = (page: Page) => page.getByRole("alert");
const row = (page: Page, email: string) =>
  page.getByRole("region", { name: "アカウント" }).getByRole("listitem").filter({ hasText: email });
const passwordLink = (page: Page, name: string) => page.getByRole("textbox", { name: `${name}さんのパスワード設定用リンク` });
const taken = "同じメールアドレスか名前のアカウントがあります。";
const chosen = "eleven paper boats on a pond";
const makeLink = "パスワード設定用リンクを発行";

async function choose(page: Page, name: string, action: string) {
  await button(page, `${name}さんの操作`).click();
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

test("somebody new gets an account, sets a password with the link, and is in", async ({ person }) => {
  const admin = await person("A");
  await admin.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await admin.goto("/accounts");
  const [email, name] = [admin.getByLabel("メールアドレス"), admin.getByLabel("名前", { exact: true })];
  await email.fill("NEW@example.com");
  await name.fill(nameOf("B"));
  await name.press("Enter");
  await expect(alert(admin)).toHaveText(taken);
  await name.fill("新しい人");
  await button(admin, "作成してリンクを発行").click();
  const field = passwordLink(admin, "新しい人");
  await expect(field).toBeFocused();
  await expect(alert(admin)).toHaveCount(0);
  for (const typed of [email, name]) await expect(typed).toHaveValue("");
  await expect(admin.getByText("使えるのは一度だけで、期限は3日です。")).toBeVisible();
  await expect(row(admin, "new@example.com")).toContainText("パスワード未設定");
  const link = await field.inputValue();
  await button(admin, "新しい人さんのパスワード設定用リンクをコピー").click();
  await expect(admin.getByText("リンクをコピーしました")).toBeVisible();
  expect(await admin.evaluate(() => navigator.clipboard.readText())).toBe(link);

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
  await expect(alert(another)).toHaveText("使用済みか、期限が切れています。管理者に新しいリンクを頼んでください。");
  await admin.reload();
  await expect(passwordLink(admin, "新しい人")).toHaveCount(0);
  await expect(row(admin, "new@example.com")).not.toContainText("パスワード未設定");
});

test("a new password link shuts somebody out at once, so it is only made after a question", async ({ person, mock }) => {
  const [admin, page] = [await person("A"), await person("B")];
  await join(page, await createRoom(page, { coHosts: [] }), "司会");
  const tab = await page.context().newPage();
  await tab.goto("/");
  await admin.goto("/accounts");
  const question = admin.getByRole("dialog", { name: makeLink });
  const field = passwordLink(admin, nameOf("B"));
  await choose(admin, nameOf("B"), makeLink);
  await expect(question).toContainText(
    "参加者Bさんの今のパスワードはすぐに使えなくなり、すべての端末がログアウトします。参加中のミーティングではゲストになります。リンクを発行しますか？",
  );
  await question.getByRole("button", { name: "やめる" }).press("Enter");
  await expect(question).toHaveCount(0);
  await expect(button(admin, `${nameOf("B")}さんの操作`)).toBeFocused();
  await expect(field).toHaveCount(0);
  await tab.reload();
  await expect(heading(tab, "ホーム")).toBeVisible();

  await choose(admin, nameOf("B"), makeLink);
  await question.getByRole("button", { name: "発行する" }).press("Enter");
  await expect(question).toHaveCount(0);
  await expect(field).toBeFocused();
  await expect(row(admin, emailOf("B"))).toContainText("パスワード未設定");
  await expect(heading(tab, "ログイン")).toBeVisible({ timeout: 15_000 });
  await fillLogin(tab, "B");
  await expect(alert(tab)).toHaveText("メールアドレスかパスワードが違います。");
  await expect.poll(() => mock.participants(mock.lastRoomId)).toMatchObject([{ name: "司会", role: "guest" }]);
  await expect(button(page, "退出")).toBeVisible();
});

test("a second password link ends the first, and somebody who has used theirs meanwhile is asked about", async ({ person, mock }) => {
  const admin = await person("A");
  mock.accounts.passwordLink(accountOf(mock, "B"));
  await admin.goto("/accounts");
  const question = admin.getByRole("dialog", { name: makeLink });
  const field = passwordLink(admin, nameOf("B"));
  const links: string[] = [];
  for (let i = 0; i < 2; i++) {
    await choose(admin, nameOf("B"), makeLink);
    await expect(field).not.toHaveValue(links[0] ?? "");
    await expect(field).toBeFocused();
    await expect(question).toHaveCount(0);
    links.push(await field.inputValue());
  }
  const tab = await person();
  await tab.goto(links[0]!);
  await expect(heading(tab, "このリンクは使えません")).toBeVisible();
  // In the same tab, where only what is behind the # is another.
  await tab.goto(links[1]!);
  await expect(heading(tab, "パスワードの設定")).toBeVisible();
  await setPassword(tab, chosen);
  await expect(heading(tab, "ホーム")).toBeVisible();

  // The list is from before.
  await expect(row(admin, emailOf("B"))).toContainText("パスワード未設定");
  await choose(admin, nameOf("B"), makeLink);
  await expect(question).toBeVisible();
  await expect(row(admin, emailOf("B"))).not.toContainText("パスワード未設定");
  await tab.reload();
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

test("an account is changed in its dialog, by keyboard too", async ({ person }) => {
  const admin = await person("A");
  await admin.goto("/accounts");
  const dialog = admin.getByRole("dialog", { name: "アカウントを変更" });
  const [email, name] = [dialog.getByLabel("メールアドレス"), dialog.getByLabel("名前", { exact: true })];
  const more = button(admin, `${nameOf("C")}さんの操作`);
  await more.press("Enter");
  await admin.getByRole("menuitem", { name: "変更", exact: true }).press("Enter");
  await expect(email).toHaveValue(emailOf("C"));
  await expect(name).toHaveValue(nameOf("C"));
  await admin.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(more).toBeFocused();

  await choose(admin, nameOf("C"), "変更");
  await name.fill(nameOf("B"));
  await dialog.getByRole("button", { name: "変更", exact: true }).click();
  await expect(dialog.getByRole("alert")).toHaveText(taken);
  await name.fill("別の名前");
  await email.fill("other@example.com");
  await email.press("Enter");
  await expect(dialog).toHaveCount(0);
  await expect(row(admin, "other@example.com")).toContainText("別の名前");
  await expect(row(admin, emailOf("C"))).toHaveCount(0);

  // The own one, which stands in the bar too.
  await choose(admin, nameOf("A"), "変更");
  await name.fill("管理する人");
  await name.press("Enter");
  await expect(button(admin, "アカウント：管理する人")).toBeVisible();
});

test("a stopped account is out until it goes on, and nobody shuts themselves out", async ({ person, mock }) => {
  const [admin, page] = [await person("A"), await person("B")];
  const link = await createRoom(page, { coHosts: [] });
  await join(page, link, "司会");
  const tab = await page.context().newPage();
  await tab.goto("/");
  await admin.goto("/accounts");
  await button(admin, `${nameOf("A")}さんの操作`).click();
  await expect(admin.getByRole("menuitem")).toHaveText(["変更"]);
  await admin.keyboard.press("Escape");

  await choose(admin, nameOf("B"), "停止する");
  const question = admin.getByRole("dialog", { name: "アカウントを停止" });
  await expect(question).toContainText(
    "参加者Bさんはログインできなくなり、参加中のミーティングではゲストになります。ミーティングと録画は残ります。停止しますか？",
  );
  await question.getByRole("button", { name: "やめる" }).click();
  await expect(row(admin, emailOf("B"))).not.toContainText("停止中");
  await choose(admin, nameOf("B"), "停止する");
  await question.getByRole("button", { name: "停止する" }).click();
  await expect(question).toHaveCount(0);
  await expect(row(admin, emailOf("B"))).toContainText("停止中");

  await expect(heading(tab, "ログイン")).toBeVisible({ timeout: 15_000 });
  await fillLogin(tab, "B");
  await expect(alert(tab)).toHaveText("メールアドレスかパスワードが違います。");
  await expect.poll(() => mock.participants(mock.lastRoomId)).toMatchObject([{ name: "司会", role: "guest" }]);
  await button(admin, `${nameOf("B")}さんの操作`).click();
  await expect(admin.getByRole("menuitem")).toHaveText(["変更", "再開する"]);
  await admin.getByRole("menuitem", { name: "再開する" }).click();
  await expect(row(admin, emailOf("B"))).not.toContainText("停止中");
  await button(tab, "ログイン").click();
  await expect(tab.getByText("テスト放送")).toBeVisible();
});

test("what does not work in the list is told there", async ({ person, mock }) => {
  const admin = await person("A");
  mock.accounts.passwordLink(accountOf(mock, "C"));
  await admin.goto("/accounts");
  await expect(row(admin, emailOf("B"))).toBeVisible();
  const question = admin.getByRole("dialog");
  const unreachable = "サーバーに接続できません。";
  await mock.closeApi();
  try {
    // Nobody loses anything by this one, so there is no question.
    await choose(admin, nameOf("C"), makeLink);
    await expect(alert(admin)).toContainText(unreachable);
    for (const [action, confirm] of [["停止する", "停止する"], [makeLink, "発行する"]] as const) {
      await choose(admin, nameOf("B"), action);
      await question.getByRole("button", { name: confirm }).click();
      await expect(question.getByRole("alert")).toContainText(unreachable);
      await question.getByRole("button", { name: "やめる" }).click();
    }
  } finally {
    await mock.listenApi();
  }
  await choose(admin, nameOf("C"), makeLink);
  await expect(passwordLink(admin, nameOf("C"))).toBeVisible();
  await expect(alert(admin)).toHaveCount(0);
});
