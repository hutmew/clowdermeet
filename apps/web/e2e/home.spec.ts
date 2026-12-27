// The dashboard, creating a meeting, and what the host and the co-hosts can change about it afterwards.
import type { Page } from "@playwright/test";
import {
  chooseRecording,
  createRoom,
  expect,
  join,
  nameOf,
  recordingMark,
  test,
  type Letter,
} from "./fixtures";

const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const link = (page: Page, name: string) => page.getByRole("link", { name, exact: true });
const alert = (page: Page) => page.getByRole("alert");
const radio = (page: Page, name: string) => page.getByRole("radio", { name, exact: true });
/** On the dashboard. */
const row = (page: Page, title: string) =>
  page.getByRole("region", { name: "ミーティング" }).getByRole("listitem").filter({ hasText: title });
const linkField = (page: Page) => page.getByRole("textbox", { name: "招待リンク", exact: true });
const clipboard = (page: Page) => page.evaluate(() => navigator.clipboard.readText());
/** The people on the list of a meeting. */
const invited = (page: Page) => page.getByRole("list", { name: /招待する人/ }).getByRole("listitem");
const coHostBox = (page: Page, letter: Letter) =>
  page.getByRole("checkbox", { name: `${nameOf(letter)}さん：共同ホスト`, exact: true });
const invite = (page: Page, letter: Letter) =>
  page.getByRole("combobox", { name: "追加する人を選ぶ" }).selectOption({ label: nameOf(letter) });
/** What the browser says at a field that is not filled in. */
const complaint = (page: Page, label: string) =>
  page.getByLabel(label, { exact: true }).evaluate((input: HTMLInputElement) => input.validationMessage);

const list = /\/api\/rooms\?/;

// The dashboard

test("the dashboard says that there is nothing yet, and leads to a new meeting", async ({ person }) => {
  const page = await person("A");
  let goOn = () => {};
  const held = new Promise<void>((resume) => (goOn = resume));
  await page.route(list, async (route) => {
    await held;
    await route.continue();
  });
  await page.goto("/");
  await expect(heading(page, "ホーム")).toBeFocused();
  await expect(page.getByRole("status")).toHaveText("ミーティングを読み込んでいます…");
  goOn();
  await expect(page.getByRole("status")).toHaveText(
    "まだミーティングはありません。「新しいミーティング」から始めるか、招待リンクで参加してください。",
  );
  await link(page, "新しいミーティング").click();
  await expect(heading(page, "ミーティングを作成")).toBeVisible();
});

test("a server that is away is told, and what was there stays", async ({ person }) => {
  const page = await person("A");
  await createRoom(page);
  await page.route(list, (route) => route.abort());
  await page.goto("/");
  await expect(alert(page)).toContainText("ミーティングを取得できませんでした。");
  await page.unroute(list);
  await button(page, "再読み込み").press("Enter");
  await expect(row(page, "テスト放送")).toBeVisible();
  await expect(alert(page)).toHaveCount(0);
  await expect(page.getByRole("heading", { level: 2, name: "ミーティング" })).toBeFocused();

  await page.route(list, (route) => route.abort());
  await expect(alert(page)).toHaveText(
    "サーバーに接続できません。表示は最新ではない可能性があります。自動でもう一度試します。",
    { timeout: 15_000 },
  );
  await expect(row(page, "テスト放送")).toBeVisible();
  await page.unroute(list);
  await expect(alert(page)).toHaveCount(0, { timeout: 15_000 });
});

test("the meeting used last is on top, and the rest is there with a press", async ({ person }) => {
  const page = await person("A");
  const first = await createRoom(page, { title: "会議1", coHosts: [] });
  for (let i = 2; i <= 21; i++) await createRoom(page, { title: `会議${i}`, coHosts: [] });
  await page.goto("/");
  const titles = page.getByRole("region", { name: "ミーティング" }).locator("li .title");
  await expect(titles).toHaveCount(20);
  await expect(titles.first()).toHaveText("会議21");
  await button(page, "さらに表示").click();
  await expect(titles).toHaveCount(21);
  await expect(titles.last()).toHaveText("会議1");
  await expect(button(page, "さらに表示")).toHaveCount(0);
  // The keyboard goes on with the first of those that have come.
  await expect(link(page, "会議1に参加する")).toBeFocused();

  // Used by somebody, and not by the one who looks.
  await join(await person(), first, "参加者E");
  await expect(titles.first()).toHaveText("会議1", { timeout: 15_000 });
});

