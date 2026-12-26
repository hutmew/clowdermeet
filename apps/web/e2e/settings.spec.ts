// What somebody changes about their own account.
import type { Page } from "@playwright/test";
import { createRoom, emailOf, expect, fillLogin, join, logIn, nameOf, passwordOf, test } from "./fixtures";

const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const alert = (page: Page) => page.getByRole("alert");
const name = (page: Page) => page.getByLabel("名前", { exact: true });
const logins = (page: Page) => page.getByRole("region", { name: "ログイン中の端末" }).getByRole("listitem");
const present = (page: Page) => page.getByLabel("現在のパスワード", { exact: true });
const next = (page: Page) => page.getByLabel("新しいパスワード", { exact: true });
/** At another browser of the same kind as this one. */
const endThis = /^Chrome \/ .+をログアウトさせる$/;

test("a new name is shown everywhere at once, unless somebody has it", async ({ person }) => {
  const page = await person("B");
  const other = await person("A");
  await page.goto("/settings");
  await expect(heading(page, "設定")).toBeFocused();
  await expect(name(page)).toHaveValue(nameOf("B"));
  await expect(page.getByText(emailOf("B"))).toBeVisible();
  await expect(page.getByText("メールアドレスの変更は、管理者に頼んでください。")).toBeVisible();

  for (const taken of [nameOf("A"), "参加者ａ"]) {
    await name(page).fill(taken);
    await button(page, "保存する").click();
    await expect(alert(page)).toHaveText("この名前はほかの人が使っています。別の名前にしてください。");
    await expect(button(page, `アカウント：${nameOf("B")}`)).toBeVisible();
  }
  await name(page).fill("　");
  await button(page, "保存する").click();
  expect(await name(page).evaluate((input: HTMLInputElement) => input.validationMessage)).toBe("入力してください。");

  await name(page).fill(" 相方 ");
  await name(page).press("Enter");
  await expect(page.getByText("名前を変更しました。")).toBeVisible();
  await expect(alert(page)).toHaveCount(0);
  await expect(name(page)).toHaveValue("相方");
  await expect(button(page, "アカウント：相方")).toBeVisible();
  await page.goto("/new");
  await expect(page.getByLabel("ミーティング名")).toHaveValue("相方さんのミーティング");
  await other.goto("/new");
  await expect(other.getByRole("option", { name: "相方" })).toBeAttached();
});

test("a new password ends the logins everywhere else, and a wrong one changes nothing", async ({ person }) => {
  const page = await person("B");
  const elsewhere = await person("B");
  await elsewhere.goto("/");
  await page.goto("/settings");
  await expect(logins(page)).toHaveCount(2);
  const change = button(page, "パスワードを変更する");
  const chosen = "eleven paper boats on a pond";

  for (const [current, wanted, text] of [
    ["not the right one", chosen, "現在のパスワードが違います。"],
    [passwordOf("B"), "too short", "パスワードは15文字以上にしてください。"],
    [
      passwordOf("B"),
      "aaaaaaaaaaaaaaaa",
      "このパスワードは推測されやすいため使えません。ほかでは使っていない、長いものにしてください。",
    ],
  ] as const) {
    await present(page).fill(current);
    await next(page).fill(wanted);
    await change.click();
    await expect(alert(page)).toHaveText(text);
    await expect(next(page)).toHaveValue(wanted);
  }
  await expect(logins(page)).toHaveCount(2);

  await next(page).fill(chosen);
  await next(page).press("Enter");
  await expect(page.getByText("パスワードを変更しました。ほかの端末はすべてログアウトしました。")).toBeVisible();
  await expect(alert(page)).toHaveCount(0);
  for (const field of [present(page), next(page)]) await expect(field).toHaveValue("");
  await expect(logins(page)).toHaveCount(1);
  await expect(logins(page)).toContainText("この端末");

  await expect(heading(elsewhere, "ログイン")).toBeVisible({ timeout: 15_000 });
  await fillLogin(elsewhere, "B");
  await expect(alert(elsewhere)).toHaveText("メールアドレスかパスワードが違います。");
  await elsewhere.getByLabel("パスワード", { exact: true }).fill(chosen);
  await button(elsewhere, "ログイン").click();
  await expect(heading(elsewhere, "ホーム")).toBeVisible();
});

test("one login is ended, or all others, and a call there goes on as a guest", async ({ person, mock }) => {
  const page = await person("A");
  const link = await createRoom(page);
  const inCall = await person("A");
  await join(inCall, link, "司会");
  const third = await person("A");
  await page.goto("/settings");
  await expect(logins(page)).toHaveCount(3);
  await expect(logins(page).filter({ hasText: "この端末" })).toHaveCount(1);
  await expect(logins(page).first()).toContainText(/最終利用 .+・ログイン .+/);

  const others = button(page, "ほかの端末をすべてログアウト");
  const question = page.getByRole("dialog", { name: "ほかの端末をすべてログアウト" });
  await others.press("Enter");
  await expect(question).toContainText("通話中の端末は、ゲストになります。");
  await page.keyboard.press("Escape");
  await expect(question).toHaveCount(0);
  await expect(others).toBeFocused();
  await expect(logins(page)).toHaveCount(3);

  // The newest one of the others.
  await page.getByRole("button", { name: endThis }).first().click();
  await expect(page.getByText("ログアウトさせました。")).toBeVisible();
  await expect(logins(page)).toHaveCount(2);

  await others.click();
  await question.getByRole("button", { name: "ログアウトさせる" }).click();
  await expect(question).toHaveCount(0);
  await expect(logins(page)).toHaveCount(1);
  await expect(others).toHaveCount(0);
  await expect.poll(() => mock.participants(mock.lastRoomId)).toMatchObject([{ name: "司会", role: "guest" }]);
  await expect(button(inCall, "退出")).toBeVisible();
  await third.goto("/");
  await expect(heading(third, "ログイン")).toBeVisible();
  // This one is still there.
  await page.reload();
  await expect(heading(page, "設定")).toBeVisible();
});

