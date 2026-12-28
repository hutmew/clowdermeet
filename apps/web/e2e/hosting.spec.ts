// What the host and co-hosts can do in the call: letting people in, the settings of the meeting, and taking somebody out.
import type { Page } from "@playwright/test";
import type { GuestEntry, InvitedPerson } from "../src/generated/protocol";
import {
  answerRequest,
  ask,
  createRoom,
  emailOf,
  expect,
  join,
  nameOf,
  openPeople,
  passwordOf,
  people,
  recordingMark,
  setGuestEntry,
  test,
  voiceOf,
  type Letter,
} from "./fixtures";
import { hardOnHiddenTabs, openWindow, type Tab } from "./hidden";
import { SIGNAL_PROXY_PORT } from "./ports";

const button = (page: Page, name: string | RegExp) => page.getByRole("button", { name, exact: true });
const heading = (page: Page, name: string) => page.getByRole("heading", { name, exact: true });
const isIn = (page: Page) => expect(button(page, "退出")).toBeVisible();
const line = (page: Page) => page.getByTestId("requests-notice");
/** What is said for a moment. */
const toast = (page: Page, text: string) => expect(page.locator("[aria-live=polite]").getByText(text)).toBeVisible();
const requests = (page: Page) => page.getByRole("region", { name: "参加のリクエスト" }).getByRole("listitem");
const dot = (page: Page) => button(page, /^参加者 \d+$/).locator(".ping");
const removeButton = (page: Page, name: string) => button(page, `${name}さんを退出させる`);
const removed = (page: Page) => heading(page, "会議から退出させられました");
/** What the lists in the side panel scroll in. The keyboard goes there when nothing in them is left to press. */
const lists = (page: Page) => page.locator(".panel .scroller");

async function openSettings(page: Page) {
  await button(page, "その他の操作").click();
  await page.getByRole("menuitem", { name: "ミーティングの設定" }).click();
  await expect(page.getByRole("radio", { name: "許可" })).toBeVisible();
}

test("who asks to come in is told without a name, and is let in or refused in the list", async ({ person }) => {
  const host = await person("A");
  const [first, second] = [await person(), await person()];
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await expect(host).toHaveTitle("clowdermeet");
  await expect(dot(host)).toHaveCount(0);
  await ask(first, link, "参加者E");
  await expect(line(host)).toContainText("参加のリクエストが1件あります。");
  await ask(second, link, "参加者F");
  await expect(line(host)).toContainText("参加のリクエストが2件あります。");
  // It is read aloud, and it stands in a shared or recorded picture of this screen.
  await expect(line(host)).not.toContainText("参加者");
  await expect(line(host)).toHaveRole("status");
  await expect(dot(host)).toHaveCount(1);
  await expect(button(host, "参加者 1")).toBeVisible();
  await expect(host).toHaveTitle("(2) 参加のリクエスト - clowdermeet");

  await line(host).getByRole("button", { name: "確認する" }).click();
  await expect(requests(host)).toHaveCount(2);
  await expect(requests(host).first()).toContainText("参加者E");
  await expect(requests(host).first()).toContainText("ゲスト（名前は本人が入力）");
  await answerRequest(host, "参加者E", "許可");
  await isIn(first);
  await expect(line(host)).toContainText("参加のリクエストが1件あります。");
  await expect(host).toHaveTitle("(1) 参加のリクエスト - clowdermeet");
  // The keyboard goes on with the next one.
  await expect(button(host, "参加者Fさんの参加を許可")).toBeFocused();
  await answerRequest(host, "参加者F", "拒否");
  await expect(second.getByText("参加は許可されませんでした。")).toBeVisible();
  await expect(heading(host, "参加のリクエスト")).toHaveCount(0);
  await expect(line(host)).toHaveCount(0);
  await expect(dot(host)).toHaveCount(0);
  await expect(host).toHaveTitle("clowdermeet");
  await expect(lists(host)).toBeFocused();
});