test("everybody finds the meetings they belong to, with what they may do", async ({ person }) => {
  const host = await person("A");
  const people = { B: await person("B"), C: await person("C"), D: await person("D") };
  for (const page of Object.values(people)) await page.goto("/");
  await createRoom(host, { title: "限定", coHosts: ["B"], invited: ["C"] });
  await createRoom(host, { title: "公開", coHosts: ["B"], invited: ["C"], access: "everyone" });
  await host.goto("/");

  const actions = (page: Page, title: string) =>
    row(page, title)
      .getByRole("button")
      .or(row(page, title).getByRole("link"))
      .evaluateAll((all) => all.map((one) => one.getAttribute("aria-label")));
  const all = (title: string) =>
    [`${title}に参加する`, `${title}の録画一覧`, `${title}の招待リンクをコピー`, `${title}の設定`];
  const date = "\\d+月\\d+日\\s\\d+:\\d\\d";
  await expect(row(host, "限定")).toContainText(new RegExp(`ホスト・${date}`));
  expect(await actions(host, "限定")).toEqual(all("限定"));

  // Within one round, without a reload.
  await expect(row(people.B, "限定")).toContainText(new RegExp(`ホスト：参加者A・共同ホスト・${date}`), { timeout: 15_000 });
  expect(await actions(people.B, "限定")).toEqual(all("限定"));
  await expect(row(people.C, "限定")).toContainText(new RegExp(`ホスト：参加者A・招待メンバー・${date}`), { timeout: 15_000 });
  expect(await actions(people.C, "限定")).toEqual(all("限定").slice(0, 1));
  expect(await actions(people.C, "公開")).toEqual(all("公開").slice(0, 2));

  await people.D.reload();
  await expect(people.D.getByText(/^まだミーティングはありません。/)).toBeVisible();
});

test("a call and those who ask to come in appear by themselves, and lead to the page before the call", async ({ person }) => {
  const host = await person("A");
  const url = await createRoom(host, { guestEntry: "ask" });
  await host.goto("/");
  await expect(row(host, "テスト放送")).toBeVisible();
  await expect(row(host, "テスト放送").getByText(/通話中|リクエスト/)).toHaveCount(0);

  await join(await person("B"), url, "相方");
  const guest = await person();
  const requests = url.replace("/join/", "/api/invites/") + "/requests";
  expect((await guest.request.post(requests, { data: { display_name: "参加者E" } })).status()).toBe(200);
  await expect(row(host, "テスト放送").getByText("通話中 1人")).toBeVisible({ timeout: 15_000 });
  await expect(row(host, "テスト放送").getByText("リクエスト 1件")).toBeVisible();
  await expect(row(host, "テスト放送")).toContainText("参加のリクエストには、参加すると答えられます。");
  // It is not for the page to say who that is.
  await expect(host.getByText("参加者E")).toHaveCount(0);

  await link(host, "テスト放送に参加する").click();
  await expect(heading(host, "テスト放送")).toBeVisible();
  await expect(host.locator("form").getByText("ホスト", { exact: true })).toBeVisible();
});

test("joining by a link that somebody has sent, also of another server", async ({ person }) => {
  const page = await person("C");
  const url = await createRoom(await person("A"));
  await page.goto("/");
  await linkField(page).fill("https://meet.example/");
  await button(page, "参加する").click();
  await expect(alert(page)).toHaveText("招待リンクが無効です。送信者に確認してください。");
  await linkField(page).fill(` ${url} `);
  await expect(alert(page)).toHaveCount(0);
  await linkField(page).press("Enter");
  await expect(heading(page, "テスト放送")).toBeVisible();

  const elsewhere = `https://meet.example/join/${"0123456789abcdef".repeat(4)}`;
  await page.route("https://meet.example/**", (route) =>
    route.fulfill({ contentType: "text/html", body: "<h1>another server</h1>" }),
  );
  await page.goto("/");
  await linkField(page).fill(elsewhere);
  await button(page, "参加する").click();
  await expect(page.getByRole("heading", { name: "another server" })).toBeVisible();
  expect(page.url()).toBe(elsewhere);
});

