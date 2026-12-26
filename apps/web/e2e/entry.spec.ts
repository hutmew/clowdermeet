// Coming in where a guest has to be let in: asking, waiting, and everything that can come of it.
import type { Page } from "@playwright/test";
import { LIVEKIT_URL } from "./mock-server";
import {
  answerRequest,
  ask,
  chooseRecording,
  createRoom,
  expect,
  expectPlaying,
  fillLogin,
  join,
  letTimePass,
  nameOf,
  openPeople,
  people,
  setGuestEntry,
  test,
  voiceOf,
} from "./fixtures";
import { DEAD_PORT, SIGNAL_PROXY_PORT } from "./ports";

const button = (page: Page, name: string | RegExp) => page.getByRole("button", { name, exact: true });
const nameField = (page: Page) => page.getByLabel("表示名");
const role = (page: Page, name: string) => page.locator("form").getByText(name, { exact: true });
const waiting = (page: Page) => page.getByText(/^参加をリクエストしました。/);
const isIn = (page: Page) => expect(button(page, "退出")).toBeVisible();
/** The line that the host has above the pictures. */
const line = (host: Page) => host.getByTestId("requests-notice");
const hasRequests = (host: Page, count: number) =>
  count === 0
    ? expect(line(host)).toHaveCount(0)
    : expect(line(host)).toContainText(`参加のリクエストが${count}件あります。`);

/** Counts what a page sends to the media server, over any way. */
function mediaRequests(page: Page) {
  const { host } = new URL(LIVEKIT_URL);
  const sent: string[] = [];
  const note = (address: string) => {
    if (new URL(address).host === host) sent.push(address);
  };
  page.on("request", (request) => note(request.url()));
  page.on("websocket", (socket) => note(socket.url()));
  return sent;
}

test("whoever asks waits, and comes in as they have chosen once they are let in", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  const sent = mediaRequests(guest);

  await guest.goto(link);
  await expect(role(guest, "ゲスト")).toBeVisible();
  await expect(guest.getByText("参加にはホストの許可が必要です。")).toBeVisible();
  // Nor does it say that nothing is recorded, because it does not know.
  await expect(guest.getByText(/録画/)).toHaveCount(0);
  await nameField(guest).fill("  ゲスト太郎 ");
  await guest.getByText("機器の設定").click();
  const microphones = guest.getByRole("combobox", { name: "マイク" });
  const options = microphones.locator("option:not([disabled])");
  await expect(options).toHaveCount(3);
  const chosen = (await options.last().getAttribute("value"))!;
  await microphones.selectOption(chosen);
  await button(guest, "参加をリクエスト").click();

  await expect(waiting(guest)).toBeVisible();
  await expect(button(guest, "許可を待っています…")).toHaveAttribute("aria-disabled", "true");
  await expect(nameField(guest)).toHaveJSProperty("readOnly", true);
  await expect(nameField(guest)).toHaveValue("ゲスト太郎");
  // The devices still can be changed.
  await button(guest, "カメラをオン").click();
  await expectPlaying(guest, "カメラのプレビュー");
  await hasRequests(host, 1);
  expect(sent).toEqual([]);

  await answerRequest(host, "ゲスト太郎", "許可");
  await isIn(guest);
  expect(sent.length).toBeGreaterThan(0);
  await expectPlaying(host, "ゲスト太郎の映像");
  await expect(voiceOf(host, "ゲスト太郎")).toContainText("マイクON");
  await expect(voiceOf(host, "ゲスト太郎")).toContainText("ゲスト");
  await button(guest, "機器の設定").click();
  await expect(guest.getByRole("combobox", { name: "マイク" })).toHaveValue(chosen);
  await hasRequests(host, 0);
});