test("the keyboard goes from an answer to the same one of the next request, and never to the one for all", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await openPeople(host);
  const answer = (name: string, what: string) => button(host, `${name}さんの参加を${what}`);
  const names = ["一人目", "二人目", "三人目", "四人目"];
  for (const [i, name] of names.entries()) {
    await ask(await person(), link, name);
    await expect(requests(host)).toHaveCount(i + 1);
  }
  await answer("二人目", "拒否").press("Enter");
  await expect(requests(host)).toHaveCount(3);
  await expect(answer("三人目", "拒否")).toBeFocused();
  // After the last one comes the one above it.
  await answer("四人目", "許可").press("Enter");
  await expect(requests(host)).toHaveCount(2);
  await expect(answer("三人目", "許可")).toBeFocused();
  await button(host, "すべて拒否").press("Enter");
  await expect(requests(host)).toHaveCount(0);
  await expect(lists(host)).toBeFocused();
});

test("all who are on the screen are answered with one press", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await openPeople(host);
  const guests = [await person(), await person(), await person(), await person()] as const;
  const [first, second, third, fourth] = guests;
  await ask(first, link, "一人目");
  await expect(requests(host)).toHaveCount(1);
  await expect(button(host, "すべて許可")).toHaveCount(0);
  await ask(second, link, "二人目");
  await expect(requests(host)).toHaveCount(2);
  await button(host, "すべて許可").click();
  for (const page of [first, second]) await isIn(page);
  await ask(third, link, "三人目");
  await ask(fourth, link, "四人目");
  await expect(requests(host)).toHaveCount(2);
  await button(host, "すべて拒否").click();
  for (const page of [third, fourth]) await expect(page.getByText("参加は許可されませんでした。")).toBeVisible();
  await expect(people(host, 3)).toBeVisible();
});

test("the line can be closed until somebody new asks", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await ask(await person(), link, "一人目");
  await line(host).getByRole("button", { name: "閉じる" }).click();
  await expect(line(host)).toHaveCount(0);
  await host.waitForTimeout(4000);
  await expect(line(host)).toHaveCount(0);
  // They still wait.
  await expect(host).toHaveTitle("(1) 参加のリクエスト - clowdermeet");
  await expect(dot(host)).toHaveCount(1);
  await ask(await person(), link, "二人目");
  await expect(line(host)).toContainText("参加のリクエストが2件あります。");
});

test("the answer of another host window or a co-host takes the request away", async ({ person }) => {
  const [host, again, coHost] = [await person("A"), await person("A"), await person("B")];
  const link = await createRoom(host, { guestEntry: "ask" });
  const everybody = [host, again, coHost];
  for (const [i, page] of everybody.entries()) await join(page, link, `進行${i + 1}`);
  const guests = [await person(), await person()] as const;
  for (const [i, guest] of guests.entries()) await ask(guest, link, `ゲスト${i + 1}`);
  for (const page of everybody) await expect(page).toHaveTitle("(2) 参加のリクエスト - clowdermeet");
  await answerRequest(again, "ゲスト1", "許可");
  await answerRequest(coHost, "ゲスト2", "拒否");
  for (const page of everybody) {
    await expect(page).toHaveTitle("clowdermeet");
    await expect(line(page)).toHaveCount(0);
  }
  await isIn(guests[0]);
  // Nothing of it is left after the call.
  await ask(await person(), link, "ゲスト3");
  await expect(host).toHaveTitle("(1) 参加のリクエスト - clowdermeet");
  await button(host, "退出").click();
  await expect(heading(host, "会議から退出しました")).toBeVisible();
  await expect(host).toHaveTitle("clowdermeet");
});

