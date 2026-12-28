// Making an account, and a new password for whoever has forgotten theirs. The pages are in src/ui/register and
// src/ui/forgot.
import type { Page } from "@playwright/test";
import { violations } from "./axe";
import {
  accountOf,
  emailOf,
  expect,
  fillLogin,
  letTimePass,
  nameOf,
  test,
  type Letter,
} from "./fixtures";
import type { MockServer } from "./mock-server";

const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const link = (page: Page, name: string) => page.getByRole("link", { name, exact: true });
const inBar = (page: Page, name: string) => page.getByRole("banner").getByRole("link", { name, exact: true });
const alert = (page: Page) => page.getByRole("alert");
const account = (page: Page, letter: Letter) => button(page, `アカウント：${nameOf(letter)}`);
const email = (page: Page) => page.getByLabel("メールアドレス", { exact: true });
const linkField = (page: Page) => page.getByLabel("登録用リンク", { exact: true });
const code = (page: Page) => page.getByLabel("確認コード", { exact: true });
const password = (page: Page) => page.getByLabel("パスワード", { exact: true });
const newPassword = (page: Page) => page.getByLabel("新しいパスワード", { exact: true });

/** Nobody has it at the beginning. */
const newcomer = "g@example.com";
const newcomersPassword = "seven quiet lanterns G";

const steps = {
  register: { address: "アカウントを作る", code: "確認コードを入力", password: "名前とパスワードを決める" },
  forgot: { address: "パスワードの再設定", code: "確認コードを入力", password: "新しいパスワードを決める" },
};

const tooLate = "時間がたったため、続きから進めません。もう一度、確認コードを送ってください。";
const overAnswers = {
  minute: "メールの送信が続いたため、今は送れません。1分ほど待ってから、もう一度お試しください。",
  hour: "メールの送信が続いたため、今は送れません。1時間ほど待ってから、もう一度お試しください。",
  day: "メールの送信が続いたため、今は送れません。明日、もう一度お試しください。",
};

/** The registration link that this tab has. */
const kept = (page: Page) => page.evaluate(() => (history.state as { link?: string } | null)?.link);
/** The path of the page, and everything that this browser has written down where it stays. */
const traces = (page: Page) =>
  page.evaluate(() => [location.pathname + location.search + location.hash, sessionStorage.length, localStorage.length]);

/** The first step, up to the second one. */
async function sendCodeTo(page: Page, address: string) {
  await email(page).fill(address);
  await button(page, "確認コードを送る").click();
  await expect(heading(page, "確認コードを入力")).toBeVisible();
}

/** The second step, up to the third one. */
async function enterCode(page: Page, mock: MockServer, address: string) {
  await code(page).fill(mock.registering.codeFor(address));
  await button(page, "次へ").click();
  await expect(code(page)).toHaveCount(0);
}

async function finishRegistering(page: Page, name = "参加者G", secret = newcomersPassword) {
  await page.getByLabel("名前", { exact: true }).fill(name);
  await password(page).fill(secret);
  await button(page, "登録してログイン").click();
}

async function fillLoginAt(page: Page, path: string, letter: Letter) {
  await page.goto(path);
  await fillLogin(page, letter);
  await expect(account(page, letter)).toBeVisible();
}

const aboutLinks = (mock: MockServer) => mock.registering.listLinks().map(({ uses, max_uses }) => [uses, max_uses]);

test("the secret of a registration link leaves the address at once, and stays with the tab", async ({ person, mock }) => {
  const page = await person();
  const { url } = mock.registering.makeLink(accountOf(mock, "A"), 1);
  const [address, secret] = url.split("#") as [string, string];
  const asked: string[] = [];
  page.on("request", (request) => asked.push(request.url()));
  await page.goto(url);
  await expect(heading(page, "アカウントを作る")).toBeVisible();
  expect(page.url()).toBe(address);
  expect(await kept(page)).toBe(secret);
  await page.reload();
  await expect(heading(page, "アカウントを作る")).toBeVisible();
  expect(await kept(page)).toBe(secret);

  // To another page and back, which each show what stands in the address.
  await page.getByRole("banner").getByRole("link", { name: "ログイン" }).click();
  await expect(heading(page, "ログイン")).toBeVisible();
  await page.goBack();
  await expect(heading(page, "アカウントを作る")).toBeVisible();
  expect(page.url()).toBe(address);
  expect(await kept(page)).toBe(secret);
  await page.goForward();
  await expect(heading(page, "ログイン")).toBeVisible();
  expect(asked.filter((url) => url.includes(secret))).toEqual([]);
});