test("whoever is let in during a recording reads that first, and decides", async ({ person }) => {
  const host = await person("A");
  const [guest, other] = [await person(), await person()];
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await chooseRecording(host, "音声のみ");
  const sent = mediaRequests(guest);
  await ask(guest, link, "ゲスト太郎");
  await ask(other, link, "ゲスト花子");
  await expect(guest.getByText(/録画/)).toHaveCount(0);
  await hasRequests(host, 2);
  await openPeople(host);
  await button(host, "すべて許可").click();

  for (const page of [guest, other]) {
    await expect(page.getByText("参加が許可されました。")).toBeVisible();
    await expect(page.getByText("この会議は録画中です。参加すると、あなたの音声と映像も記録されます。")).toBeVisible();
  }
  // Longer than it takes to ask again.
  await guest.waitForTimeout(4000);
  expect(sent).toEqual([]);
  await expect(people(host, 1)).toBeVisible();
  await button(guest, "録画中の会議に参加").click();
  await isIn(guest);
  await expect(guest.getByTestId("recording-notice")).toContainText("録音中");

  await button(other, "やめる").click();
  await expect(button(other, "参加をリクエスト")).toBeVisible();
  await expect(other.getByText("参加が許可されました。")).toHaveCount(0);
  await expect(people(host, 2)).toBeVisible();
});

test("the button says so if the recording ends before they come in, and nothing happens without a press", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await chooseRecording(host, "音声のみ");
  await ask(guest, link, "ゲスト太郎");
  await answerRequest(host, "ゲスト太郎", "許可");
  await expect(button(guest, "録画中の会議に参加")).toBeVisible();
  await chooseRecording(host, "録画を停止");
  await expect(button(guest, "参加する")).toBeVisible();
  await guest.waitForTimeout(4000);
  await expect(people(host, 1)).toBeVisible();
  await button(guest, "参加する").click();
  await isIn(guest);
});

test("whoever is refused can ask again after a minute", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await ask(guest, link, "ゲスト太郎");
  await answerRequest(host, "ゲスト太郎", "拒否");
  await expect(guest.getByRole("alert")).toHaveText("参加は許可されませんでした。");
  const pause = button(guest, "1分後にもう一度リクエストできます");
  await expect(pause).toHaveAttribute("aria-disabled", "true");
  // Playwright would wait until it works.
  await pause.click({ force: true });
  await guest.waitForTimeout(4000);
  await hasRequests(host, 0);

  await letTimePass(guest, 1);
  await button(guest, "もう一度リクエスト").click();
  await expect(waiting(guest)).toBeVisible();
  await expect(guest.getByRole("alert")).toHaveCount(0);
  await answerRequest(host, "ゲスト太郎", "許可");
  await isIn(guest);
});

test("a request that nobody answers says what else to do, and ends after an hour", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await ask(guest, link, "ゲスト太郎");
  const late = guest.getByText("まだ返事がありません。急ぐときは、招待してくれた人に連絡してください。");
  await letTimePass(guest, 2);
  await guest.waitForTimeout(1500);
  await expect(late).toHaveCount(0);
  await letTimePass(guest, 1);
  await expect(late).toBeVisible();
  // The page never says whether there is anybody who could answer.
  await expect(guest.getByText(/ホストがいません|まだ始まって/)).toHaveCount(0);

  mock.putForward(61 * 60_000);
  await letTimePass(guest, 61);
  await expect(guest.getByText("リクエストの期限が切れました。もう一度リクエストしてください。")).toBeVisible();
  await expect(waiting(guest)).toHaveCount(0);
  await join(host, link, "司会");
  await openPeople(host);
  await host.waitForTimeout(4000);
  await expect(host.getByRole("heading", { name: "参加のリクエスト" })).toHaveCount(0);
  await button(guest, "参加をリクエスト").click();
  await hasRequests(host, 1);
});

test("a hidden page asks at once when somebody looks at it again", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  // As a browser does with a page that has been hidden for a while, only longer.
  await guest.addInitScript(() => {
    const wait = window.setTimeout.bind(window);
    window.setTimeout = ((task: () => void, ms = 0) => wait(task, ms >= 3000 ? 3_600_000 : ms)) as typeof setTimeout;
  });
  await ask(guest, link, "ゲスト太郎");
  await answerRequest(host, "ゲスト太郎", "許可");
  await guest.waitForTimeout(4000);
  await expect(waiting(guest)).toBeVisible();
  await guest.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await isIn(guest);
});