test("the title of a hidden tab follows during a call, whatever the browser does to hidden tabs", async ({ playwright, launchOptions, person }) => {
  const link = await createRoom(await person("A"), { guestEntry: "ask" });
  const { args = [], ...more } = hardOnHiddenTabs;
  const browser = await playwright.chromium.launch({ ...launchOptions, ...more, args: [...(launchOptions.args ?? []), ...args] });
  try {
    const open = await openWindow(browser);
    // The one without a call shows how hard this browser is on hidden tabs.
    const [call, idle] = [await open(link), await open("data:text/html,")];
    const login = JSON.stringify({ email: emailOf("A"), password: passwordOf("A") });
    const headers = JSON.stringify({ "content-type": "application/json" });
    await call.run(`fetch("/api/login", { method: "POST", headers: ${headers}, body: '${login}' }).then(() => {})`);
    await call.run(`location.assign("${link}")`);
    /** False also as long as the next page is on its way. */
    const there = (selector: string) => call.run<boolean>(`document.querySelector("${selector}") !== null`).catch(() => false);
    await expect.poll(() => there(".pre form")).toBe(true);
    await call.run(`document.querySelector(".pre form [type=submit]").click()`);
    await expect.poll(() => there(".room")).toBe(true);

    for (const tab of [call, idle]) await tab.run("window.turns = 0; setInterval(() => window.turns++, 500)");
    await (await open("data:text/html,")).show();
    /** How often a timer has gone off in a while. */
    const turns = async (tab: Tab) => {
      const before = await tab.run<number>("window.turns");
      await new Promise((done) => setTimeout(done, 3000));
      return (await tab.run<number>("window.turns")) - before;
    };
    await expect.poll(() => turns(idle), { timeout: 30_000 }).toBe(0);
    expect(await turns(call)).toBeGreaterThan(0);
    await ask(await person(), link, "参加者E");
    await expect.poll(() => call.run("document.title")).toBe("(1) 参加のリクエスト - clowdermeet");
    expect(await call.run("document.visibilityState")).toBe("hidden");
  } finally {
    await browser.close();
  }
});

test("an answer that does not get through says so, and the request stays", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await ask(guest, link, "参加者E");
  await openPeople(host);
  await host.route("**/requests/answer", (route) => route.abort());
  await answerRequest(host, "参加者E", "許可");
  const problem = host.getByRole("alert").filter({ hasText: "返事を送れませんでした。もう一度お試しください。" });
  await expect(problem).toBeVisible();
  await expect(requests(host)).toHaveCount(1);
  await host.unroute("**/requests/answer");
  await answerRequest(host, "参加者E", "許可");
  await expect(problem).toHaveCount(0);
  await isIn(guest);
});

test("a name is only text, whatever it is", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await openPeople(host);
  const names = [
    "長".repeat(64),
    "מנחה הפגישה (מארח)",
    "<img src=x onerror=document.title='broken'>",
    "参加者E（ホスト）",
  ];
  const guests = await Promise.all(names.map(() => person()));
  for (const [i, guest] of guests.entries()) {
    // The first one is as long as the server lets it be.
    await ask(guest, link, names[i]!);
    await expect(requests(host)).toHaveCount(i + 1);
  }
  const panel = (await host.getByRole("complementary", { name: "サイドパネル" }).boundingBox())!;
  for (const [i, name] of names.entries()) {
    const row = requests(host).nth(i);
    await row.scrollIntoViewIfNeeded();
    const typed = row.locator("bdi.name");
    await expect(typed).toHaveText(name);
    await expect(row.getByText("ゲスト（名前は本人が入力）")).toBeVisible();
    const [lines, wide] = await typed.evaluate((element) => {
      const { lineHeight } = getComputedStyle(element);
      return [element.getBoundingClientRect().height / parseFloat(lineHeight), element.getBoundingClientRect().width];
    });
    expect(lines, name).toBeLessThan(2.1);
    expect(wide, name).toBeLessThanOrEqual(panel.width);
    for (const answer of ["許可", "拒否"]) {
      const box = (await row.getByRole("button", { name: `${name}さんの参加を${answer}`, exact: true }).boundingBox())!;
      expect(box.x, name).toBeGreaterThanOrEqual(panel.x);
      expect(box.x + box.width, name).toBeLessThanOrEqual(panel.x + panel.width);
    }
  }
  await expect(host.locator("img")).toHaveCount(0);
  await expect(host).toHaveTitle("(4) 参加のリクエスト - clowdermeet");

  // In the call the role stands below the name too.
  await answerRequest(host, "参加者E（ホスト）", "許可");
  await isIn(guests[3]!);
  const row = people(host, 2).getByRole("listitem").filter({ hasText: "参加者E（ホスト）" });
  await expect(row.locator("small")).toHaveText("ゲスト");
  await expect(host.locator("figure").filter({ hasText: "参加者E（ホスト）" })).not.toContainText(/ゲスト|さん/);
});