test("whoever comes from a page that needs a login finds the way back to it, and the browser's way back too", async ({ person }) => {
  const page = await person();
  await page.goto("/settings");
  await expect(heading(page, "ログイン")).toBeVisible();
  // What `goTo` in src/logic/pages.ts does.
  await page.evaluate(() => {
    history.pushState({ next: "/settings" }, "", "/register");
    location.reload();
  });
  await expect(heading(page, "アカウントを作る")).toBeVisible();
  const back = page.getByRole("banner").getByRole("link", { name: "ログイン" });
  await expect(back).toHaveAttribute("href", "/settings");
  expect(new URL(page.url()).search).toBe("");
  await page.goBack();
  await expect(heading(page, "ログイン")).toBeVisible();
  expect(new URL(page.url()).pathname).toBe("/settings");
  await page.goForward();
  await expect(heading(page, "アカウントを作る")).toBeVisible();
  await expect(back).toHaveAttribute("href", "/settings");
});

test("somebody makes an account with the code from a mail, and is on the page that they wanted", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const page = await person();
  const other = await page.context().newPage();
  await other.goto("/settings");
  await expect(heading(other, "ログイン")).toBeVisible();
  await page.goto("/settings");
  // What is typed already comes along, but not in the address.
  await email(page).fill(newcomer);
  await link(page, "アカウントを作る").click();
  await expect(heading(page, "アカウントを作る")).toBeVisible();
  await expect(email(page)).toBeFocused();
  await expect(email(page)).toHaveValue(newcomer);
  await expect(linkField(page)).toHaveCount(0);
  await expect(page.getByText("このメールアドレスに確認コードを送ります。ログインにも使います。")).toBeVisible();
  await email(page).press("Enter");

  await expect(heading(page, "確認コードを入力")).toBeVisible();
  await expect(code(page)).toBeFocused();
  await expect(page.getByText(`${newcomer} にメールを送りました。メールにある8桁の確認コードを入力してください。`)).toBeVisible();
  expect(mock.registering.mails.map(({ to, about }) => [to, about])).toEqual([[newcomer, "register"]]);
  const digits = mock.registering.codeFor(newcomer);
  await code(page).fill(` ${digits.slice(0, 4)}-${digits.slice(4)} `);
  await code(page).press("Enter");

  await expect(heading(page, "名前とパスワードを決める")).toBeVisible();
  await expect(page.getByLabel("名前", { exact: true })).toBeFocused();
  await expect(page.getByText(newcomer, { exact: true })).toBeVisible();
  expect(await traces(page)).toEqual(["/register", 0, 0]);
  await page.getByLabel("名前", { exact: true }).fill("参加者G");
  await password(page).fill(newcomersPassword);
  await password(page).press("Enter");

  await expect(heading(page, "設定")).toBeVisible();
  await expect(page.getByLabel("名前", { exact: true })).toHaveValue("参加者G");
  expect(await traces(page)).toEqual(["/settings", 0, 0]);
  expect(mock.accounts.withAddress(newcomer)).toMatchObject({ email_proven: true, is_admin: false });
  // The other tabs hear of it.
  await expect(heading(other, "設定")).toBeVisible();

  // Nothing is left of it for whoever goes back.
  await page.goBack();
  await expect(heading(page, "設定")).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify(history.state) ?? "")).not.toMatch(/proof|@/);
});

test("each step is there again after a reload, and not a step of the browser's way back", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const page = await person();
  for (const [start, titles, address] of [
    ["アカウントを作る", steps.register, newcomer],
    ["パスワードを忘れた方はこちら", steps.forgot, emailOf("B")],
  ] as const) {
    await page.goto("/settings");
    await link(page, start).click();
    await expect(heading(page, titles.address)).toBeVisible();
    await page.reload();
    await expect(heading(page, titles.address)).toBeVisible();
    await sendCodeTo(page, address);
    await page.reload();
    await expect(heading(page, titles.code)).toBeVisible();
    await expect(page.getByText(address)).toBeVisible();
    // The mail is not a minute old yet.
    await expect(button(page, "もう一度送る")).toBeDisabled();
    await enterCode(page, mock, address);
    await page.reload();
    await expect(heading(page, titles.password)).toBeVisible();
    await expect(page.getByText(address, { exact: true })).toBeVisible();

    await page.goBack();
    await expect(heading(page, "ログイン")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe("/settings");
    await page.goForward();
    await expect(heading(page, titles.password)).toBeVisible();
    await expect(inBar(page, "ログイン")).toHaveAttribute("href", "/settings");
    await inBar(page, "ログイン").click();
    await expect(heading(page, "ログイン")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe("/settings");
  }
});

test("whoever leaves by a link of the page leaves nothing there for the next person at this computer", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const page = await person();
  const start = async (path: string, address: string) => {
    mock.putForward(61_000);
    await page.goto(path);
    await sendCodeTo(page, address);
  };
  const isAtTheStart = async (title: string) => {
    await expect(heading(page, title)).toBeVisible();
    await expect(email(page)).toHaveValue("");
    expect(await page.evaluate(() => JSON.stringify(history.state) ?? "")).not.toMatch(/proof|@/);
  };
  const home = inBar(page, "clowdermeet  ホーム");
  for (const [path, titles, address] of [
    ["/register", steps.register, newcomer],
    ["/forgot", steps.forgot, emailOf("B")],
  ] as const) {
    await start(path, address);
    await inBar(page, "ログイン").click();
    await expect(heading(page, "ログイン")).toBeVisible();
    await page.goBack();
    await isAtTheStart(titles.address);

    // With an address that is proven already nobody else would need its mailbox.
    for (const way of [inBar(page, "ログイン"), home]) {
      await start(path, address);
      await enterCode(page, mock, address);
      await way.click();
      await expect(heading(page, "ログイン")).toBeVisible();
      await fillLogin(page, "B");
      await account(page, "B").click();
      await page.getByRole("menuitem", { name: "ログアウト" }).click();
      await expect(heading(page, "ログイン")).toBeVisible();
      await page.goBack();
      await isAtTheStart(titles.address);
    }
  }

  // Somebody who was logged in all the time.
  await fillLoginAt(page, "/", "B");
  await start("/forgot", emailOf("C"));
  await enterCode(page, mock, emailOf("C"));
  await inBar(page, "ホームに戻る").click();
  await expect(heading(page, "ホーム")).toBeVisible();
  await page.goBack();
  await isAtTheStart(steps.forgot.address);

  // In a new tab it opens beside this one, which goes on.
  await start("/forgot", emailOf("D"));
  const [other] = await Promise.all([
    page.context().waitForEvent("page"),
    inBar(page, "ホームに戻る").click({ modifiers: ["ControlOrMeta"] }),
  ]);
  await other.close();
  await page.reload();
  await expect(heading(page, steps.forgot.code)).toBeVisible();

  // Some browsers keep the whole page in memory and show it again as it was.
  await enterCode(page, mock, emailOf("D"));
  await page.route(/\/$/, (route) => route.fulfill({ status: 204 }));
  await inBar(page, "ホームに戻る").click();
  await expect(newPassword(page)).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true })));
  await isAtTheStart(steps.forgot.address);
});