test("a link is copied on the dashboard, or is there to copy by hand", async ({ person }) => {
  const page = await person("A");
  const url = await createRoom(page);
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.goto("/");
  await button(page, "テスト放送の招待リンクをコピー").click();
  await expect(page.getByText("リンクをコピーしました")).toBeVisible();
  expect(await clipboard(page)).toBe(url);
  await expect(page.getByRole("textbox", { name: "テスト放送の招待リンク" })).toHaveCount(0);

  await page.evaluate(() => {
    navigator.clipboard.writeText = () => Promise.reject(new DOMException("no", "NotAllowedError"));
  });
  await button(page, "テスト放送の招待リンクをコピー").first().press("Enter");
  await expect(page.getByText("選択したリンクを手動でコピーしてください。")).toBeVisible();
  const byHand = page.getByRole("textbox", { name: "テスト放送の招待リンク" });
  await expect(byHand).toHaveValue(url);
  await expect(byHand).toBeFocused();
  expect(await page.evaluate(() => getSelection()?.toString())).toBe(url);
});

// Creating

test("a meeting is made with its people, found again, and entered", async ({ person }) => {
  const host = await person("A");
  await host.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await host.goto("/new");
  const title = host.getByLabel("ミーティング名");
  await expect(title).toHaveValue("参加者Aさんのミーティング");
  await expect(title).toBeFocused();
  // All of it is selected, so typing replaces it.
  await host.keyboard.type("定例");
  await expect(title).toHaveValue("定例");
  await expect(radio(host, "リクエスト")).toBeChecked();
  await expect(radio(host, "ホストと共同ホストのみ")).toBeChecked();
  await expect(host.getByText("0 / 100")).toBeVisible();
  for (const letter of ["B", "C", "D"] as const) await invite(host, letter);
  await coHostBox(host, "B").check();
  await button(host, "参加者Dさんを外す").click();
  await expect(invited(host)).toHaveCount(2);
  await expect(host.getByText("2 / 100")).toBeVisible();
  await button(host, "作成する").click();

  await expect(heading(host, "定例")).toBeFocused();
  await expect(host.getByText("ミーティングを作成しました。招待リンクを送って、参加してください。")).toBeVisible();
  // The mark is for this page only, and nobody comes back to the form that has been sent.
  expect(new URL(host.url()).hash).toBe("");
  await button(host, "招待リンクをコピー").click();
  await expect(host.getByText("リンクをコピーしました")).toBeVisible();
  const url = await linkField(host).inputValue();
  expect(await clipboard(host)).toBe(url);
  await host.reload();
  await expect(heading(host, "定例")).toBeVisible();
  await expect(host.getByText(/^ミーティングを作成しました/)).toHaveCount(0);

  const later = await host.context().newPage();
  await host.close();
  await later.goto("/");
  await link(later, "定例の設定").click();
  await expect(later.getByText(/^ミーティングを作成しました/)).toHaveCount(0);
  await expect(invited(later)).toHaveCount(2);
  await expect(coHostBox(later, "B")).toBeChecked();
  await expect(coHostBox(later, "C")).not.toBeChecked();
  await link(later, "参加する").click();
  await later.getByLabel("表示名").fill("司会");
  await button(later, "参加する").click();
  await expect(button(later, "退出")).toBeVisible();
});

test("guests have to ask in every new meeting, whatever the one before was like", async ({ person }) => {
  const page = await person("A");
  await page.goto("/new");
  await radio(page, "許可").check();
  await expect(page.getByText("許可：リンクを知っている人は、だれでもすぐに参加できます。")).toBeVisible();
  await radio(page, "参加者全員").check();
  await button(page, "作成する").click();
  await expect(heading(page, "参加者Aさんのミーティング")).toBeVisible();
  await expect(radio(page, "許可")).toBeChecked();
  await expect(radio(page, "参加者全員")).toBeChecked();

  await page.goBack();
  await page.goto("/new");
  await expect(radio(page, "リクエスト")).toBeChecked();
  await expect(radio(page, "ホストと共同ホストのみ")).toBeChecked();
});