test("guests and invited people have none of it, and never ask who waits", async ({ person, mock }) => {
  const host = await person("A");
  const invited = await person("C");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask", invited: ["C"] });
  await join(host, link, "司会");
  await join(invited, link, "出演者");
  await ask(guest, link, "参加者E");
  await answerRequest(host, "参加者E", "許可");
  await isIn(guest);
  await ask(await person(), link, "待つ人");
  await expect(line(host)).toBeVisible();
  for (const page of [invited, guest]) {
    await openPeople(page);
    await expect(people(page, 3)).toBeVisible();
    await expect(line(page)).toHaveCount(0);
    await expect(heading(page, "参加のリクエスト")).toHaveCount(0);
    await expect(dot(page)).toHaveCount(0);
    await expect(page).toHaveTitle("clowdermeet");
    await expect(button(page, /退出させる$/)).toHaveCount(0);
    await expect(button(page, "招待リンクをコピー")).toHaveCount(0);
    await expect(button(page, "ミーティングの設定")).toHaveCount(0);
    await expect(button(page, "録画一覧")).toHaveCount(0);
    await expect(recordingMark(page)).toHaveCount(0);
    await button(page, "その他の操作").click();
    await expect(page.getByRole("menuitem", { name: "ミーティングの設定" })).toHaveCount(0);
    await expect(page.getByRole("menuitem", { name: "ログイン" })).toHaveCount(page === guest ? 1 : 0);
    await page.keyboard.press("Escape");
  }
  await expect(voiceOf(invited, "出演者（あなた）")).toContainText("招待メンバー");
  expect(new Set(mock.requestListsAskedBy)).toEqual(new Set([nameOf("A")]));
  // Nor does the host as long as nobody can wait.
  await setGuestEntry(host, mock.lastRoomId, "open");
  await expect(line(host)).toHaveCount(0);
  await host.waitForTimeout(500);
  const before = mock.requestListsAskedBy.length;
  await host.waitForTimeout(4000);
  expect(mock.requestListsAskedBy.length).toBe(before);
});

test("the settings in the call work at once, for whoever opens the link too", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会");
  await guest.goto(link);
  await expect(button(guest, "参加する")).toBeVisible();

  await openSettings(host);
  const dialog = host.getByRole("dialog", { name: "ミーティングの設定" });
  await expect(host.getByRole("radio", { name: "許可" })).toBeChecked();
  await host.getByRole("radio", { name: "リクエスト" }).check();
  await expect(button(guest, "参加をリクエスト")).toBeVisible();
  await host.getByRole("radio", { name: "拒否" }).check();
  await expect(heading(guest, "招待された人だけが参加できます")).toBeVisible();
  await dialog.getByRole("button", { name: "完了" }).click();
  await expect(dialog).toHaveCount(0);

  // The other way in to the same dialog, which shows what is true now.
  await openPeople(host);
  await button(host, "ミーティングの設定").click();
  await expect(host.getByRole("radio", { name: "拒否" })).toBeChecked();
  await host.getByRole("radio", { name: "許可" }).check();
  await expect(button(guest, "参加する")).toBeVisible();
  await host.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(button(host, "ミーティングの設定")).toBeFocused();
});