test("a registration link lets in somebody who opens it, and as many as it is for", async ({ person, mock }) => {
  const { url } = mock.registering.makeLink(accountOf(mock, "A"), 1);
  const page = await person();
  await page.goto(url);
  // It has come along, so nothing asks for it.
  await expect(email(page)).toBeFocused();
  await expect(linkField(page)).toHaveCount(0);
  await sendCodeTo(page, newcomer);
  await enterCode(page, mock, newcomer);
  expect(aboutLinks(mock)).toEqual([[0, 1]]);
  await finishRegistering(page);
  await expect(heading(page, "ホーム")).toBeVisible();
  expect(aboutLinks(mock)).toEqual([]);

  const late = await person();
  await late.goto(url);
  await expect(heading(late, "この登録用リンクは使えません")).toBeFocused();
  await expect(late.getByText("期限が切れたか、使える人数に達したか、取り消されています。")).toBeVisible();
  await expect(email(late)).toHaveCount(0);
  expect(await violations(late)).toEqual([]);
});

test("a registration link that ends on the way is told at each step", async ({ person, mock }) => {
  const admin = accountOf(mock, "A");
  const make = () => mock.registering.makeLink(admin, 10);
  const page = await person();
  const first = make();
  await page.goto(first.url);
  await expect(email(page)).toBeVisible();
  mock.registering.endLink(first.link.id);
  await email(page).fill(newcomer);
  await button(page, "確認コードを送る").click();
  await expect(heading(page, "この登録用リンクは使えません")).toBeVisible();

  const second = make();
  await page.goto(second.url);
  await sendCodeTo(page, newcomer);
  await enterCode(page, mock, newcomer);
  mock.registering.endLink(second.link.id);
  await finishRegistering(page);
  const gone = "登録用リンクが途中で使えなくなりました。送ってくれた人に確認してください。";
  await expect(alert(page)).toHaveText(gone);
  // The answer has another code where the address decides.
  Object.assign(mock.registering, { who: "domains", domains: ["other.example.com"] });
  const answer = page.waitForResponse("**/api/registrations/finish");
  await button(page, "登録してログイン").click();
  expect(await (await answer).json()).toMatchObject({ code: "address_not_allowed" });
  await expect(alert(page)).toHaveText(gone);
  expect(mock.accounts.withAddress(newcomer)).toBeUndefined();
});