test("a meeting is not created with a name of only spaces", async ({ person }) => {
  const page = await person("A");
  await page.goto("/new");
  const title = page.getByLabel("ミーティング名");
  await title.fill("　 ");
  await button(page, "作成する").click();
  expect(await complaint(page, "ミーティング名")).toBe("入力してください。");
  await expect(title).toBeFocused();
  await title.fill(" 定例 ");
  expect(await complaint(page, "ミーティング名")).toBe("");
  await button(page, "作成する").click();
  await expect(heading(page, "定例")).toBeVisible();
});

test("the form stops at ten co-hosts and says so", async ({ person, mock }) => {
  const page = await person("A");
  for (let i = 1; i <= 11; i++) mock.accounts.add(`more${i}@example.com`, `出演者${i}`);
  await page.goto("/new");
  const picker = page.getByRole("combobox", { name: "追加する人を選ぶ" });
  const box = (i: number) => page.getByRole("checkbox", { name: `出演者${i}さん：共同ホスト`, exact: true });
  const full = page.getByText("共同ホストは10人までです。");
  for (let i = 1; i <= 11; i++) await picker.selectOption({ label: `出演者${i}` });
  for (let i = 1; i <= 10; i++) await box(i).check();
  await expect(full).toBeVisible();
  await expect(box(11)).toBeDisabled();
  await button(page, "出演者3さんを外す").click();
  await expect(full).toHaveCount(0);
  await box(11).check();
  await expect(full).toBeVisible();
  await button(page, "作成する").click();
  await expect(invited(page)).toHaveCount(10);
});

test("a meeting can be made without the list of people, and the list be asked for again", async ({ person }) => {
  const page = await person("A");
  await page.route("**/api/people", (route) => route.abort());
  await page.goto("/new");
  await expect(alert(page)).toHaveText("招待できる人を取得できませんでした。");
  await page.unroute("**/api/people");
  await button(page, "もう一度試す").press("Enter");
  await expect(page.getByText(/^招待する人/)).toBeFocused();
  await invite(page, "B");
  await expect(invited(page)).toHaveCount(1);

  await page.route("**/api/people", (route) => route.abort());
  await page.reload();
  await expect(alert(page)).toHaveText("招待できる人を取得できませんでした。");
  await button(page, "作成する").click();
  await expect(heading(page, "参加者Aさんのミーティング")).toBeVisible();
});

test("a meeting that could not be made is told, and nothing that was chosen is lost", async ({ person }) => {
  const page = await person("A");
  await page.goto("/new");
  await invite(page, "B");
  await radio(page, "拒否").check();
  await page.route("**/api/rooms", (route) =>
    route.fulfill({ status: 500, json: { code: "internal", message: "" } }),
  );
  await button(page, "作成する").click();
  await expect(alert(page)).toHaveText("ミーティングを作成できませんでした。もう一度お試しください。");
  await page.unroute("**/api/rooms");
  await button(page, "作成する").click();
  await expect(radio(page, "拒否")).toBeChecked();
  await expect(invited(page)).toHaveCount(1);
});

// The page of a meeting

test("what the host changes is saved at once, and a change that fails is taken back", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host, { guestEntry: "ask" });
  const page = `/meetings/${mock.lastRoomId}`;
  await host.goto(page);
  /** Until the server has answered. */
  const change = async (what: string, press: () => Promise<unknown>) => {
    const answer = host.waitForResponse((response) => response.url().includes(what) && response.request().method() !== "GET");
    await press();
    expect((await answer).status()).toBe(200);
  };
  await change("/guest-entry", () => radio(host, "拒否").check());
  await change("/recording-access", () => radio(host, "参加者全員").check());
  await change("/invited/", () => invite(host, "C"));
  await change("/invited/", () => coHostBox(host, "C").check());
  await change("/invited/", () => coHostBox(host, "B").uncheck());
  await change("/invited/", () => invite(host, "D"));
  await change("/invited/", () => button(host, "参加者Dさんを外す").click());

  const expectSaved = async () => {
    await expect(radio(host, "拒否")).toBeChecked();
    await expect(radio(host, "参加者全員")).toBeChecked();
    await expect(invited(host)).toHaveCount(2);
    await expect(coHostBox(host, "B")).not.toBeChecked();
    await expect(coHostBox(host, "C")).toBeChecked();
  };
  await expectSaved();
  await host.reload();
  await expectSaved();

  const failed = "変更できませんでした。もう一度お試しください。";
  await mock.closeApi();
  try {
    for (const press of [
      () => radio(host, "許可").click(),
      () => radio(host, "ホストと共同ホストのみ").click(),
      () => coHostBox(host, "C").click(),
      () => button(host, "参加者Bさんを外す").click(),
    ]) {
      await press();
      await expect(alert(host)).toHaveText(failed);
      await expectSaved();
    }
  } finally {
    await mock.listenApi();
  }
  await change("/guest-entry", () => radio(host, "許可").check());
  await expect(alert(host)).toHaveCount(0);
});