test("the settings in the call follow what somebody else changes while they are open", async ({ person, mock }) => {
  const [host, coHost] = [await person("A"), await person("B")];
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(coHost, link, "相方");
  await openSettings(coHost);
  await openSettings(host);
  await setGuestEntry(coHost, mock.lastRoomId, "closed");
  for (const page of [host, coHost]) await expect(page.getByRole("radio", { name: "拒否" })).toBeChecked();
  // The own changes are not undone by it, and the other one follows them too.
  await host.getByRole("radio", { name: "リクエスト" }).check();
  await expect(coHost.getByRole("radio", { name: "リクエスト" })).toBeChecked();
  await host.getByRole("radio", { name: "参加者全員" }).check();
  const dialog = coHost.getByRole("dialog", { name: "ミーティングの設定" });
  await expect(dialog.getByText("参加者全員", { exact: true })).toBeVisible();
  await expect(host.getByRole("radio", { name: "リクエスト" })).toBeChecked();
});

test("settings that cannot be loaded say so, and are asked for again", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await join(host, link, "司会");
  const address = `**/api/rooms/${mock.lastRoomId}`;
  await host.route(address, (route) => route.abort());
  await button(host, "その他の操作").click();
  await host.getByRole("menuitem", { name: "ミーティングの設定" }).click();
  const dialog = host.getByRole("dialog", { name: "ミーティングの設定" });
  await expect(dialog.getByRole("alert")).toContainText("サーバーに接続できません。");
  await host.unroute(address);
  await dialog.getByRole("button", { name: "再読み込み" }).press("Enter");
  await expect(host.getByRole("radio", { name: "許可" })).toBeChecked();
  await expect(dialog.locator(":focus")).toHaveCount(1);
});

test("a co-host is made and unmade during the call, and what was open goes with the right", async ({ person }) => {
  const host = await person("A");
  const member = await person("C");
  const link = await createRoom(host, { coHosts: [], invited: ["C"], guestEntry: "ask" });
  await join(host, link, "司会");
  await join(member, link, "出演者");
  await openPeople(host);
  await openPeople(member);
  await expect(voiceOf(host, "出演者")).toContainText("招待メンバー");
  await expect(recordingMark(member)).toHaveCount(0);

  await openSettings(host);
  const mark = host.getByRole("checkbox", { name: `${nameOf("C")}さん：共同ホスト` });
  await mark.check();
  await toast(member, "あなたの役割が「共同ホスト」に変わりました。");
  await expect(recordingMark(member)).toBeVisible();
  await expect(voiceOf(member, "（あなた）")).toContainText("共同ホスト");
  await openSettings(member);
  // Only the host changes who is invited.
  await expect(member.getByRole("checkbox", { name: /共同ホスト$/ }).and(member.locator(":enabled"))).toHaveCount(0);

  await mark.uncheck();
  await toast(member, "あなたの役割が「招待メンバー」に変わりました。");
  await expect(member.getByRole("dialog")).toHaveCount(0);
  await expect(recordingMark(member)).toHaveCount(0);
  await expect(button(member, "ミーティングの設定")).toHaveCount(0);

  // It does not open again by itself.
  await mark.check();
  await expect(recordingMark(member)).toBeVisible();
  await expect(member.getByRole("dialog")).toHaveCount(0);
  await recordingMark(member).click();
  await expect(member.getByRole("menu")).toBeVisible();

  await button(host, `${nameOf("C")}さんを外す`).click();
  await toast(member, "あなたの役割が「ゲスト」に変わりました。");
  await expect(member.getByRole("menu")).toHaveCount(0);
  await isIn(member);
  await host.keyboard.press("Escape");
  await expect(voiceOf(host, "出演者")).toContainText("ゲスト");
});

test("somebody who is invited by their address during the call has the role at once", async ({ person }) => {
  const [host, stranger] = [await person("A"), await person("D")];
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(stranger, link, "聞く人");
  await openSettings(host);
  const field = host.getByRole("textbox", { name: "招待する人のメールアドレス" });
  await field.fill(emailOf("D"));
  await field.press("Enter");
  // The dialog stays, for the next one.
  await expect(field).toHaveValue("");
  await expect(field).toBeFocused();
  await toast(stranger, "あなたの役割が「招待メンバー」に変わりました。");
  await host.getByRole("checkbox", { name: `${emailOf("D")}：共同ホスト` }).check();
  await toast(stranger, "あなたの役割が「共同ホスト」に変わりました。");
  await expect(recordingMark(stranger)).toBeVisible();
});