test("where a link is needed there is a field for it, which says what is wrong with one", async ({ person, mock }) => {
  const page = await person();
  await page.goto("/register");
  await expect(linkField(page)).toBeFocused();
  await expect(page.getByText("登録用リンクは、このサーバーの管理者から受け取ってください。")).toBeVisible();
  const send = button(page, "確認コードを送る");
  await email(page).fill(newcomer);
  await send.click();
  expect(await linkField(page).evaluate((input: HTMLInputElement) => input.validationMessage)).toBe("入力してください。");

  await linkField(page).fill("https://meet.example/join/0123456789abcdef");
  await send.click();
  await expect(alert(page)).toHaveText(
    "これは登録用リンクではありません。「/register#」が入ったリンクを貼り付けてください。",
  );
  await expect(linkField(page)).toBeFocused();
  await expect(linkField(page)).toHaveAttribute("aria-invalid", "true");

  const { link: made, url } = mock.registering.makeLink(accountOf(mock, "A"), 10);
  mock.registering.endLink(made.id);
  await linkField(page).fill(url);
  await send.click();
  await expect(alert(page)).toHaveText(
    "この登録用リンクは使えません。期限が切れたか、使える人数に達したか、取り消されています。送ってくれた人に確認してください。",
  );
  await expect(linkField(page)).toBeFocused();
  expect(mock.registering.mails).toEqual([]);
  expect(await violations(page)).toEqual([]);

  const working = mock.registering.makeLink(accountOf(mock, "A"), 10).url;
  await linkField(page).fill(` ${working} `);
  await sendCodeTo(page, newcomer);
  await button(page, "別のメールアドレスにする").click();
  await expect(linkField(page)).toHaveValue(` ${working} `);
  await expect(email(page)).toHaveValue(newcomer);
  expect((await traces(page))[0]).toBe("/register");
  const second = "h@example.com";
  await sendCodeTo(page, second);
  await enterCode(page, mock, second);
  await finishRegistering(page);
  await expect(heading(page, "ホーム")).toBeVisible();
  expect(aboutLinks(mock)).toEqual([[1, 10]]);
});

test("an address of another domain is refused, and gets in with a link", async ({ person, mock }) => {
  Object.assign(mock.registering, { who: "domains", domains: ["example.com"] });
  const page = await person();
  await page.goto("/register");
  await expect(email(page)).toBeFocused();
  await expect(linkField(page)).toHaveCount(0);
  await email(page).fill("g@other.example.com");
  await button(page, "確認コードを送る").click();
  await expect(alert(page)).toHaveText(
    "このメールアドレスでは登録できません。登録用リンクを受け取っているときは、そのリンクを貼り付けてください。",
  );
  await expect(email(page)).toBeFocused();
  // The field is there now, and stays empty for whoever has only mistyped the address.
  await expect(linkField(page)).toBeVisible();
  await sendCodeTo(page, newcomer);
  await button(page, "別のメールアドレスにする").click();
  await linkField(page).fill(mock.registering.makeLink(accountOf(mock, "A"), 1).url);
  await sendCodeTo(page, "g@other.example.com");
  await enterCode(page, mock, "g@other.example.com");
  await finishRegistering(page);
  await expect(heading(page, "ホーム")).toBeVisible();
  expect(mock.accounts.withAddress("g@other.example.com")).toBeDefined();
});

test("a server that has begun to ask for a link says so, at the first step and at the last", async ({ person, mock }) => {
  const needed = "登録には登録用リンクが要ります。受け取ったリンクを貼り付けてください。";
  mock.registering.who = "anybody";
  const page = await person();
  await page.goto("/register");
  await expect(linkField(page)).toHaveCount(0);
  mock.registering.who = "link";
  await email(page).fill(newcomer);
  await button(page, "確認コードを送る").click();
  await expect(alert(page)).toHaveText(needed);
  await expect(linkField(page)).toBeFocused();

  mock.registering.who = "anybody";
  await page.reload();
  await sendCodeTo(page, newcomer);
  await enterCode(page, mock, newcomer);
  mock.registering.who = "link";
  await finishRegistering(page);
  await expect(heading(page, "アカウントを作る")).toBeVisible();
  await expect(alert(page)).toHaveText(needed);
  await expect(linkField(page)).toBeVisible();
  await expect(email(page)).toHaveValue(newcomer);
  expect(mock.accounts.withAddress(newcomer)).toBeUndefined();
});

test("a server that takes nobody says so instead of asking, also once somebody has begun", async ({ person, mock }) => {
  const closed = (page: Page) => heading(page, "新しい登録は受け付けていません");
  const { url } = mock.registering.makeLink(accountOf(mock, "A"), 10);
  mock.registering.who = "nobody";
  const page = await person();
  await page.goto("/register");
  await expect(closed(page)).toBeFocused();
  await expect(email(page)).toHaveCount(0);
  await expect(page.getByText(/^問い合わせ先/)).toHaveCount(0);
  mock.registering.contact = "admin@example.com";
  await page.goto(url);
  await expect(closed(page)).toBeVisible();
  await expect(page.getByText("問い合わせ先：admin@example.com")).toBeVisible();
  expect(await violations(page)).toEqual([]);
  await link(page, "ログイン").click();
  await expect(heading(page, "ログイン")).toBeVisible();

  mock.registering.who = "anybody";
  await page.goto("/register");
  await email(page).fill(newcomer);
  mock.registering.who = "nobody";
  await button(page, "確認コードを送る").click();
  await expect(closed(page)).toBeVisible();

  mock.registering.who = "anybody";
  await page.reload();
  await sendCodeTo(page, newcomer);
  await enterCode(page, mock, newcomer);
  mock.registering.who = "nobody";
  await finishRegistering(page);
  await expect(closed(page)).toBeVisible();
  expect(mock.accounts.withAddress(newcomer)).toBeUndefined();
});

