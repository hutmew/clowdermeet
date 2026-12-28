// What somebody changes about their own account.
import type { Page } from "@playwright/test";
import {
  accountOf,
  createRoom,
  emailOf,
  expect,
  fillLogin,
  join,
  logIn,
  nameOf,
  passwordOf,
  test,
} from "./fixtures";
import type { MockServer } from "./mock-server";

const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const alert = (page: Page) => page.getByRole("alert");
const name = (page: Page) => page.getByLabel("名前", { exact: true });
const logins = (page: Page) => page.getByRole("region", { name: "ログイン中の端末" }).getByRole("listitem");
const present = (page: Page) => page.getByLabel("現在のパスワード", { exact: true });
const next = (page: Page) => page.getByLabel("新しいパスワード", { exact: true });
/** At another browser of the same kind as this one. */
const endThis = /^Chrome \/ .+をログアウトさせる$/;

test("a new name is shown everywhere at once, and several people can have the same", async ({ person }) => {
  const page = await person("B");
  const other = await person("A");
  await page.goto("/settings");
  await expect(heading(page, "設定")).toBeFocused();
  await expect(name(page)).toHaveValue(nameOf("B"));
  await expect(page.getByText(emailOf("B"))).toBeVisible();

  await name(page).fill(nameOf("A"));
  await button(page, "保存する").click();
  await expect(button(page, `アカウント：${nameOf("A")}`)).toBeVisible();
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
  await other.goto("/accounts");
  await expect(other.getByRole("listitem").filter({ hasText: emailOf("B") })).toContainText("相方");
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

// The own address

const wanted = "new@example.com";
const forgotten = "パスワードを忘れた方はこちら";
const tooLate = "時間がたったため、続きから進めません。もう一度、確認コードを送ってください。";
const taken = "このメールアドレスは使えません。別のメールアドレスにしてください。";
const wrongCode = "確認コードが違います。何度か送ったときは、最後に届いたメールのコードを入力してください。";
const waitAMinute = "メールの送信が続いたため、今は送れません。1分ほど待ってから、もう一度お試しください。";
const mailAway =
  "サーバーが今メールを送れません。しばらく待ってから、もう一度お試しください。続くときは、サーバーの管理者に連絡してください。";

const dialog = (page: Page) => page.getByRole("dialog");
const address = (page: Page) => dialog(page).getByLabel("新しいメールアドレス", { exact: true });
const proof = (page: Page) => dialog(page).getByLabel("現在のパスワード", { exact: true });
const code = (page: Page) => dialog(page).getByLabel("確認コード", { exact: true });
const press = (page: Page, name: string) => dialog(page).getByRole("button", { name, exact: true }).click();
const problem = (page: Page) => dialog(page).getByRole("alert");
const said = (email: string) => `${email} にメールを送りました。メールにある8桁の確認コードを入力してください。`;
const asked = (email: string) => `${said(email)}変更するまでは、今のメールアドレスのままです。`;
/** Eight digits too, but not these. */
const notThis = (digits: string) => String((Number(digits) + 1) % 100_000_000).padStart(8, "0");
const mails = (mock: MockServer) => mock.registering.mails.map(({ to, about }) => [to, about]);

/** The first step to another address, up to the second one. */
async function sendCodeTo(page: Page, email: string) {
  await button(page, "変更").click();
  await address(page).fill(email);
  await proof(page).fill(passwordOf("B"));
  await press(page, "確認コードを送る");
  await expect(code(page)).toBeFocused();
}

test("another address counts with the code from its mail, and not before", async ({ person, mock }) => {
  const page = await person("B");
  await page.goto("/settings");
  await expect(page.getByText(emailOf("B"), { exact: true })).toBeVisible();
  await expect(page.getByText("未確認")).toHaveCount(0);
  await expect(button(page, "確認する")).toHaveCount(0);
  await button(page, "変更").press("Enter");
  await expect(page.getByRole("dialog", { name: "メールアドレスを変更" })).toBeVisible();
  await expect(address(page)).toBeFocused();
  for (const [email, password, text, field] of [
    ["new", passwordOf("B"), "メールアドレスが正しくありません。入力を見直してください。", address(page)],
    [
      "名前@example.com",
      passwordOf("B"),
      "このメールアドレスには送れません。@ の前が半角の英数字と記号のアドレスを使ってください。",
      address(page),
    ],
    // Only the server sees what is wrong with this one.
    ["new@example", passwordOf("B"), "メールアドレスが正しくありません。入力を見直してください。", address(page)],
    [wanted, "not the right one", "現在のパスワードが違います。", proof(page)],
  ] as const) {
    await address(page).fill(email);
    await proof(page).fill(password);
    await proof(page).press("Enter");
    await expect(problem(page)).toHaveText(text);
    await expect(field).toBeFocused();
    await expect(field).toHaveAttribute("aria-invalid", "true");
    await expect(address(page)).toHaveValue(email);
  }
  expect(mock.registering.mails).toEqual([]);

  await proof(page).fill(passwordOf("B"));
  await press(page, "確認コードを送る");
  await expect(dialog(page).getByText(asked(wanted), { exact: true })).toBeVisible();
  await expect(code(page)).toBeFocused();
  const digits = mock.registering.codeFor(wanted);
  for (const [typed, text] of [["1234", "確認コードは8桁の数字です。"], [notThis(digits), wrongCode]] as const) {
    await code(page).fill(typed);
    await press(page, "変更する");
    await expect(problem(page)).toHaveText(text);
    await expect(code(page)).toBeFocused();
  }
  expect(accountOf(mock, "B")).toMatchObject({ email: emailOf("B") });
  await code(page).fill(` ${digits.slice(0, 4)} ${digits.slice(4)}`);
  await code(page).press("Enter");
  await expect(page.getByText("メールアドレスを変更しました。")).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
  await expect(button(page, "変更")).toBeFocused();
  await expect(page.getByText(wanted, { exact: true })).toBeVisible();
  await expect(page.getByText("未確認")).toHaveCount(0);
  // Whoever has the old mailbox hears of it.
  expect(mails(mock)).toEqual([[wanted, "new-email"], [emailOf("B"), "email-changed"]]);

  const other = await person();
  await other.goto("/");
  await fillLogin(other, "B");
  await expect(alert(other)).toHaveText("メールアドレスかパスワードが違います。");
  await other.getByLabel("メールアドレス").fill(wanted);
  await button(other, "ログイン").click();
  await expect(heading(other, "ホーム")).toBeVisible();
});

test("the address that is there is proven with a code, and nobody has to know the password for that", async ({ person, mock }) => {
  accountOf(mock, "B").email_proven = false;
  const page = await person("B");
  await page.goto("/settings");
  const hint = page.getByText("まだ確認されていません。確認するまで、パスワードを忘れたときにメールで再設定できません。");
  const confirm = button(page, "確認する");
  await expect(page.getByText("未確認", { exact: true })).toBeVisible();
  await expect(hint).toBeVisible();
  await confirm.press("Enter");
  await expect(page.getByRole("dialog", { name: "メールアドレスを確認" })).toBeVisible();
  await expect(dialog(page).getByText(said(emailOf("B")), { exact: true })).toBeVisible();
  await expect(code(page)).toBeFocused();
  await press(page, "やめる");
  await expect(dialog(page)).toHaveCount(0);
  await expect(confirm).toBeFocused();
  await expect(hint).toBeVisible();

  await confirm.click();
  await expect(alert(page)).toHaveText(waitAMinute);
  mock.putForward(61_000);
  await confirm.click();
  await expect(code(page)).toBeFocused();
  await expect(alert(page)).toHaveCount(0);
  await code(page).fill(mock.registering.codeFor(emailOf("B")));
  await press(page, "確認する");
  await expect(page.getByText("メールアドレスを確認しました。")).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
  for (const gone of [page.getByText("未確認"), hint, confirm]) await expect(gone).toHaveCount(0);
  // The button that opened the dialog has gone.
  await expect(heading(page, "設定")).toBeFocused();
  expect(accountOf(mock, "B")).toMatchObject({ email: emailOf("B"), email_proven: true });
});

test("the step with the code is there again after a reload, and a slip beside the dialog does not end it", async ({ person, mock }) => {
  accountOf(mock, "B").email_proven = false;
  const page = await person("B");
  await page.goto("/settings");
  const kept = () => page.evaluate(() => history.state as unknown);
  const again = dialog(page).getByRole("button", { name: "もう一度送る" });
  await sendCodeTo(page, wanted);
  await page.mouse.click(3, 300);
  await page.reload();
  await expect(page.getByRole("dialog", { name: "メールアドレスを変更" })).toBeVisible();
  await expect(dialog(page).getByText(asked(wanted), { exact: true })).toBeVisible();
  await expect(code(page)).toBeFocused();
  // The mail is not a minute old yet.
  await expect(again).toBeDisabled();
  // Not where a server, or whoever uses this browser later, could find it.
  expect(await page.evaluate(() => [location.pathname + location.search + location.hash, sessionStorage.length, localStorage.length])).toEqual(["/settings", 0, 0]);
  await page.mouse.click(3, 300);
  await expect(code(page)).toBeVisible();
  // Too late the first step comes again with the address, as without the reload.
  mock.putForward(31 * 60_000);
  await code(page).fill(mock.registering.codeFor(wanted));
  await press(page, "変更する");
  await expect(problem(page)).toHaveText(tooLate);
  await expect(address(page)).toHaveValue(wanted);
  expect(await kept()).toBeNull();
  // There is nothing to lose there but what was typed, so it is a dialog as all others.
  await page.mouse.click(3, 300);
  await expect(dialog(page)).toHaveCount(0);

  for (const close of [() => press(page, "やめる"), () => press(page, "閉じる"), () => page.keyboard.press("Escape")]) {
    mock.putForward(61_000);
    await button(page, "確認する").click();
    await expect(code(page)).toBeFocused();
    await page.reload();
    await expect(page.getByRole("dialog", { name: "メールアドレスを確認" })).toBeVisible();
    await expect(dialog(page).getByText(said(emailOf("B")), { exact: true })).toBeVisible();
    await close();
    await expect(dialog(page)).toHaveCount(0);
    expect(await kept()).toBeNull();
    await page.reload();
    await expect(heading(page, "設定")).toBeFocused();
    await expect(dialog(page)).toHaveCount(0);
  }

  mock.putForward(61_000);
  await button(page, "確認する").click();
  await expect(code(page)).toBeFocused();
  await page.reload();
  await code(page).fill(mock.registering.codeFor(emailOf("B")));
  await press(page, "確認する");
  await expect(page.getByText("メールアドレスを確認しました。")).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
  await expect(heading(page, "設定")).toBeFocused();
  expect(await kept()).toBeNull();
});

test("whoever logs in where somebody else was changing their address sees nothing of it", async ({ person }) => {
  const page = await person("B");
  await page.goto("/settings");
  await sendCodeTo(page, wanted);
  // The tab is thrown away, and the login ends before it is there again.
  await page.goto("about:blank");
  await page.request.post("/api/logout");
  await page.goBack();
  await expect(heading(page, "ログイン")).toBeVisible();
  await fillLogin(page, "C");
  await expect(heading(page, "設定")).toBeVisible();
  await expect(page.getByText(emailOf("C"), { exact: true })).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
  expect(await page.evaluate(() => history.state as unknown)).toBeNull();
});

test("after half an hour a code is worth nothing, and the way begins again", async ({ person, mock }) => {
  accountOf(mock, "B").email_proven = false;
  const page = await person("B");
  await page.goto("/settings");
  await sendCodeTo(page, wanted);
  mock.putForward(31 * 60_000);
  await code(page).fill(mock.registering.codeFor(wanted));
  await press(page, "変更する");
  await expect(problem(page)).toHaveText(tooLate);
  await expect(address(page)).toHaveValue(wanted);
  await expect(address(page)).toBeFocused();
  expect(accountOf(mock, "B")).toMatchObject({ email: emailOf("B"), email_proven: false });
  await proof(page).fill(passwordOf("B"));
  await press(page, "確認コードを送る");
  await expect(code(page)).toBeFocused();
  await press(page, "やめる");

  // For the address that is there the first step is the button on the page.
  await button(page, "確認する").click();
  await expect(code(page)).toBeFocused();
  mock.putForward(31 * 60_000);
  await code(page).fill(mock.registering.codeFor(emailOf("B")));
  await press(page, "確認する");
  await expect(dialog(page)).toHaveCount(0);
  await expect(alert(page)).toHaveText(tooLate);
  await expect(button(page, "確認する")).toBeFocused();
  await button(page, "確認する").click();
  await expect(alert(page)).toHaveCount(0);
  await code(page).fill(mock.registering.codeFor(emailOf("B")));
  await press(page, "確認する");
  await expect(page.getByText("未確認")).toHaveCount(0);
});

test("another code takes the place of the first, but only a minute later", async ({ person, mock }) => {
  const page = await person("B");
  await page.clock.install();
  await page.goto("/settings");
  await sendCodeTo(page, wanted);
  const first = mock.registering.codeFor(wanted);
  const again = dialog(page).getByRole("button", { name: "もう一度送る" });
  await expect(again).toHaveAttribute("aria-disabled", "true");
  await again.click({ force: true });
  expect(mock.registering.mails).toHaveLength(1);
  mock.putForward(61_000);
  await page.clock.runFor(61_000);
  await again.click();
  await expect(dialog(page).getByText("もう一度送りました。前の確認コードは使えません。")).toBeVisible();
  const second = mock.registering.codeFor(wanted);
  // One time in a hundred million it is the same.
  await code(page).fill(first === second ? notThis(first) : first);
  await press(page, "変更する");
  await expect(problem(page)).toHaveText(wrongCode);
  await code(page).fill(second);
  await press(page, "変更する");
  await expect(page.getByText(wanted, { exact: true })).toBeVisible();
});

test("after five wrong codes only another mail helps", async ({ person, mock }) => {
  const page = await person("B");
  await page.goto("/settings");
  await sendCodeTo(page, wanted);
  const digits = mock.registering.codeFor(wanted);
  const over =
    "間違いが続いたため、この確認コードは使えなくなりました。「もう一度送る」で新しいコードを受け取ってください。";
  // The fifth one says so at once, and then the right one comes too late.
  for (const [typed, text] of [
    ...Array.from({ length: 4 }, () => [notThis(digits), wrongCode] as const),
    [notThis(digits), over],
    [digits, over],
  ] as const) {
    await code(page).fill(typed);
    await press(page, "変更する");
    await expect(problem(page)).toHaveText(text);
    await expect(dialog(page).getByRole("button", { name: "変更する" })).toBeVisible();
  }
  expect(accountOf(mock, "B")).toMatchObject({ email: emailOf("B") });
});

test("the dialog does not tell whether an address has an account", async ({ person, mock }) => {
  const page = await person("B");
  await page.goto("/settings");
  const seen: string[] = [];
  for (const email of [emailOf("C"), wanted]) {
    await sendCodeTo(page, email);
    await code(page).fill("0000 0000");
    await press(page, "変更する");
    await expect(problem(page)).toHaveText(wrongCode);
    seen.push((await dialog(page).innerText()).replaceAll(email, "…"));
    await press(page, "やめる");
    await expect(dialog(page)).toHaveCount(0);
  }
  expect(seen[0]).toBe(seen[1]);
  // Whoever has the mailbox hears of it.
  expect(mails(mock)).toEqual([[emailOf("C"), "account-exists"], [wanted, "new-email"]]);
});

test("an address that somebody else has taken meanwhile is not taken from them", async ({ person, mock }) => {
  const page = await person("B");
  await page.goto("/settings");
  await sendCodeTo(page, wanted);
  mock.accounts.add(wanted, "参加者G", { email_proven: true });
  await code(page).fill(mock.registering.codeFor(wanted));
  await press(page, "変更する");
  await expect(problem(page)).toHaveText(taken);
  await expect(address(page)).toHaveValue(wanted);
  await expect(address(page)).toBeFocused();
  await expect(address(page)).toHaveAttribute("aria-invalid", "true");
  await press(page, "閉じる");
  await expect(page.getByText(emailOf("B"), { exact: true })).toBeVisible();
  expect(accountOf(mock, "B")).toMatchObject({ email: emailOf("B") });
});

test("a mail that does not go out is told where it was asked for", async ({ person, mock }) => {
  accountOf(mock, "B").email_proven = false;
  mock.registering.mailAway = true;
  const page = await person("B");
  await page.goto("/settings");
  await button(page, "確認する").click();
  await expect(alert(page)).toHaveText(mailAway);
  await button(page, "変更").click();
  // It was about the other button.
  await expect(alert(page)).toHaveCount(0);
  await address(page).fill(wanted);
  await proof(page).fill(passwordOf("B"));
  await press(page, "確認コードを送る");
  await expect(problem(page)).toHaveText(mailAway);
  mock.registering.mailAway = false;
  for (const [seconds, wait] of [[3000, "1時間ほど待ってから"], [80_000, "明日"]] as const) {
    mock.registering.tooOften = seconds;
    await press(page, "確認コードを送る");
    await expect(problem(page)).toContainText(`メールの送信が続いたため、今は送れません。${wait}、もう一度お試しください。`);
  }
  mock.registering.tooOften = null;
  await press(page, "確認コードを送る");
  await expect(code(page)).toBeFocused();
});

test("without mail another address counts at once, and says what a mistake would mean", async ({ person, mock }) => {
  mock.registering.mail = false;
  accountOf(mock, "B").email_proven = false;
  const page = await person("B");
  await page.goto("/settings");
  await expect(page.getByText("未確認", { exact: true })).toBeVisible();
  await expect(page.getByText(/^まだ確認されていません。/)).toHaveCount(0);
  await expect(button(page, "確認する")).toHaveCount(0);
  await button(page, "変更").click();
  await expect(address(page)).toHaveAccessibleDescription(
    "このサーバーはメールを送れないため、確認はありません。間違えると、このアカウントにログインできなくなることがあります。",
  );
  for (const [email, password, text] of [
    [wanted, "not the right one", "現在のパスワードが違います。"],
    [emailOf("C"), passwordOf("B"), taken],
  ] as const) {
    await address(page).fill(email);
    await proof(page).fill(password);
    await press(page, "変更する");
    await expect(problem(page)).toHaveText(text);
  }
  await expect(address(page)).toBeFocused();
  await address(page).fill(wanted);
  mock.registering.tooOften = 90;
  await press(page, "変更する");
  await expect(problem(page)).toHaveText(
    "短い間に続いたため、今は受け付けていません。1分ほど待ってから、もう一度お試しください。",
  );
  mock.registering.tooOften = null;
  await press(page, "変更する");
  await expect(page.getByText("メールアドレスを変更しました。")).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByText(wanted, { exact: true })).toBeVisible();
  await page.reload();
  await expect(page.getByText(wanted, { exact: true })).toBeVisible();
  await expect(page.getByText("未確認", { exact: true })).toBeVisible();
  expect(mock.registering.mails).toEqual([]);
});

test("whoever does not know the password any more sets another one and is back in the settings", async ({ person, mock }) => {
  const page = await person("B");
  await page.goto("/settings");
  const chosen = ["eleven paper boats on a pond", "nine green kites over a hill"];
  for (const [i, open] of [async () => {}, () => button(page, "変更").click()].entries()) {
    await open();
    const inDialog = i === 1;
    await (inDialog ? dialog(page) : page.getByRole("main")).getByRole("link", { name: forgotten }).click();
    await expect(heading(page, "パスワードの再設定")).toBeVisible();
    // Not in the address, which a server or a history would keep.
    expect(new URL(page.url()).search + new URL(page.url()).hash).toBe("");
    await expect(page.getByLabel("メールアドレス", { exact: true })).toHaveValue(emailOf("B"));
    if (inDialog) mock.putForward(61_000);
    await button(page, "確認コードを送る").click();
    await page.getByLabel("確認コード", { exact: true }).fill(mock.registering.codeFor(emailOf("B")));
    await button(page, "次へ").click();
    await next(page).fill(chosen[i]!);
    await button(page, "設定してログイン").click();
    await expect(heading(page, "設定")).toBeVisible();
    await expect(page.getByText(emailOf("B"), { exact: true })).toBeVisible();
  }
});