test("too many who wait are told so, and nobody asks by themselves", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  const requests = `/api/invites/${new URL(link).pathname.split("/").at(-1)}/requests`;
  for (let i = 1; i <= 20; i++) {
    expect((await guest.request.post(requests, { data: { display_name: `だれか${i}` } })).status()).toBe(200);
  }
  await guest.goto(link);
  await nameField(guest).fill("ゲスト太郎");
  await button(guest, "参加をリクエスト").click();
  const full = guest.getByRole("alert").filter({
    hasText: "参加のリクエストが多いため、今は受け付けられません。少し待ってから、もう一度お試しください。",
  });
  await expect(full).toBeVisible();
  // They have all gone, and still the page waits for somebody to press.
  mock.putForward(3 * 60_000);
  await join(host, link, "司会");
  await openPeople(host);
  await host.waitForTimeout(4000);
  await expect(host.getByRole("heading", { name: "参加のリクエスト" })).toHaveCount(0);
  await button(guest, "参加をリクエスト").click();
  await expect(waiting(guest)).toBeVisible();
  await expect(full).toHaveCount(0);
});

test("a reload goes on waiting with the same request, name and devices", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await openPeople(host);
  await ask(guest, link, "ゲスト太郎");
  await button(guest, "カメラをオン").click();
  await button(guest, "マイクをオフ").click();
  await hasRequests(host, 1);
  const requests = async () => (await host.request.get(`/api/rooms/${mock.lastRoomId}/requests`)).json();
  const before = await requests();

  await guest.reload();
  await expect(waiting(guest)).toBeVisible();
  await expect(nameField(guest)).toHaveValue("ゲスト太郎");
  await expect(button(guest, "カメラをオフ")).toBeVisible();
  await expect(button(guest, "マイクをオン")).toBeVisible();
  await guest.waitForTimeout(3500);
  expect(await requests()).toEqual(before);

  await answerRequest(host, "ゲスト太郎", "許可");
  await isIn(guest);
  await expect(voiceOf(host, "ゲスト太郎")).toContainText("音声なし");
  await expectPlaying(host, "ゲスト太郎の映像");
  // And coming back into the call needs nobody.
  await guest.reload();
  await isIn(guest);
  await hasRequests(host, 0);
});

test("of a tab and its copy the first to join is in, and the other can ask again", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await openPeople(host);
  await ask(guest, link, "ゲスト太郎");
  // Opened by the page itself, a tab gets a copy of its sessionStorage, as a duplicated one does.
  const opened = guest.waitForEvent("popup");
  await guest.evaluate((url) => void window.open(url), link);
  const copy = await opened;
  await expect(waiting(copy)).toBeVisible();
  await copy.waitForTimeout(3500);
  await hasRequests(host, 1);

  await answerRequest(host, "ゲスト太郎", "許可");
  const ended = "リクエストの期限が切れました。もう一度リクエストしてください。";
  const states = async () =>
    (await Promise.all([guest, copy].map(async (page) => {
      if (await button(page, "退出").isVisible()) return "in";
      return (await page.getByText(ended).isVisible()) ? "ended" : "neither";
    }))).sort();
  await expect.poll(states, { timeout: 15_000 }).toEqual(["ended", "in"]);
  await expect(people(host, 2)).toBeVisible();
  await host.waitForTimeout(4000);
  await expect(people(host, 2)).toBeVisible();
  await hasRequests(host, 0);
});

test("a request that is taken back is gone at once", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await ask(guest, link, "ゲスト太郎");
  await hasRequests(host, 1);
  await button(guest, "やめる").click();
  await expect(button(guest, "参加をリクエスト")).toBeVisible();
  await expect(waiting(guest)).toHaveCount(0);
  await expect(nameField(guest)).toHaveJSProperty("readOnly", false);
  // Not on the button, where a second press would ask again.
  await expect(guest.getByRole("heading", { name: "テスト放送" })).toBeFocused();
  await expect(line(host)).toHaveCount(0, { timeout: 4000 });
  await guest.reload();
  await expect(button(guest, "参加をリクエスト")).toBeVisible();
  await expect(waiting(guest)).toHaveCount(0);
});

test("without a server the page goes on waiting, and after some minutes the request is gone", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await ask(guest, link, "ゲスト太郎");
  const offline = guest.getByRole("alert").filter({
    hasText: "サーバーに接続できません。自動でもう一度試します。リクエストは2分ほど残ります。",
  });
  await mock.closeApi();
  try {
    await expect(offline).toBeVisible();
    await expect(waiting(guest)).toBeVisible();
  } finally {
    await mock.listenApi();
  }
  await expect(offline).toHaveCount(0);
  await expect(waiting(guest)).toBeVisible();

  await mock.closeApi();
  mock.putForward(3 * 60_000);
  await mock.listenApi();
  await expect(guest.getByText("リクエストの期限が切れました。もう一度リクエストしてください。")).toBeVisible();
  await expect(offline).toHaveCount(0);
});