test("a server without mail asks for no code, and says that nothing is checked", async ({ person, mock }) => {
  mock.registering.mail = false;
  const page = await person();
  await page.goto(mock.registering.makeLink(accountOf(mock, "A"), 10).url);
  await expect(page.getByText("ログインに使います。このサーバーはメールを送れないため、確認はありません。")).toBeVisible();
  const next = button(page, "次へ");
  await email(page).fill(newcomer);
  for (const [seconds, wait] of [[60, "1分ほど待ってから"], [3600, "1時間ほど待ってから"], [86_400, "明日"]] as const) {
    mock.registering.tooOften = seconds;
    await next.click();
    await expect(alert(page)).toHaveText(`短い間に続いたため、今は受け付けていません。${wait}、もう一度お試しください。`);
  }
  mock.registering.tooOften = null;
  await next.click();
  await expect(heading(page, "名前とパスワードを決める")).toBeVisible();
  await finishRegistering(page);
  await expect(heading(page, "ホーム")).toBeVisible();
  expect(mock.registering.mails).toEqual([]);
  expect(mock.accounts.withAddress(newcomer)).toMatchObject({ email_proven: false });

  // Nobody has to have come with the link.
  const other = await person();
  await other.goto("/register");
  await expect(linkField(other)).toBeFocused();
});

test("without mail an address that has an account leads back to the field for it", async ({ person, mock }) => {
  mock.registering.mail = false;
  const { url } = mock.registering.makeLink(accountOf(mock, "A"), 10);
  const page = await person();
  const next = button(page, "次へ");
  // With the link in the address, and with one that stands in a field above it.
  for (const [address, typed, name] of [[url, null, newcomer], ["/register", url, "h@example.com"]] as const) {
    await page.goto(address);
    if (typed) await linkField(page).fill(typed);
    await email(page).fill(emailOf("B"));
    await next.click();
    await expect(heading(page, "名前とパスワードを決める")).toBeVisible();
    await finishRegistering(page);
    await expect(heading(page, "アカウントを作る")).toBeVisible();
    await expect(alert(page)).toHaveText("このメールアドレスのアカウントはもうあります。ログインしてください。");
    await expect(email(page)).toHaveValue(emailOf("B"));
    await expect(email(page)).toBeFocused();
    await expect(email(page)).toHaveAttribute("aria-invalid", "true");
    if (typed) await expect(linkField(page)).toHaveValue(typed);
    expect(await violations(page)).toEqual([]);
    await email(page).fill(name);
    await next.click();
    await finishRegistering(page);
    await expect(heading(page, "ホーム")).toBeVisible();
    await button(page, "アカウント：参加者G").click();
    await page.getByRole("menuitem", { name: "ログアウト" }).click();
    await expect(heading(page, "ログイン")).toBeVisible();
  }
  // Nor does a reload lead to the last step again.
  await page.goto(url);
  await email(page).fill(emailOf("B"));
  await next.click();
  await finishRegistering(page);
  await expect(alert(page)).toBeVisible();
  await page.reload();
  await expect(heading(page, "アカウントを作る")).toBeVisible();
});