type Taken = { entry: GuestEntry; text: string; after: (page: Page) => Promise<void> };
const ways: Taken[] = [
  {
    entry: "ask",
    text: "もう一度参加するには、ホストか共同ホストの許可が必要です。",
    after: (page) => expect(button(page, "参加をリクエスト")).toBeVisible(),
  },
  {
    entry: "closed",
    text: "同じリンクからは、もう参加できません。",
    after: (page) => expect(heading(page, "招待された人だけが参加できます")).toBeVisible(),
  },
];

for (const { entry, text, after } of ways) {
  test(`a guest who is taken out does not come back by themselves with guest entry "${entry}"`, async ({ person, mock }) => {
    const host = await person("A");
    const guest = await person();
    const link = await createRoom(host, { access: "everyone" });
    await join(host, link, "司会");
    await join(guest, link, "参加者E");
    await setGuestEntry(host, mock.lastRoomId, entry);
    await openPeople(host);
    await removeButton(host, "参加者E").click();
    const dialog = host.getByRole("dialog", { name: "参加者Eさんを退出させますか？" });
    await expect(dialog).toContainText(text);
    await expect(dialog.getByRole("checkbox")).toHaveCount(0);
    await expect(dialog).not.toContainText("招待する人からも外れます。");

    await dialog.getByRole("button", { name: "やめる" }).click();
    await expect(dialog).toHaveCount(0);
    await expect(removeButton(host, "参加者E")).toBeFocused();
    await expect(people(host, 2)).toBeVisible();

    const asked: string[] = [];
    await removeButton(host, "参加者E").press("Enter");
    guest.on("request", (request) => asked.push(new URL(request.url()).pathname));
    await dialog.getByRole("button", { name: "退出させる" }).press("Enter");
    await toast(host, "参加者Eさんを退出させました。");
    await expect(removed(guest)).toBeFocused();
    await expect(guest.getByText("ホストか共同ホストの操作によるか、参加してから24時間が過ぎたためです。もう一度参加したいときは、招待してくれた人に確認してください。")).toBeVisible();
    await expect(people(host, 1)).toBeVisible();
    await expect(lists(host)).toBeFocused();
    await expect(guest.getByRole("region", { name: "録画一覧" })).toHaveCount(0);
    await expect(button(guest, "録画一覧を開く")).toHaveCount(0);
    await guest.waitForTimeout(4000);
    expect(asked.filter((path) => /recordings|rejoin|join$/.test(path))).toEqual([]);
    await expect(removed(guest)).toBeVisible();

    await button(guest, "もう一度参加する").click();
    await after(guest);
    await guest.reload();
    await after(guest);
    await expect(people(host, 1)).toBeVisible();
  });
}

test("where guests come in freely, taking one out offers to let them ask from now on", async ({ person, mock }) => {
  const host = await person("A");
  const [guest, other] = [await person(), await person()];
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  await join(other, link, "参加者F");
  await openPeople(host);
  const dialog = host.getByRole("dialog", { name: "参加者Eさんを退出させますか？" });
  const box = dialog.getByRole("checkbox", { name: "ゲストの参加を「リクエスト」に変える" });

  await removeButton(host, "参加者E").click();
  await expect(dialog).toContainText("今はゲストの参加が「許可」のため、同じリンクからまたすぐに参加できます。");
  await expect(box).toBeChecked();
  await box.uncheck();
  await dialog.getByRole("button", { name: "退出させる" }).click();
  await expect(removed(guest)).toBeVisible();
  await expect(people(host, 2)).toBeVisible();
  await button(guest, "もう一度参加する").click();
  await guest.getByLabel("表示名").fill("参加者E");
  await button(guest, "参加する").click();
  await isIn(guest);

  await removeButton(host, "参加者E").click();
  await dialog.getByRole("button", { name: "退出させる" }).click();
  await toast(host, "参加者Eさんを退出させ、ゲストの参加を「リクエスト」に変えました。");
  await expect(removed(guest)).toBeVisible();
  await button(guest, "もう一度参加する").click();
  await expect(button(guest, "参加をリクエスト")).toBeVisible();
  // Whoever is in stays.
  await isIn(other);
  await expect(people(host, 2)).toBeVisible();
  const { control } = await (await host.request.get(`/api/rooms/${mock.lastRoomId}`)).json();
  expect(control.guest_entry).toBe("ask");
});

