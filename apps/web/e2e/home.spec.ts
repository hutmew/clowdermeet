// The dashboard, creating a meeting, and what the host and the co-hosts can change about it afterwards.
import type { Page, Route } from "@playwright/test";
import {
  accountOf,
  chooseRecording,
  createMeeting,
  createRoom,
  emailOf,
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
/** Nobody here has been in a meeting of the host before, so the host knows only the addresses. */
const coHostBox = (page: Page, letter: Letter) =>
  page.getByRole("checkbox", { name: `${emailOf(letter)}：共同ホスト`, exact: true });
const takeOff = (page: Page, letter: Letter) => button(page, `${emailOf(letter)}を外す`);
const addressField = (page: Page) => page.getByRole("textbox", { name: "招待する人のメールアドレス", exact: true });
async function invite(page: Page, letter: Letter) {
  await addressField(page).fill(emailOf(letter));
  await button(page, "追加").click();
}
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
  await takeOff(host, "D").click();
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

test("the form stops at ten co-hosts and says so", async ({ person }) => {
  const page = await person("A");
  await page.goto("/new");
  const box = (i: number) => page.getByRole("checkbox", { name: `more${i}@example.com：共同ホスト`, exact: true });
  const full = page.getByText("共同ホストは10人までです。");
  for (let i = 1; i <= 11; i++) {
    await addressField(page).fill(`more${i}@example.com`);
    await addressField(page).press("Enter");
  }
  for (let i = 1; i <= 10; i++) await box(i).check();
  await expect(full).toBeVisible();
  await expect(box(11)).toBeDisabled();
  await button(page, "more3@example.comを外す").click();
  await expect(full).toHaveCount(0);
  await box(11).check();
  await expect(full).toBeVisible();
  await button(page, "作成する").click();
  await expect(invited(page)).toHaveCount(10);
});

test("a meeting can be made without the list of people, and the list be asked for again", async ({ person }) => {
  const page = await person("A");
  const failed = page.getByText("前に招待した人を読み込めませんでした。メールアドレスでは追加できます。");
  await createRoom(page, { coHosts: [], invited: ["C"] });
  await page.route("**/api/people", (route) => route.abort());
  await page.goto("/new");
  await expect(failed).toBeVisible();
  await invite(page, "B");
  await expect(invited(page)).toHaveCount(1);
  await page.unroute("**/api/people");
  await button(page, "もう一度試す").press("Enter");
  await expect(failed).toHaveCount(0);
  await page.getByRole("combobox").selectOption({ label: emailOf("C") });
  await expect(invited(page)).toHaveCount(2);

  await page.route("**/api/people", (route) => route.abort());
  await page.reload();
  await expect(failed).toBeVisible();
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

// Inviting

const wrongAddress = "メールアドレスが正しくありません。入力を見直してください。";
const unknownHere = (email: string) =>
  `${email} のアカウントはまだありません。このサーバーでは、登録した人だけを招待できます。`;
const nobody = "nobody@example.com";
const changeFailed = "変更できませんでした。もう一度お試しください。";
/** Every request that would make a meeting. */
function creations(page: Page) {
  const sent: string[][] = [];
  page.on("request", (request) => {
    if (request.method() !== "POST" || new URL(request.url()).pathname !== "/api/rooms") return;
    const { invited } = request.postDataJSON() as { invited: { email: string }[] };
    sent.push(invited.map(({ email }) => email));
  });
  return sent;
}

test("the return key adds an address and does not make the meeting, and a wrong one is told at the field", async ({ person }) => {
  const page = await person("A");
  const sent = creations(page);
  await page.goto("/new");
  await expect(addressField(page)).toHaveAccessibleDescription(
    "アカウントがまだない人も招待できます。招待のメールは送りません。招待リンクは自分で送ってください。",
  );
  // Nobody was invited before, so there is nobody to choose.
  await expect(page.getByRole("combobox")).toHaveCount(0);
  for (const letter of ["B", "C"] as const) {
    await addressField(page).pressSequentially(emailOf(letter));
    await page.keyboard.press("Enter");
    await expect(addressField(page)).toHaveValue("");
    await expect(addressField(page)).toBeFocused();
  }
  await expect(invited(page)).toHaveText([/^Bb@example\.com/, /^Cc@example\.com/]);
  // An empty field is nothing to complain about.
  await page.keyboard.press("Enter");
  await button(page, "追加").click();
  await expect(alert(page)).toHaveCount(0);
  await expect(addressField(page)).toBeFocused();

  for (const [typed, text] of [
    ["d@", wrongAddress],
    [" A@Example.com ", "自分は招待しなくても、ホストとして参加できます。"],
    ["C@example.com", "このメールアドレスは、もう招待しています。"],
  ] as const) {
    await addressField(page).fill(typed);
    await expect(alert(page)).toHaveCount(0);
    await button(page, "追加").click();
    await expect(alert(page)).toHaveText(text);
    await expect(addressField(page)).toBeFocused();
    await expect(addressField(page)).toHaveAttribute("aria-invalid", "true");
  }
  await expect(invited(page)).toHaveCount(2);
  // Somebody from before can have an address that no mail reaches.
  await addressField(page).fill("名前@example.com");
  await button(page, "追加").click();
  await expect(alert(page)).toHaveCount(0);
  await expect(invited(page).last()).toContainText("名前@example.com");
  await expect(invited(page)).toHaveCount(3);
  expect(sent).toEqual([]);
  await expect(heading(page, "ミーティングを作成")).toBeVisible();
});

test("an address that still stands in the field is invited too, and half an address keeps the meeting from being made", async ({ person }) => {
  const page = await person("A");
  const sent = creations(page);
  await page.goto("/new");
  await invite(page, "B");
  for (const [typed, text] of [
    ["c@", wrongAddress],
    [emailOf("B"), "このメールアドレスは、もう招待しています。"],
  ] as const) {
    await addressField(page).fill(typed);
    await button(page, "作成する").click();
    await expect(alert(page)).toHaveText(text);
    await expect(addressField(page)).toBeFocused();
    await expect(addressField(page)).toHaveValue(typed);
  }
  expect(sent).toEqual([]);
  await addressField(page).fill(` ${emailOf("C").toUpperCase()}`);
  await button(page, "作成する").click();
  await expect(heading(page, "参加者Aさんのミーティング")).toBeVisible();
  await expect(invited(page)).toHaveText([/b@example\.com/, /c@example\.com/]);
  expect(sent).toEqual([[emailOf("B"), emailOf("C")]]);
});

test("those who were invited before are there to choose, with their names once they have come", async ({ person }) => {
  const host = await person("A");
  const url = await createRoom(host, { coHosts: [], invited: ["B", "C"] });
  await join(await person("B"), url, "相方");
  await host.goto("/new");
  const list = host.getByRole("combobox", { name: "前に招待した人から選ぶ" });
  const named = "参加者B（b@example.com）";
  await expect(list.getByRole("option")).toHaveText(["前に招待した人から選ぶ", "c@example.com", named]);
  await list.selectOption({ label: named });
  // Not the name that they have typed for the call.
  await expect(invited(host)).toHaveText(/^参参加者Bb@example\.com/);
  await expect(list.getByRole("option")).toHaveText(["前に招待した人から選ぶ", "c@example.com"]);
  await list.focus();
  await list.selectOption({ label: "c@example.com" });
  // There is nobody left to choose.
  await expect(list).toHaveCount(0);
  await expect(addressField(host)).toBeFocused();
  await host.getByRole("checkbox", { name: "参加者Bさん：共同ホスト", exact: true }).check();
  await button(host, "参加者Bさんを外す").click();
  // The host has met them, however they are added.
  await invite(host, "B");
  await expect(invited(host)).toHaveText([/^Cc@example\.com/, /^参参加者Bb@example\.com/]);
  await expect(host.getByRole("checkbox", { name: "参加者Bさん：共同ホスト", exact: true })).not.toBeChecked();
});

test("where mail goes out, the host does not learn whether an address has an account", async ({ person }) => {
  const host = await person("A");
  await host.goto("/new");
  await invite(host, "B");
  await addressField(host).fill(nobody);
  await button(host, "作成する").click();
  await expect(heading(host, "参加者Aさんのミーティング")).toBeVisible();
  const looks = async () => {
    await expect(invited(host)).toHaveCount(2);
    const rows = await invited(host).allInnerTexts();
    return rows.map((row, i) => row.replace([emailOf("B"), nobody][i]!, "…").replace(/^[BN]/, "…"));
  };
  let [known, unknown] = await looks();
  expect(known).toBe(unknown);
  await host.reload();
  [known, unknown] = await looks();
  expect(known).toBe(unknown);
  await expect(host.getByText(nameOf("B"))).toHaveCount(0);

  // In a meeting that is there already, too.
  for (const email of [emailOf("C"), "nobody.else@example.com"]) {
    await addressField(host).fill(email);
    await addressField(host).press("Enter");
    await expect(button(host, `${email}を外す`)).toBeVisible();
  }
  await expect(alert(host)).toHaveCount(0);
  await expect(host.getByText(/参加者[BC]/)).toHaveCount(0);
});

test("without mail only people with an account can be invited, and whoever tries too many has to wait", async ({ person, mock }) => {
  mock.registering.mail = false;
  const host = await person("A");
  await host.goto("/new");
  await expect(addressField(host)).toHaveAccessibleDescription(
    "登録した人だけを招待できます。招待のメールは送りません。招待リンクは自分で送ってください。",
  );
  await invite(host, "B");
  await addressField(host).fill(nobody);
  await button(host, "作成する").click();
  await expect(alert(host)).toHaveText(unknownHere(nobody));
  await expect(addressField(host)).toBeFocused();
  await expect(heading(host, "ミーティングを作成")).toBeVisible();
  await button(host, `${nobody}を外す`).click();
  await expect(alert(host)).toHaveCount(0);
  await button(host, "作成する").click();
  await expect(heading(host, "参加者Aさんのミーティング")).toBeVisible();

  await addressField(host).fill(nobody);
  await addressField(host).press("Enter");
  await expect(alert(host)).toHaveText(unknownHere(nobody));
  await expect(addressField(host)).toHaveValue(nobody);
  await expect(invited(host)).toHaveCount(1);
  for (let i = 2; i < 30; i++) {
    const data = { email: `nobody${i}@example.com`, co_host: false };
    await host.request.post(`/api/rooms/${mock.lastRoomId}/invited`, { data });
  }
  await button(host, "追加").click();
  await expect(alert(host)).toHaveText(
    "短い間に続いたため、今は受け付けていません。1時間ほど待ってから、もう一度お試しください。",
  );
  await expect(addressField(host)).toHaveValue(nobody);
  // Whoever has an account is still taken.
  await invite(host, "C");
  await expect(alert(host)).toHaveCount(0);
  await expect(invited(host)).toHaveCount(2);
});

test("an address that could not be sent stands in the field again", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host);
  await host.goto(`/meetings/${mock.lastRoomId}`);
  await expect(invited(host)).toHaveCount(1);
  await mock.closeApi();
  try {
    await invite(host, "C");
    await expect(alert(host)).toHaveText(changeFailed);
    await expect(addressField(host)).toHaveValue(emailOf("C"));
    await expect(invited(host)).toHaveCount(1);
  } finally {
    await mock.listenApi();
  }
  // This one looks like an address, and the server knows better.
  await addressField(host).fill("c@c@example.com");
  await button(host, "追加").click();
  await expect(alert(host)).toHaveText(wrongAddress);
  await expect(addressField(host)).toHaveValue("c@c@example.com");
  await expect(addressField(host)).toHaveAttribute("aria-invalid", "true");
  await invite(host, "C");
  await expect(invited(host)).toHaveCount(2);
  await expect(alert(host)).toHaveCount(0);
});

test("a hundred people are as many as there can be, and the keyboard goes on from the last one", async ({ person, mock }) => {
  const host = await person("A");
  const many = Array.from({ length: 99 }, (_, i) => `more${i + 1}@example.com`);
  await createMeeting(host, { invited: many });
  await host.goto(`/meetings/${mock.lastRoomId}`);
  await expect(host.getByText("99 / 100")).toBeVisible();
  await addressField(host).fill(emailOf("B"));
  await addressField(host).press("Enter");
  const full = host.getByText("招待できるのは100人までです。");
  await expect(full).toBeVisible();
  await expect(addressField(host)).toHaveCount(0);
  await expect(host.locator(".invited :focus")).toHaveCount(1);
  await button(host, "more1@example.comを外す").click();
  await expect(full).toHaveCount(0);
  await expect(addressField(host)).toBeVisible();
});

test("whose address belongs to somebody else now is still on the list, and says so", async ({ person, mock }) => {
  const host = await person("A");
  const url = await createRoom(host, { coHosts: ["B"], invited: ["C"] });
  const page = `/meetings/${mock.lastRoomId}`;
  await join(await person("B"), url, "相方");
  /** Takes another address, and somebody new registers with the one that is free now. */
  const moveAway = async (letter: Letter) => {
    accountOf(mock, letter).email = `moved.${letter.toLowerCase()}@example.com`;
    const newcomer = await person();
    mock.registering.who = "anybody";
    const start = await newcomer.request.post("/api/registrations", { data: { email: emailOf(letter), link: null } });
    const { proof } = (await start.json()) as { proof: string };
    const code = mock.registering.codeFor(emailOf(letter));
    expect((await newcomer.request.post("/api/proofs/code", { data: { proof, code } })).ok()).toBe(true);
    const data = { proof, display_name: "参加者G", password: "seven quiet lanterns G" };
    expect((await newcomer.request.post("/api/registrations/finish", { data })).ok()).toBe(true);
    return newcomer;
  };
  const newcomer = await moveAway("B");
  await moveAway("C");
  await host.goto(page);
  await expect(invited(host)).toHaveText([
    /^参参加者B今は別のメールアドレスを使っています共同ホスト$/,
    /^メールアドレスを変更した人共同ホスト$/,
  ]);
  await expect(host.getByText(/@example\.com/)).toHaveCount(0);
  await expect(host.getByRole("checkbox", { name: "参加者Bさん：共同ホスト", exact: true })).toBeChecked();
  await expect(host.getByRole("checkbox", { name: "メールアドレスを変更した人：共同ホスト" })).not.toBeChecked();
  // The invitation belongs to whoever it was meant for, and not to the address.
  await newcomer.goto(page);
  await expect(heading(newcomer, "このページは表示できません")).toBeVisible();
  await button(host, "メールアドレスを変更した人を外す").click();
  await expect(invited(host)).toHaveCount(1);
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
  await change("/invited", () => invite(host, "C"));
  await change("/invited/", () => coHostBox(host, "C").check());
  await change("/invited/", () => coHostBox(host, "B").uncheck());
  await change("/invited", () => invite(host, "D"));
  await change("/invited/", () => takeOff(host, "D").click());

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
      () => takeOff(host, "B").click(),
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

test("somebody who has just been added can be changed before the server has said that they are there", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host, { coHosts: [] });
  await host.goto(`/meetings/${mock.lastRoomId}`);
  const changes: string[] = [];
  host.on("response", (response) => {
    const { pathname } = new URL(response.url());
    const method = response.request().method();
    if (method !== "GET" && pathname.includes("/invited")) changes.push(`${method} ${response.status()}`);
    if (pathname.startsWith("/api/") && pathname.includes("@")) changes.push(pathname);
  });
  /** Holds the answer back until `meanwhile` is over. */
  const add = async (letter: Letter, meanwhile: () => Promise<unknown>) => {
    let goOn = () => {};
    const over = new Promise<void>((done) => (goOn = done));
    const hold = async (route: Route) => {
      const response = await route.fetch();
      await over;
      await route.fulfill({ response });
    };
    await host.route("**/invited", hold, { times: 1 });
    await invite(host, letter);
    await meanwhile();
    goOn();
  };
  await add("C", async () => {
    await coHostBox(host, "C").click();
    await expect(coHostBox(host, "C")).toBeChecked();
  });
  await expect.poll(() => changes).toEqual(["POST 200", "PUT 200"]);
  await expect(coHostBox(host, "C")).toBeChecked();
  await add("D", async () => {
    await takeOff(host, "D").click();
    await expect(invited(host)).toHaveCount(1);
  });
  await expect.poll(() => changes.slice(2)).toEqual(["POST 200", "DELETE 200"]);
  await expect(alert(host)).toHaveCount(0);
  await expect(invited(host)).toHaveText([/c@example.com/]);
  await host.reload();
  await expect(invited(host)).toHaveText([/c@example.com/]);
  await expect(coHostBox(host, "C")).toBeChecked();

  // If the server does not take them there is nobody to change, and only that is told.
  await host.route("**/invited", async (route) => {
    await new Promise((done) => setTimeout(done, 500));
    await route.fulfill({ status: 400, json: { code: "invalid_request" } });
  });
  await invite(host, "E");
  await coHostBox(host, "E").click();
  await expect(alert(host)).toHaveText("メールアドレスが正しくありません。入力を見直してください。");
  await expect(invited(host)).toHaveCount(1);
  expect(changes.filter((one) => one.includes("@"))).toEqual([]);
});

test("the keyboard goes on from somebody who has been taken off the list", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host, { coHosts: ["B"], invited: ["C", "D"] });
  await host.goto(`/meetings/${mock.lastRoomId}`);
  const off = (letter: Letter) => takeOff(host, letter);
  await expect(invited(host)).toHaveText([/b@example.com/, /c@example.com/, /d@example.com/]);
  // To the one that has come into this place, or else to the one before, and then to where people are added.
  for (const [letter, next] of [["C", off("D")], ["D", off("B")], ["B", host.getByRole("combobox")]] as const) {
    await off(letter).press("Enter");
    await expect(off(letter)).toHaveCount(0);
    await expect(next).toBeFocused();
  }
});