for (const [path, titles] of Object.entries(steps)) {
  test(`what is wrong with an address, or with sending a mail to it, is said on the page /${path}`, async ({ person, mock }) => {
    mock.registering.who = "anybody";
    const page = await person();
    await page.goto(`/${path}`);
    const send = button(page, "確認コードを送る");
    await expect(email(page)).toBeFocused();
    await send.click();
    expect(await email(page).evaluate((input: HTMLInputElement) => input.validationMessage)).toBe("入力してください。");
    const asked: string[] = [];
    page.on("request", (request) => request.method() === "POST" && asked.push(request.url()));
    const wrong = "メールアドレスが正しくありません。入力を見直してください。";
    for (const [address, problem] of [
      ["g.example.com", wrong],
      ["g@", wrong],
      ["参加者g@example.com", "このメールアドレスには送れません。@ の前が半角の英数字と記号のアドレスを使ってください。"],
    ] as const) {
      await email(page).fill(address);
      await send.click();
      await expect(alert(page), address).toHaveText(problem);
      await expect(email(page)).toBeFocused();
      await expect(email(page)).toHaveAttribute("aria-invalid", "true");
    }
    expect(asked).toEqual([]);
    // This one only the server knows.
    await email(page).fill("g@example");
    await send.click();
    await expect(alert(page)).toHaveText(wrong);
    await expect(email(page)).toHaveAttribute("aria-invalid", "true");
    expect(await violations(page)).toEqual([]);

    await email(page).fill(newcomer);
    for (const [wait, seconds] of [["minute", 60], ["hour", 3600], ["day", 86_400]] as const) {
      mock.registering.tooOften = seconds;
      await send.click();
      await expect(alert(page)).toHaveText(overAnswers[wait]);
    }
    mock.registering.tooOften = null;
    mock.registering.mailAway = true;
    await send.click();
    await expect(alert(page)).toHaveText(/^サーバーが今メールを送れません。/);
    mock.registering.mailAway = false;
    await mock.closeApi();
    try {
      await send.click();
      await expect(alert(page)).toHaveText(/^サーバーに接続できません。/);
    } finally {
      await mock.listenApi();
    }
    expect(mock.registering.mails).toEqual([]);
    await expect(heading(page, titles.address)).toBeVisible();
    await sendCodeTo(page, newcomer);
  });

  test(`a wrong code, too many of them, another one and another address, on the page /${path}`, async ({ person, mock }) => {
    mock.registering.who = "anybody";
    const address = path === "register" ? newcomer : emailOf("B");
    const page = await person();
    await page.goto(`/${path}`);
    await sendCodeTo(page, address);
    const right = mock.registering.codeFor(address);
    const wrong = right === "00000000" ? "11111111" : "00000000";
    const next = button(page, "次へ");
    const again = button(page, "もう一度送る");
    await code(page).fill("1234 567");
    // The second time the same thing is wrong.
    for (let i = 0; i < 2; i++) {
      await next.click();
      await expect(alert(page)).toHaveText("確認コードは8桁の数字です。");
      await expect(code(page)).toBeFocused();
    }
    const isOver = /^間違いが続いたため、この確認コードは使えなくなりました。/;
    for (let i = 1; i <= 5; i++) {
      await code(page).fill(wrong);
      const answer = page.waitForResponse("**/api/proofs/code");
      await next.click();
      await answer;
      await expect(alert(page)).toHaveText(i < 5 ? /^確認コードが違います。/ : isOver);
    }
    // Now even the right one is of no use.
    await code(page).fill(right);
    const answer = page.waitForResponse("**/api/proofs/code");
    await next.click();
    expect((await answer).status()).toBe(410);
    await expect(alert(page)).toHaveText(isOver);
    expect(await violations(page)).toEqual([]);

    await expect(again).toBeDisabled();
    mock.putForward(61_000);
    await letTimePass(page, 1.1);
    await page.reload();
    await again.click();
    await expect(page.getByRole("status")).toHaveText("もう一度送りました。前の確認コードは使えません。");
    await expect(code(page)).toBeFocused();
    await expect(again).toBeDisabled();
    const second = mock.registering.codeFor(address);
    expect(mock.registering.mails).toHaveLength(2);
    if (second !== right) {
      await code(page).fill(right);
      await next.click();
      await expect(alert(page)).toHaveText(/^確認コードが違います。/);
    }

    // To another address and back.
    await button(page, "別のメールアドレスにする").click();
    await expect(heading(page, titles.address)).toBeVisible();
    await expect(email(page)).toBeFocused();
    await expect(email(page)).toHaveValue(address);
    await expect(alert(page)).toHaveCount(0);
    const other = path === "register" ? "h@example.com" : emailOf("C");
    await sendCodeTo(page, other);
    await expect(page.getByText(other)).toBeVisible();
    await enterCode(page, mock, other);
    await expect(heading(page, titles.password)).toBeVisible();
  });

  test(`whoever comes back too late begins anew, on the page /${path}`, async ({ person, mock }) => {
    mock.registering.who = "anybody";
    const address = path === "register" ? newcomer : emailOf("B");
    const page = await person();
    await page.goto(`/${path}`);
    const isAtTheStart = async () => {
      await expect(heading(page, titles.address)).toBeVisible();
      await expect(alert(page)).toHaveText(tooLate);
      await expect(email(page)).toHaveValue(address);
      await expect(email(page)).toBeFocused();
    };
    // At the code, when asking for another one, and at the password.
    await sendCodeTo(page, address);
    const digits = mock.registering.codeFor(address);
    mock.putForward(31 * 60_000);
    await code(page).fill(digits);
    await button(page, "次へ").click();
    await isAtTheStart();

    await sendCodeTo(page, address);
    mock.putForward(31 * 60_000);
    await letTimePass(page, 31);
    await page.reload();
    await button(page, "もう一度送る").click();
    await isAtTheStart();

    await sendCodeTo(page, address);
    await enterCode(page, mock, address);
    mock.putForward(31 * 60_000);
    if (path === "register") await finishRegistering(page);
    else {
      await newPassword(page).fill(newcomersPassword);
      await button(page, "設定してログイン").click();
    }
    await isAtTheStart();
    await page.reload();
    await expect(heading(page, titles.address)).toBeVisible();
    await expect(alert(page)).toHaveCount(0);
  });
}