test("an invited person is taken out with every device and comes off the list, and only the host can do it", async ({ person, mock }) => {
  const [host, coHost] = [await person("A"), await person("B")];
  const [member, second] = [await person("C"), await person("C")];
  const guest = await person();
  const link = await createRoom(host, { coHosts: ["B"], invited: ["C"], guestEntry: "ask" });
  await join(host, link, "司会");
  await join(coHost, link, "相方");
  await join(member, link, "出演者");
  await join(second, link, "出演者のスマホ");
  await ask(guest, link, "参加者E");
  await answerRequest(host, "参加者E", "許可");
  await isIn(guest);

  await openPeople(coHost);
  await expect(people(coHost, 5)).toBeVisible();
  await expect(button(coHost, /退出させる$/)).toHaveCount(1);
  await expect(removeButton(coHost, "参加者E")).toBeVisible();
  // Neither the host nor oneself.
  await expect(button(host, /退出させる$/)).toHaveCount(4);

  await removeButton(host, "出演者").click();
  const dialog = host.getByRole("dialog");
  await expect(dialog).toContainText("招待する人からも外れます。ほかの端末で参加している場合は、その端末も退出します。");
  await dialog.getByRole("button", { name: "退出させる" }).click();
  for (const page of [member, second]) await expect(removed(page)).toBeVisible();
  // Somebody who is logged in has their dashboard.
  await expect(member.getByRole("link", { name: "ホームに戻る" })).toBeVisible();
  await expect(people(host, 3)).toBeVisible();
  const { control } = await (await host.request.get(`/api/rooms/${mock.lastRoomId}`)).json();
  expect(control.invited.map(({ email }: InvitedPerson) => email)).toEqual([emailOf("B")]);
  await button(member, "もう一度参加する").click();
  await expect(button(member, "参加をリクエスト")).toBeVisible();
});

test("whoever leaves by themselves while the question is open does not take the keyboard along", async ({ person }) => {
  const [host, guest] = [await person("A"), await person()];
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  await openPeople(host);
  await removeButton(host, "参加者E").press("Enter");
  await button(guest, "退出").click();
  await expect(people(host, 1)).toHaveCount(1);
  await host.keyboard.press("Escape");
  await expect(host.getByRole("dialog")).toHaveCount(0);
  await expect(lists(host)).toBeFocused();
});

test("whoever has become a co-host while the question is open stays", async ({ person, mock }) => {
  const [host, coHost, guest] = [await person("A"), await person("B"), await person("D")];
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(coHost, link, "相方");
  await join(guest, link, "聞く人");
  await openPeople(coHost);
  await removeButton(coHost, "聞く人").click();
  const data = { email: emailOf("D"), co_host: true };
  expect((await host.request.post(`/api/rooms/${mock.lastRoomId}/invited`, { data })).status()).toBe(200);
  const dialog = coHost.getByRole("dialog");
  await dialog.getByRole("button", { name: "退出させる" }).click();
  await expect(dialog.getByRole("alert")).toHaveText("この操作は許可されていません。");
  await dialog.getByRole("button", { name: "やめる" }).click();
  await isIn(guest);
  await expect(removeButton(coHost, "聞く人")).toHaveCount(0);
});