test("the keyboard goes on from somebody who has been taken off the list", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host, { coHosts: ["B"], invited: ["C", "D"] });
  await host.goto(`/meetings/${mock.lastRoomId}`);
  const off = (letter: Letter) => button(host, `参加者${letter}さんを外す`);
  await expect(invited(host)).toHaveText([/参加者B/, /参加者C/, /参加者D/]);
  // To the one that has come into this place, or else to the one before, and then to where people are added.
  for (const [letter, next] of [["C", off("D")], ["D", off("B")], ["B", host.getByRole("combobox")]] as const) {
    await off(letter).press("Enter");
    await expect(off(letter)).toHaveCount(0);
    await expect(next).toBeFocused();
  }
});

test("a co-host changes the link and guest entry only, and sees the rest", async ({ person, mock }) => {
  await createRoom(await person("A"), { coHosts: ["B"], invited: ["C"], access: "everyone" });
  const page = `/meetings/${mock.lastRoomId}`;
  const coHost = await person("B");
  await coHost.goto(page);
  await expect(heading(coHost, "テスト放送")).toBeVisible();
  await expect(coHost.getByRole("combobox")).toHaveCount(0);
  await expect(coHost.getByRole("checkbox")).toHaveCount(0);
  await expect(coHost.getByRole("button", { name: /を外す$/ })).toHaveCount(0);
  await expect(invited(coHost)).toHaveText([/参加者B.*共同ホスト/, /参加者C$/]);
  await expect(radio(coHost, "参加者全員")).toHaveCount(0);
  await expect(coHost.getByText("参加者全員", { exact: true })).toBeVisible();
  await expect(coHost.getByText("変更できるのはホストだけです。")).toHaveCount(2);
  await radio(coHost, "拒否").check();
  await expect(alert(coHost)).toHaveCount(0);
  await coHost.reload();
  await expect(radio(coHost, "拒否")).toBeChecked();
});

test("nobody else sees the page of a meeting, nor its recordings before the host allows it", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host, { invited: ["C"] });
  const page = `/meetings/${mock.lastRoomId}`;
  const forbidden = "このページは表示できません";
  const [listed, stranger] = [await person("C"), await person("D")];
  for (const address of [page, `${page}/recordings`]) {
    for (const who of [listed, stranger]) {
      await who.goto(address);
      await expect(heading(who, forbidden)).toBeFocused();
    }
  }
  await host.goto(page);
  await radio(host, "参加者全員").check();
  await expect(host.getByText("参加した人は、このミーティングのすべての録画を見たり保存したりできます。")).toBeVisible();
  await listed.reload();
  await expect(heading(listed, "録画一覧")).toBeFocused();
  await expect(listed.getByText("完了した録画はまだありません。")).toBeVisible();
  await stranger.reload();
  await expect(heading(stranger, forbidden)).toBeVisible();

  // Taken back while the page is open.
  await radio(host, "ホストと共同ホストのみ").check();
  await expect(heading(listed, forbidden)).toBeVisible();
  await link(listed, "ホームに戻る").click();
  await expect(heading(listed, "ホーム")).toBeVisible();
});

test("somebody who is no longer a co-host loses the page with the next change", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host);
  const page = `/meetings/${mock.lastRoomId}`;
  const coHost = await person("B");
  for (const who of [host, coHost]) await who.goto(page);
  await expect(heading(coHost, "テスト放送")).toBeVisible();
  // Listening from before the change on. The answer may be there as soon as the box is.
  const answer = host.waitForResponse((response) => response.url().includes("/invited/") && response.ok());
  await coHostBox(host, "B").uncheck();
  await answer;
  await radio(coHost, "拒否").click();
  await expect(heading(coHost, "このページは表示できません")).toBeVisible();
});