test("a code that was entered already goes on, however often it is sent", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const page = await person();
  await page.goto("/register");
  await sendCodeTo(page, newcomer);
  // The answer gets lost on the way.
  await page.route("**/api/proofs/code", async (route) => {
    await route.fetch();
    await route.abort();
  });
  await code(page).fill(mock.registering.codeFor(newcomer));
  await button(page, "次へ").click();
  await expect(alert(page)).toHaveText(/^サーバーに接続できません。/);
  await page.unroute("**/api/proofs/code");
  mock.putForward(61_000);
  await letTimePass(page, 1.1);
  await page.reload();
  await button(page, "もう一度送る").click();
  await expect(heading(page, "名前とパスワードを決める")).toBeVisible();
  expect(mock.registering.mails).toHaveLength(1);
});

test("what is wrong with the last step is said, and nothing has to be typed again", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const page = await person();
  await page.goto("/register");
  await sendCodeTo(page, newcomer);
  await enterCode(page, mock, newcomer);
  await expect(page.getByText("15文字以上。関係のない言葉をいくつか並べると、覚えやすく、推測されにくくなります。")).toBeVisible();
  await expect(page.getByText("ほかの人にも表示されます。")).toBeVisible();
  const name = page.getByLabel("名前", { exact: true });
  const finish = button(page, "登録してログイン");
  await finish.click();
  await expect(name).toBeFocused();
  for (const [typed, problem] of [
    ["too short", "パスワードは15文字以上にしてください。"],
    ["aaaaaaaaaaaaaaaaaaaa", /^このパスワードは推測されやすいため使えません。/],
  ] as const) {
    await finishRegistering(page, "参加者G", typed);
    await expect(alert(page)).toHaveText(problem);
    await expect(password(page)).toBeFocused();
    await expect(password(page)).toHaveAttribute("aria-invalid", "true");
    await expect(name).toHaveValue("参加者G");
    expect(await violations(page)).toEqual([]);
  }
  mock.registering.busy = true;
  await finishRegistering(page);
  await expect(alert(page)).toHaveText("サーバーが混み合っています。1分ほど待ってから、もう一度お試しください。");
  mock.registering.busy = false;
  // Somebody else has had the same address proven in the meantime.
  const other = mock.accounts.add(newcomer, "参加者F", { email_proven: true });
  await finish.click();
  await expect(alert(page)).toHaveText("このメールアドレスのアカウントはもうあります。ログインしてください。");
  await expect(password(page)).toHaveValue(newcomersPassword);
  Object.assign(other, { email: "h@example.com" });
  await finish.click();
  await expect(heading(page, "ホーム")).toBeVisible();
});

test("neither page tells a stranger whether an address has an account", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const page = await person();
  for (const [address, sent] of [
    ["/register", (email: string) => `${email} にメールを送りました。メールにある8桁の確認コードを入力してください。`],
    ["/forgot", (email: string) => `${email} のアカウントがあれば、メールを送りました。メールにある8桁の確認コードを入力してください。`],
  ] as const) {
    const seen: string[] = [];
    for (const email of [emailOf("B"), newcomer]) {
      await page.goto("/");
      await page.goto(address);
      await sendCodeTo(page, email);
      const main = page.getByRole("main");
      await expect(main.getByText(sent(email))).toBeVisible();
      await code(page).fill("0000 0000");
      await button(page, "次へ").click();
      await expect(alert(page)).toHaveText(/^確認コードが違います。/);
      seen.push((await main.innerText()).replaceAll(email, "…"));
    }
    expect(seen[0]).toBe(seen[1]);
  }
  expect(mock.registering.mails.map(({ to, about }) => [to, about])).toEqual([
    [emailOf("B"), "account-exists"],
    [newcomer, "register"],
    [emailOf("B"), "reset"],
  ]);
});

test("whoever has forgotten the password sets another one, and all other devices are logged out", async ({ person, mock }) => {
  const device = await person("B");
  await device.goto("/settings");
  await expect(heading(device, "設定")).toBeVisible();
  const page = await person();
  const other = await page.context().newPage();
  await other.goto("/settings");
  await expect(heading(other, "ログイン")).toBeVisible();
  await page.goto("/settings");
  await email(page).fill(emailOf("B"));
  await link(page, "パスワードを忘れた方はこちら").click();
  await expect(heading(page, "パスワードの再設定")).toBeVisible();
  await expect(email(page)).toBeFocused();
  await expect(email(page)).toHaveValue(emailOf("B"));
  await email(page).press("Enter");
  await expect(code(page)).toBeFocused();
  await enterCode(page, mock, emailOf("B"));

  await expect(heading(page, "新しいパスワードを決める")).toBeVisible();
  await expect(newPassword(page)).toBeFocused();
  await expect(page.getByText(emailOf("B"), { exact: true })).toBeVisible();
  await expect(page.getByText("設定すると、ほかの端末でのログインは終了します。")).toBeVisible();
  expect(await traces(page)).toEqual(["/forgot", 0, 0]);
  const set = button(page, "設定してログイン");
  for (const [typed, problem] of [
    ["too short", "パスワードは15文字以上にしてください。"],
    ["aaaaaaaaaaaaaaaaaaaa", /^このパスワードは推測されやすいため使えません。/],
  ] as const) {
    await newPassword(page).fill(typed);
    await set.click();
    await expect(alert(page)).toHaveText(problem);
    await expect(newPassword(page)).toBeFocused();
  }
  expect(await violations(page)).toEqual([]);
  mock.registering.busy = true;
  await newPassword(page).fill(newcomersPassword);
  await set.click();
  await expect(alert(page)).toHaveText("サーバーが混み合っています。1分ほど待ってから、もう一度お試しください。");
  mock.registering.busy = false;
  await newPassword(page).press("Enter");

  await expect(heading(page, "設定")).toBeVisible();
  await expect(page.getByLabel("名前", { exact: true })).toHaveValue(nameOf("B"));
  await expect(heading(other, "設定")).toBeVisible();
  await page.goBack();
  await expect(heading(page, "設定")).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify(history.state) ?? "")).not.toMatch(/proof|@/);
  await device.reload();
  await expect(heading(device, "ログイン")).toBeVisible();
  await fillLogin(device, "B");
  await expect(alert(device)).toHaveText("メールアドレスかパスワードが違います。");
  await password(device).fill(newcomersPassword);
  await password(device).press("Enter");
  await expect(heading(device, "設定")).toBeVisible();
});