test("whoever is taken out while their connection is gone finds the page before the call, with the reasons", async ({ person, mock }) => {
  test.setTimeout(150_000);
  const host = await person("A");
  const [guest, late] = [await person(), await person()];
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  mock.livekitUrl = `ws://127.0.0.1:${SIGNAL_PROXY_PORT}`;
  for (const [page, name] of [[guest, "参加者E"], [late, "聞く人"]] as const) {
    await ask(page, link, name);
    await answerRequest(host, name, "許可");
    await isIn(page);
  }
  mock.setSignal(false);
  for (const page of [guest, late]) {
    await expect(page.getByText("接続が不安定です。再接続しています。")).toBeVisible();
  }
  for (const [name, left] of [["参加者E", 2], ["聞く人", 1]] as const) {
    await removeButton(host, name).click();
    await host.getByRole("dialog").getByRole("button", { name: "退出させる" }).click();
    await expect(people(host, left)).toBeVisible();
  }
  mock.setSignal(true);

  await guest.reload();
  await expect(guest.getByRole("alert")).toHaveText(/^この会議への参加は終わっています。.*ホストか共同ホストが退出させたためです。/);
  await expect(button(guest, "参加をリクエスト")).toBeVisible();
  // With a new link there is nothing left to come back to.
  await openSettings(host);
  await button(host, "招待リンクを作り直す").click();
  await host.getByRole("dialog").getByRole("button", { name: "作り直す", exact: true }).click();
  await expect(host.getByRole("textbox", { name: "招待リンク" })).not.toHaveValue(link);
  await late.reload();
  for (const page of [late, guest]) {
    await expect(page.getByRole("heading", { name: "この招待リンクは使えません" })).toBeVisible();
  }
  expect((await mock.participants(mock.lastRoomId)).length).toBe(1);
});

test("the link that is copied is the one of this moment", async ({ person, mock }) => {
  const [host, coHost] = [await person("A"), await person("B")];
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(coHost, link, "相方");
  await host.evaluate(() => {
    const copied: string[] = [];
    Object.assign(window, { copied });
    navigator.clipboard.writeText = async (text) => void copied.push(text);
  });
  const copied = () => host.evaluate(() => (window as unknown as { copied: string[] }).copied);
  await openPeople(host);
  await button(host, "招待リンクをコピー").click();
  await toast(host, "リンクをコピーしました");
  expect(await copied()).toEqual([link]);
  await openSettings(coHost);
  await button(coHost, "招待リンクを作り直す").click();
  await coHost.getByRole("dialog").getByRole("button", { name: "作り直す", exact: true }).click();
  await expect(coHost.getByRole("textbox", { name: "招待リンク" })).not.toHaveValue(link);
  const now = await coHost.getByRole("textbox", { name: "招待リンク" }).inputValue();
  await button(host, "招待リンクをコピー").click();
  await expect.poll(copied).toEqual([link, now]);
  // Whoever is in the call has not noticed anything of it.
  for (const page of [host, coHost]) await isIn(page);
  expect((await mock.participants(mock.lastRoomId)).length).toBe(2);
});

/** Everybody by the role that their name says, for the one test that needs all of them. */
const cast: [Letter, string][] = [["A", "ホスト"], ["B", "共同ホスト"], ["C", "招待メンバー"]];
test("the tiles have no role, and the list has exactly one for everybody", async ({ person }) => {
  const pages = [];
  for (const [letter] of cast) pages.push(await person(letter));
  const link = await createRoom(pages[0]!, { invited: ["C"] });
  for (const [i, page] of pages.entries()) await join(page, link, `人${i + 1}`);
  await openPeople(pages[0]!);
  // By name: those who came in the same second stand in any order.
  for (const [i, [, role]] of cast.entries()) {
    const entry = people(pages[0]!, 3).getByRole("listitem").filter({ hasText: `人${i + 1}` });
    await expect(entry.locator("small")).toHaveText(role);
  }
  await expect(pages[0]!.locator("figure")).toHaveCount(3);
  await expect(pages[0]!.locator("figure").filter({ hasText: /ホスト|招待メンバー/ })).toHaveCount(0);
});