test("whoever waits follows what the host makes of guest entry", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  await ask(guest, link, "ゲスト太郎");
  const room = mock.lastRoomId;

  await setGuestEntry(host, room, "closed");
  await expect(guest.getByRole("heading", { name: "招待された人だけが参加できます" })).toBeVisible();
  await expect(guest.getByText("ホストが、ゲストの参加を受け付けていません。招待された人は、ログインしてください。")).toBeVisible();
  await expect(nameField(guest)).toHaveCount(0);

  await setGuestEntry(host, room, "ask");
  await expect(button(guest, "参加をリクエスト")).toBeVisible();
  await expect(nameField(guest)).toHaveValue("ゲスト太郎");
  await button(guest, "参加をリクエスト").click();
  await expect(waiting(guest)).toBeVisible();
  await setGuestEntry(host, room, "open");
  await isIn(guest);
});

test("a new link ends the waiting", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await ask(guest, link, "ゲスト太郎");
  expect((await host.request.post(`/api/rooms/${mock.lastRoomId}/invite`)).status()).toBe(200);
  await expect(guest.getByRole("heading", { name: "この招待リンクは使えません" })).toBeVisible();
  await guest.reload();
  await expect(guest.getByRole("heading", { name: "この招待リンクは使えません" })).toBeVisible();
});

test("whoever logs in while they wait and is invited is in at once", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask", invited: ["C"] });
  await join(host, link, "司会");
  await openPeople(host);
  await ask(guest, link, "出演者");
  await hasRequests(host, 1);
  await button(guest, "ログイン").click();
  await expect(guest.getByRole("dialog", { name: "ログイン" })).toBeVisible();
  await fillLogin(guest, "C");
  await isIn(guest);
  await hasRequests(host, 0);
  await expect(voiceOf(host, "出演者")).toContainText("招待メンバー");
});

test("logging in before asking changes the role and the button, and keeps the rest", async ({ person }) => {
  const host = await person("A");
  const [first, second] = [await person(), await person()];
  const link = await createRoom(host, { guestEntry: "ask", coHosts: ["B"] });
  await first.goto(link);
  await expect(first.getByText("ホストと招待された人は、ログインしてください。")).toBeVisible();
  await button(first, "カメラをオン").click();
  await expectPlaying(first, "カメラのプレビュー");
  await button(first, "ログイン").click();
  await fillLogin(first, "B");
  await expect(first.getByRole("dialog")).toHaveCount(0);
  await expect(role(first, "共同ホスト")).toBeVisible();
  // It has come in place of the button.
  await expect(first.getByText(`${nameOf("B")}さんでログイン中`)).toBeFocused();
  await expect(nameField(first)).toHaveValue(nameOf("B"));
  await expect(button(first, "カメラをオフ")).toBeVisible();
  await button(first, "参加する").click();
  await isIn(first);

  // A name that somebody has typed stays, and an account that is not invited is a guest like before.
  await second.goto(link);
  await nameField(second).fill("ゲスト花子");
  await button(second, "ログイン").click();
  await fillLogin(second, "D");
  await expect(second.getByText(`${nameOf("D")}さんでログイン中`)).toBeVisible();
  await expect(role(second, "ゲスト")).toBeVisible();
  await expect(nameField(second)).toHaveValue("ゲスト花子");
  await button(second, "参加をリクエスト").click();
  await openPeople(first);
  const request = first.getByRole("listitem").filter({ hasText: "ゲスト花子" });
  await expect(request).toContainText(`ログイン中のアカウント：${nameOf("D")}`);
  await button(second, "別のアカウントでログイン").click();
  await expect(second.getByRole("dialog").getByLabel("メールアドレス")).toBeVisible();
});

test("a login in another tab counts on the page before a call too", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "closed" });
  await guest.goto(link);
  await expect(guest.getByRole("heading", { name: "招待された人だけが参加できます" })).toBeVisible();
  const other = await guest.context().newPage();
  await other.goto("/");
  await fillLogin(other, "B");
  await expect(role(guest, "共同ホスト")).toBeVisible({ timeout: 2000 });
});