test("the keyboard goes on from a login that has gone", async ({ person }) => {
  const page = await person("A");
  for (let i = 0; i < 3; i++) await person("A");
  await page.goto("/settings");
  const ends = page.getByRole("button", { name: endThis });
  await expect(ends).toHaveCount(3);
  // To the one that has come into its place, or else to the one before.
  for (const [pressed, next] of [[1, 1], [1, 0]] as const) {
    const left = (await ends.count()) - 1;
    await ends.nth(pressed).press("Enter");
    await expect(ends).toHaveCount(left);
    await expect(ends.nth(next)).toBeFocused();
  }
  const title = page.getByRole("heading", { name: "ログイン中の端末" });
  await ends.press("Enter");
  await expect(ends).toHaveCount(0);
  await expect(title).toBeFocused();

  await person("A");
  await page.reload();
  await button(page, "ほかの端末をすべてログアウト").press("Enter");
  await page.getByRole("dialog").getByRole("button", { name: "ログアウトさせる" }).press("Enter");
  await expect(ends).toHaveCount(0);
  await expect(title).toBeFocused();
});

test("a name can be as long as the server lets it be", async ({ person }) => {
  const page = await person("B");
  await page.goto("/settings");
  await name(page).press("ControlOrMeta+a");
  await page.keyboard.insertText("長".repeat(70));
  await expect(name(page)).toHaveValue("長".repeat(64));
  await button(page, "保存する").click();
  await expect(page.getByText("名前を変更しました。")).toBeVisible();
  await expect(button(page, `アカウント：${"長".repeat(64)}`)).toBeVisible();
});

test("a login that cannot be ended is told", async ({ person, mock }) => {
  const page = await person("A");
  await person("A");
  await page.goto("/settings");
  await expect(logins(page)).toHaveCount(2);
  const [question, unreachable] = [page.getByRole("dialog"), "サーバーに接続できません。"];
  await mock.closeApi();
  try {
    await page.getByRole("button", { name: endThis }).click();
    await expect(alert(page)).toContainText(unreachable);
    await button(page, "ほかの端末をすべてログアウト").click();
    await question.getByRole("button", { name: "ログアウトさせる" }).click();
    await expect(question.getByRole("alert")).toContainText(unreachable);
  } finally {
    await mock.listenApi();
  }
  await question.getByRole("button", { name: "ログアウトさせる" }).click();
  await expect(question).toHaveCount(0);
  await expect(logins(page)).toHaveCount(1);
});

test("a page that the app has opened asks when this browser is somebody else", async ({ person, mock }) => {
  const idOf = (letter: "A" | "B") => mock.accounts.all.find(({ email }) => email === emailOf(letter))!.id;
  const text = "このブラウザでは、参加者Bさんとしてログインしています。アプリのアカウントとは違います。";
  const page = await person("B");
  await page.goto(`/settings#account=${idOf("A")}`);
  await expect(heading(page, "アカウントの確認")).toBeFocused();
  await expect(page.getByText(text)).toBeVisible();
  expect(new URL(page.url()).hash).toBe("");
  // It asks again after a reload, until somebody has decided.
  await page.reload();
  await expect(page.getByText(text)).toBeVisible();
  await button(page, "このまま表示する").click();
  await expect(name(page)).toHaveValue(nameOf("B"));
  await page.reload();
  await expect(name(page)).toHaveValue(nameOf("B"));

  await page.goto("/");
  await page.goto(`/settings#account=${idOf("A")}`);
  await button(page, "別のアカウントでログイン").click();
  await fillLogin(page, "A");
  await expect(name(page)).toHaveValue(nameOf("A"));

  // The right one is not asked, and nobody who has just logged in with another one gets past it.
  await page.goto("/");
  await page.goto(`/settings#account=${idOf("A")}`);
  await expect(name(page)).toHaveValue(nameOf("A"));
  const fresh = await person();
  await fresh.goto(`/settings#account=${idOf("A")}`);
  await fillLogin(fresh, "B");
  await expect(fresh.getByText(text)).toBeVisible();
  expect(new URL(fresh.url()).hash).toBe("");
});

test("a page that cannot be loaded says so, and loads with a press", async ({ person }) => {
  const page = await person();
  await logIn(page, "A");
  await page.route("**/api/account/logins", (route) => route.abort());
  await page.goto("/settings");
  await expect(heading(page, "読み込めませんでした")).toBeFocused();
  await page.unroute("**/api/account/logins");
  await button(page, "再読み込み").click();
  await expect(heading(page, "設定")).toBeFocused();
});