test("a co-host changes the link and guest entry only, and sees the rest", async ({ person, mock }) => {
  const url = await createRoom(await person("A"), { coHosts: ["B"], invited: ["C", "D"], access: "everyone" });
  const page = `/meetings/${mock.lastRoomId}`;
  const coHost = await person("B");
  await join(coHost, url, "相方");
  await coHost.goto(page);
  await expect(heading(coHost, "テスト放送")).toBeVisible();
  await expect(coHost.getByRole("combobox")).toHaveCount(0);
  await expect(coHost.getByRole("checkbox")).toHaveCount(0);
  await expect(coHost.getByRole("button", { name: /を外す$/ })).toHaveCount(0);
  // Of those who have not been there it does not say who they are.
  await expect(invited(coHost)).toHaveText(/参加者B.*共同ホスト/);
  await expect(coHost.getByText("ほかに、まだ参加していない人が2人います。")).toBeVisible();
  await expect(coHost.getByText("example.com")).toHaveCount(0);
  await expect(radio(coHost, "参加者全員")).toHaveCount(0);
  await expect(coHost.getByText("参加者全員", { exact: true })).toBeVisible();
  await expect(coHost.getByText("変更できるのはホストだけです。")).toHaveCount(2);
  await radio(coHost, "拒否").check();
  await expect(alert(coHost)).toHaveCount(0);
  await coHost.reload();
  await expect(radio(coHost, "拒否")).toBeChecked();
});

test("a co-host who has not come yet reads the own name, and is not among those who have not come", async ({ person, mock }) => {
  await createRoom(await person("A"), { coHosts: ["B"], invited: ["C", "D"] });
  const coHost = await person("B");
  await coHost.goto(`/meetings/${mock.lastRoomId}`);
  await expect(invited(coHost)).toHaveText(/参加者B.*共同ホスト/);
  await expect(coHost.getByText("ほかに、まだ参加していない人が2人います。")).toBeVisible();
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