test("where guests cannot come in, only a login of somebody who is invited leads to the form", async ({ person }) => {
  const host = await person("A");
  const invited = await person("C");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "closed", invited: ["C", "E"] });
  const closed = guest.getByRole("heading", { name: "招待された人だけが参加できます" });
  await guest.goto(link);
  await expect(closed).toBeFocused();
  await expect(nameField(guest)).toHaveCount(0);
  await expect(button(guest, /参加/)).toHaveCount(0);

  await button(guest, "ログイン").click();
  await fillLogin(guest, "D");
  await expect(guest.getByText(`${nameOf("D")}さんは、このミーティングに招待されていません。ホストに確認してください。`)).toBeVisible();
  await expect(closed).toBeVisible();
  await button(guest, "別のアカウントでログイン").click();
  await fillLogin(guest, "E");
  await expect(role(guest, "招待メンバー")).toBeVisible();
  await expect(nameField(guest)).toHaveValue(nameOf("E"));
  await button(guest, "参加する").click();
  await isIn(guest);

  for (const page of [host, invited]) {
    await page.goto(link);
    await button(page, "参加する").click();
    await isIn(page);
  }
});

test("a door that closes between looking and pressing is told by the page", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await guest.goto(link);
  await nameField(guest).fill("ゲスト太郎");
  await setGuestEntry(host, mock.lastRoomId, "ask");
  await button(guest, "参加する").click();
  await expect(button(guest, "参加をリクエスト")).toBeVisible({ timeout: 2000 });
  await expect(guest.getByRole("alert")).toHaveCount(0);
  await setGuestEntry(host, mock.lastRoomId, "open");
  await button(guest, "参加をリクエスト").click();
  await expect(button(guest, "参加する")).toBeVisible({ timeout: 2000 });
  await expect(guest.getByRole("alert")).toHaveCount(0);
});

test("a call server that does not answer costs nobody what they were given", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  mock.livekitUrl = `ws://127.0.0.1:${DEAD_PORT}`;
  await ask(guest, link, "ゲスト太郎");
  await answerRequest(host, "ゲスト太郎", "許可");
  const problem = guest.getByRole("alert").filter({ hasText: "通話サーバーに接続できません。" });
  await expect(problem).toBeVisible({ timeout: 30_000 });
  await button(guest, "参加する").click();
  await expect(problem).toHaveCount(0);
  await expect(problem).toBeVisible({ timeout: 30_000 });

  mock.livekitUrl = LIVEKIT_URL;
  await button(guest, "参加する").click();
  await isIn(guest);
  await expect(people(host, 2)).toBeVisible();
  await hasRequests(host, 0);
});

test("whoever reloads instead comes in without asking again, too", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  mock.livekitUrl = `ws://127.0.0.1:${DEAD_PORT}`;
  await ask(guest, link, "ゲスト太郎");
  await answerRequest(host, "ゲスト太郎", "許可");
  await expect(guest.getByRole("alert").filter({ hasText: "通話サーバーに接続できません。" })).toBeVisible({ timeout: 30_000 });
  mock.livekitUrl = LIVEKIT_URL;
  await guest.reload();
  await isIn(guest);
  await expect(people(host, 2)).toBeVisible();
});

const recorded = (page: Page) => page.getByText("この会議は録画中です。参加すると、あなたの音声と映像も記録されます。");

for (const way of ["press", "reload"] as const) {
  test(`a recording that has begun since the connection failed is read about before a ${way} leads in`, async ({ person, mock }) => {
    const host = await person("A");
    const guest = await person();
    const link = await createRoom(host, { guestEntry: "ask" });
    await join(host, link, "司会");
    mock.livekitUrl = `ws://127.0.0.1:${DEAD_PORT}`;
    await ask(guest, link, "ゲスト太郎");
    await answerRequest(host, "ゲスト太郎", "許可");
    await expect(guest.getByRole("alert").filter({ hasText: "通話サーバーに接続できません。" })).toBeVisible({ timeout: 30_000 });
    await button(guest, "マイクをオフ").click();
    // Nobody tells the page any more, so it does not claim to know.
    await expect(guest.getByText(/録画/)).toHaveCount(0);

    mock.livekitUrl = LIVEKIT_URL;
    await chooseRecording(host, "音声のみ");
    const sent = mediaRequests(guest);
    if (way === "press") await button(guest, "参加する").click();
    else await guest.reload();
    await expect(recorded(guest)).toBeVisible();
    await expect(nameField(guest)).toHaveValue("ゲスト太郎");
    await expect(button(guest, "マイクをオン")).toBeVisible();
    // Longer than it takes to ask again.
    await guest.waitForTimeout(4500);
    await expect(recorded(guest)).toBeVisible();
    expect(sent).toEqual([]);
    await openPeople(host);
    await expect(people(host, 1)).toBeVisible();
    await button(guest, "録画中の会議に参加").click();
    await isIn(guest);
    await expect(people(host, 2)).toBeVisible();
    // Whoever has been in comes back by themselves.
    await guest.reload();
    await isIn(guest);
  });
}