test("a new password that was begun is over once somebody logs in to the account, or out of it", async ({ person, mock }) => {
  const page = await person();
  const device = await person();
  const begin = async () => {
    mock.putForward(61_000);
    await page.goto("/forgot");
    await sendCodeTo(page, emailOf("B"));
    await enterCode(page, mock, emailOf("B"));
  };
  const isOver = async () => {
    await newPassword(page).fill(newcomersPassword);
    await button(page, "設定してログイン").click();
    await expect(heading(page, steps.forgot.address)).toBeVisible();
    await expect(alert(page)).toHaveText(tooLate);
  };
  await begin();
  await fillLoginAt(device, "/", "B");
  await isOver();
  await begin();
  await account(device, "B").click();
  await device.getByRole("menuitem", { name: "ログアウト" }).click();
  await expect(heading(device, "ログイン")).toBeVisible();
  await isOver();
  // The password is still the one from before.
  await fillLoginAt(device, "/", "B");
});

test("a server without mail says whom to ask for a new password", async ({ person, mock }) => {
  mock.registering.mail = false;
  const page = await person();
  await page.goto("/settings");
  await link(page, "パスワードを忘れた方はこちら").click();
  await expect(heading(page, "ここからは再設定できません")).toBeFocused();
  await expect(email(page)).toHaveCount(0);
  await expect(page.getByText(/^問い合わせ先/)).toHaveCount(0);
  mock.registering.contact = "admin@example.com";
  await page.reload();
  await expect(page.getByText("問い合わせ先：admin@example.com")).toBeVisible();
  expect(await violations(page)).toEqual([]);
  await link(page, "ログイン").click();
  await expect(heading(page, "ログイン")).toBeVisible();
  expect(new URL(page.url()).pathname).toBe("/settings");
});

test("whoever is logged in already is told that the new login takes its place", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const page = await person("A");
  const replaced = `${nameOf("A")}さんでログイン中です。最後まで進むと、この端末のログインは新しいものに替わります。`;
  for (const address of ["/register", "/forgot"]) {
    await page.goto(address);
    await expect(page.getByText(replaced)).toBeVisible();
    await expect(inBar(page, "ログイン")).toHaveCount(0);
    await expect(inBar(page, "ホームに戻る")).toHaveAttribute("href", "/");
    expect(await violations(page)).toEqual([]);
  }
  await sendCodeTo(page, emailOf("B"));
  await expect(page.getByText(replaced)).toBeVisible();
  await enterCode(page, mock, emailOf("B"));
  await expect(page.getByText(replaced)).toBeVisible();
  await newPassword(page).fill(newcomersPassword);
  await button(page, "設定してログイン").click();
  await expect(heading(page, "ホーム")).toBeVisible();
  await expect(account(page, "B")).toBeVisible();

  // A login in another tab counts here at once.
  await page.goto("/register");
  await expect(page.getByText(`${nameOf("B")}さんでログイン中です。`)).toBeVisible();
  const other = await page.context().newPage();
  await other.goto("/");
  await account(other, "B").click();
  await other.getByRole("menuitem", { name: "ログアウト" }).click();
  await expect(inBar(page, "ログイン")).toBeVisible();
  await expect(page.getByText(/さんでログイン中です。/)).toHaveCount(0);
});

test("a server that is away is told before the first step, and the page goes on where it was", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const page = await person();
  await page.goto("/register");
  await sendCodeTo(page, newcomer);
  await mock.closeApi();
  try {
    await page.reload();
    await expect(heading(page, "読み込めませんでした")).toBeFocused();
    await expect(alert(page)).toHaveText(/^サーバーに接続できません。/);
  } finally {
    await mock.listenApi();
  }
  await button(page, "再読み込み").click();
  await expect(heading(page, "確認コードを入力")).toBeVisible();
});