test("a page that cannot be loaded says so, and loads with a press", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host);
  const meeting = "**/api/rooms/*";
  await host.route(meeting, (route) => route.abort());
  await host.goto(`/meetings/${mock.lastRoomId}`);
  await expect(heading(host, "読み込めませんでした")).toBeFocused();
  await expect(alert(host)).toContainText("サーバーに接続できません。");
  await host.unroute(meeting);
  await button(host, "再読み込み").click();
  await expect(heading(host, "テスト放送")).toBeFocused();
});

test("a new link by the host or a co-host makes the old one useless, and the page says who did it", async ({ person, mock }) => {
  const host = await person("A");
  const coHost = await person("B");
  const guest = await person();
  const old = await createRoom(host);
  const page = `/meetings/${mock.lastRoomId}`;
  await host.goto(page);
  const make = button(host, "招待リンクを作り直す");
  const question = host.getByRole("dialog", { name: "招待リンクを作り直しますか？" });
  const line = (letter: Letter) =>
    new RegExp(`^\\d+月\\d+日\\s\\d+:\\d\\dに${nameOf(letter)}さんが招待リンクを作り直しました。前のリンクは使えません。$`);

  await make.press("Enter");
  await expect(question).toBeVisible();
  await question.getByRole("button", { name: "やめる" }).press("Enter");
  await expect(question).toHaveCount(0);
  await expect(make).toBeFocused();
  await expect(linkField(host)).toHaveValue(old);

  await make.click();
  await mock.closeApi();
  try {
    await question.getByRole("button", { name: "作り直す" }).click();
    await expect(question.getByRole("alert")).toHaveText("変更できませんでした。もう一度お試しください。");
  } finally {
    await mock.listenApi();
  }
  await question.getByRole("button", { name: "作り直す" }).click();
  await expect(question).toHaveCount(0);
  await expect(make).toBeFocused();
  await expect(linkField(host)).not.toHaveValue(old);
  await expect(host.getByText(line("A"))).toBeVisible();
  const next = await linkField(host).inputValue();
  await guest.goto(old);
  await expect(heading(guest, "この招待リンクは使えません")).toBeVisible();
  await guest.goto(next);
  await expect(heading(guest, "テスト放送")).toBeVisible();

  await coHost.goto(page);
  await expect(coHost.getByText(line("A"))).toBeVisible();
  await button(coHost, "招待リンクを作り直す").click();
  await coHost.getByRole("dialog").getByRole("button", { name: "作り直す" }).click();
  await expect(coHost.getByText(line("B"))).toBeVisible();
  await host.reload();
  await expect(host.getByText(line("B"))).toBeVisible();
  await expect(linkField(host)).toHaveValue(await linkField(coHost).inputValue());
});

// Recordings

test("recordings are found from the dashboard, with nothing but the login", async ({ person, mock }) => {
  const host = await person("A");
  const url = await createRoom(host, { invited: ["C"], access: "everyone" });
  await join(host, url, "司会");
  await chooseRecording(host, "音声のみ");
  await chooseRecording(host, "録画を停止");
  await expect(recordingMark(host)).toHaveAccessibleName("録画を開始");
  await host.context().close();

  for (const letter of ["A", "C"] as const) {
    // Another browser, which has never been in the call.
    const page = await person(letter);
    const sessions: (string | undefined)[] = [];
    page.on("request", (request) => request.url().includes("/recordings") && sessions.push(request.headers().authorization));
    await page.goto("/");
    await link(page, "テスト放送の録画一覧").click();
    await expect(heading(page, "録画一覧")).toBeFocused();
    await expect(page.getByText("テスト放送")).toBeVisible();
    const files = page.getByRole("region", { name: "録画一覧" });
    await files.getByRole("button", { name: "司会の音声を再生" }).click();
    const audio = files.locator("audio");
    await expect.poll(() => audio.evaluate((a: HTMLAudioElement) => a.currentTime)).toBeGreaterThan(0.2);
    const download = page.waitForEvent("download");
    await files.getByRole("link", { name: "司会の音声を保存" }).click();
    expect((await download).suggestedFilename()).toBe("host.wav");
    expect(sessions.length).toBeGreaterThan(0);
    expect(sessions.every((session) => session === undefined)).toBe(true);
    await link(page, "ホームに戻る").click();
    await expect(heading(page, "ホーム")).toBeVisible();
  }
  expect(mock.fileRequests.every(({ cookie }) => cookie)).toBe(true);
});