test("a recording that begins between looking and pressing is told by the page", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会");
  await guest.goto(link);
  await nameField(guest).fill("ゲスト太郎");
  await expect(guest.getByText("現在、録画はしていません。")).toBeVisible();
  await guest.route("**/api/invites/*", (route) => route.abort());
  await chooseRecording(host, "音声のみ");
  const sent = mediaRequests(guest);
  await button(guest, "参加する").click();
  await expect(recorded(guest)).toBeVisible();
  await expect(guest.getByText("現在、録画はしていません。")).toHaveCount(0);
  expect(sent).toEqual([]);
  await button(guest, "録画中の会議に参加").click();
  await isIn(guest);
});

test("after a failed connection the same name goes on with what it has, and another one comes in anew", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  mock.livekitUrl = `ws://127.0.0.1:${DEAD_PORT}`;
  await host.goto(link);
  await button(host, "参加する").click();
  await expect(host.getByRole("alert").filter({ hasText: "通話サーバーに接続できません。" })).toBeVisible({ timeout: 30_000 });
  // Another name is another person, so the kept session is not used for it.
  const asked: string[] = [];
  host.on("request", (request) => request.method() === "POST" && asked.push(new URL(request.url()).pathname.split("/").at(-1)!));
  await button(host, "参加する").click();
  await expect.poll(() => asked).toEqual(["rejoin"]);
  await expect(button(host, "参加する")).toBeVisible({ timeout: 30_000 });
  await host.getByLabel("表示名").fill("司会");
  await button(host, "参加する").click();
  await expect.poll(() => asked).toEqual(["rejoin", "join"]);
});

test("after leaving they have to ask again, after a reload or a lost connection they do not", async ({ person, mock }) => {
  test.setTimeout(150_000);
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { guestEntry: "ask" });
  await join(host, link, "司会");
  mock.livekitUrl = `ws://127.0.0.1:${SIGNAL_PROXY_PORT}`;
  await ask(guest, link, "ゲスト太郎");
  await answerRequest(host, "ゲスト太郎", "許可");
  await isIn(guest);
  await guest.reload();
  await isIn(guest);
  mock.setSignal(false);
  await expect(guest.getByRole("heading", { name: "ミーティングに戻っています" })).toBeVisible({ timeout: 80_000 });
  mock.setSignal(true);
  await isIn(guest);
  await hasRequests(host, 0);

  await button(guest, "退出").click();
  await button(guest, "もう一度参加する").click();
  await expect(button(guest, "参加をリクエスト")).toBeVisible();
  await guest.waitForTimeout(3500);
  await hasRequests(host, 0);
});

for (const [entry, what] of [
  ["ask", "asks again"],
  ["closed", "does not come in"],
] as const) {
  test(`a guest who was away for more than ten minutes ${what}`, async ({ person, mock }) => {
    const host = await person("A");
    const guest = await person();
    const link = await createRoom(host);
    await join(host, link, "司会");
    await openPeople(host);
    await join(guest, link, "ゲスト太郎");
    await setGuestEntry(host, mock.lastRoomId, entry);
    // The page thinks that it was only a moment.
    await guest.goto("about:blank");
    await expect(people(host, 1)).toBeVisible();
    mock.putForward(11 * 60_000);
    await guest.goto(link);
    if (entry === "ask") await expect(button(guest, "参加をリクエスト")).toBeVisible();
    else await expect(guest.getByRole("heading", { name: "招待された人だけが参加できます" })).toBeVisible();
    // The page says it all, without an error on top.
    await expect(guest.getByRole("alert")).toHaveCount(0);
    // With the session forgotten it does not try again by itself.
    let tries = 0;
    guest.on("request", (request) => request.url().endsWith("/rejoin") && tries++);
    await guest.reload();
    await guest.waitForTimeout(1500);
    expect(tries).toBe(0);
  });
}
