// After the call: why it is over, and the recordings there, with a player of our own.
import type { Page } from "@playwright/test";
import type { JoinResponse, RecordingAccess } from "../src/generated/protocol";
import { violations } from "./axe";
import { API_PORT } from "./ports";
import { createRoom, expect, expectPlaying, join, recordCanvas, test } from "./fixtures";
import { services } from "./mock-texts";

const shots = process.env.SCREENSHOT_DIR;
const api = (path: string) => `http://127.0.0.1:${API_PORT}/api/rooms/${path}`;

/** Joins, and returns what the server answered. The room's own buttons are the subject of other tests. */
async function enter(page: Page, url: string, name: string): Promise<JoinResponse> {
  const answer = page.waitForResponse((response) => response.url().endsWith("/join") && response.ok());
  await join(page, url, name);
  return (await answer).json() as Promise<JoinResponse>;
}

const as = ({ session_token }: JoinResponse) => ({ authorization: `Bearer ${session_token}` });

async function record(page: Page, host: JoinResponse, mode: "audio" | "video" = "audio", forMs = 0) {
  const recording = api(`${host.room_id}/recording`);
  expect((await page.request.put(recording, { headers: as(host), data: { mode } })).ok()).toBe(true);
  await page.waitForTimeout(forMs);
  expect((await page.request.delete(recording, { headers: as(host) })).ok()).toBe(true);
}

async function allow(page: Page, host: JoinResponse, recording_access: RecordingAccess) {
  const setting = api(`${host.room_id}/recording-access`);
  expect((await page.request.put(setting, { headers: as(host), data: { recording_access } })).ok()).toBe(true);
}

const leave = (page: Page) => page.getByRole("button", { name: "退出" }).click();
const files = (page: Page) => page.getByRole("region", { name: "録画一覧" });
const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const mixed = "全員の音声（ミックス）";

async function look(page: Page, name: string) {
  if (shots) await page.screenshot({ path: `${shots}/ended-${name}.png` });
  expect(await violations(page)).toEqual([]);
}

test("the recordings have a page of their own, and the way back", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host, { title: "定例会議" });
  await record(host, await enter(host, link, "司会"));
  await leave(host);

  await expect(heading(host, "会議から退出しました")).toBeFocused();
  await expect(host.getByText("定例会議")).toBeVisible();
  await expect(files(host).getByRole("heading", { name: /^\d+月\d+日 \d+:\d\d ・ \d秒$/ })).toBeVisible();
  // The picture is not there without video, and the information about the recording comes last.
  await expect(files(host).locator(".ellipsis")).toHaveText([mixed, "司会の音声", "録画情報（manifest）"]);
  await expect(files(host).getByRole("button", { name: /を再生$/ })).toHaveCount(2);
  await expect(files(host).getByRole("link", { name: /を保存$/ })).toHaveCount(3);
  await look(host, "left");

  await button(host, "録画一覧を開く").press("Enter");
  await expect(heading(host, "録画一覧")).toBeFocused();
  await expect(host.getByText("定例会議")).toBeVisible();
  await expect(files(host).getByRole("button", { name: `${mixed}を再生` })).toBeVisible();
  await expect(button(host, "もう一度参加する")).toHaveCount(0);
  await look(host, "records");
  await button(host, "退出画面に戻る").click();
  await expect(heading(host, "会議から退出しました")).toBeFocused();

  // The browser's own buttons do the same.
  await button(host, "録画一覧を開く").click();
  await host.goBack();
  await expect(heading(host, "会議から退出しました")).toBeVisible();
  await host.goForward();
  await expect(heading(host, "録画一覧")).toBeVisible();

  // After a reload it is the invite again, and the next call ends where every call ends.
  await host.reload();
  await enter(host, link, "司会");
  await leave(host);
  await expect(heading(host, "会議から退出しました")).toBeVisible();
  await button(host, "録画一覧を開く").click();
  await button(host, "退出画面に戻る").click();
  await expect(heading(host, "会議から退出しました")).toBeVisible();
  await button(host, "もう一度参加する").click();
  await expect(host.getByLabel("表示名")).toBeVisible();
});

test("a sound file is played, stopped, moved and saved with the keyboard", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await record(host, await enter(host, link, "司会"));
  await leave(host);
  const list = files(host);
  const sound = list.locator("audio");
  const playing = () => sound.evaluate((audio: HTMLAudioElement) => (audio.paused ? "paused" : "playing"));
  const at = () => sound.evaluate((audio: HTMLAudioElement) => audio.currentTime);
  const time = list.locator(".player .time");
  const position = list.getByRole("slider", { name: "再生位置" });

  await button(host, `${mixed}を再生`).press("Enter");
  await expect(list.getByRole("button", { name: "一時停止", exact: true })).toBeFocused();
  await expect(time).toHaveText(/^0:0[1-9] \/ 1:00$/);
  await look(host, "playing");
  await list.getByRole("button", { name: "再生を一時停止" }).press("Enter");
  expect(await playing()).toBe("paused");
  await expect(button(host, `${mixed}を再生`)).toBeVisible();

  await position.press("End");
  await expect(time).toHaveText("1:00 / 1:00");
  await position.press("Home");
  for (let i = 0; i < 5; i++) await position.press("ArrowRight");
  await expect(time).toHaveText("0:05 / 1:00");
  await expect(position).toHaveAttribute("aria-valuetext", "0:05 / 1:00");
  expect(await at()).toBe(5);
  await list.getByRole("button", { name: "再生を再開" }).press("Enter");
  await expect.poll(at).toBeGreaterThan(5.2);

  // It stops by itself at the end, and begins again from there.
  await position.fill("59");
  await expect(list.getByRole("button", { name: "再生を再開" })).toBeVisible();
  await expect(time).toHaveText("1:00 / 1:00");
  await list.getByRole("button", { name: "再生を再開" }).click();
  await expect(time).toHaveText(/^0:0[1-9] \/ 1:00$/);

  // One at a time.
  await button(host, "司会の音声を再生").click();
  await expect(list.locator(".player")).toHaveCount(1);
  await expect(button(host, `${mixed}を再生`)).toBeVisible();
  await expect.poll(at).toBeGreaterThan(0.2);

  // As a player asks: by the cookie, for a part.
  const asked = mock.fileRequests.filter(({ name }) => name === "mixed.wav");
  expect(asked.length).toBeGreaterThan(0);
  expect(asked.every(({ cookie, range }) => cookie && range?.startsWith("bytes="))).toBe(true);
  const download = host.waitForEvent("download");
  await list.getByRole("link", { name: "録画情報（manifest）を保存" }).press("Enter");
  expect((await download).suggestedFilename()).toBe("manifest.json");
});

test("the picture of a recording plays in its frame and on the whole screen", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  mock.videoFile = await recordCanvas(host);
  await record(host, await enter(host, link, "司会"), "video", 1000);
  await leave(host);
  await button(host, "録画一覧を開く").click();
  const list = files(host);
  await expect(list.locator(".ellipsis").first()).toHaveText("映像（全員）");
  await button(host, "映像（全員）を再生").click();
  await expectPlaying(host, "映像（全員）");
  await look(host, "picture");

  const video = list.locator("video");
  const isAlone = () => video.evaluate((v: HTMLVideoElement) => [document.fullscreenElement === v, v.controls]);
  await button(host, "全画面表示").click();
  await expect.poll(isAlone).toEqual([true, true]);
  await host.evaluate(() => document.exitFullscreen());
  await expect.poll(isAlone).toEqual([false, false]);
});

test("a file that cannot be opened says so, and can be tried again", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  mock.videoFile = Buffer.from("not a video");
  await record(host, await enter(host, link, "司会"), "video");
  await leave(host);
  const list = files(host);
  const problem = list.getByRole("alert");
  await button(host, "映像（全員）を再生").click();
  await expect(problem).toHaveText("ファイルを開けませんでした。もう一度再生してください。");
  await expect(list.locator(".player")).toHaveCount(0);
  await look(host, "fileerror");

  await host.route(/\.webm$/, (route) => route.abort());
  await button(host, "映像（全員）を再生").click();
  await expect(problem).toBeVisible();
  await button(host, `${mixed}を再生`).click();
  await expect(problem).toHaveCount(0);
  await expect(list.locator(".player")).toBeVisible();
});

test("a list that cannot be loaded says so, and is asked for again", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await enter(host, link, "司会");
  let answer!: () => void;
  const answered = new Promise<void>((done) => (answer = done));
  let works = false;
  await host.route("**/recordings", async (route) => {
    await answered;
    return works ? route.continue() : route.abort();
  });
  await leave(host);
  await expect(files(host).getByRole("status")).toHaveText("録画を読み込んでいます…");
  answer();
  await expect(files(host).getByRole("alert")).toContainText("録画一覧を取得できませんでした。");
  await look(host, "error");
  works = true;
  await button(host, "再読み込み").click();
  // Not only with the next regular request.
  await expect(files(host).getByRole("status")).toHaveText("完了した録画はまだありません。", { timeout: 2000 });
  await look(host, "empty");
});

test("a list that is there survives a request that fails, with what is being played", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await record(host, await enter(host, link, "司会"));
  await leave(host);
  await button(host, `${mixed}を再生`).click();
  const at = () => files(host).locator("audio").evaluate((audio: HTMLAudioElement) => audio.currentTime);
  await expect.poll(at).toBeGreaterThan(0.2);
  await host.route("**/recordings", (route) => route.abort());
  await expect(files(host).getByRole("alert")).toHaveText("録画一覧を取得できませんでした。");
  const before = await at();
  await expect.poll(at).toBeGreaterThan(before + 0.5);
  await host.unroute("**/recordings");
  await expect(files(host).getByRole("alert")).toHaveCount(0);
  expect(await at()).toBeGreaterThan(before + 0.5);
});

test("a session that has ended is told as that, and there is nothing to ask for again", async ({ person, mock }) => {
  const guest = await person();
  const link = await createRoom(await person("A"), { access: "everyone" });
  await enter(guest, link, "参加者E");
  await leave(guest);
  await expect(files(guest).getByRole("status")).toHaveText("完了した録画はまだありません。");
  mock.forgetSessions();
  await expect(files(guest).getByRole("alert")).toContainText("この会議への参加は終わっています。");
  await expect(button(guest, "再読み込み")).toHaveCount(0);
});

test("whoever is logged in goes on seeing the recordings after their session has ended", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await record(host, await enter(host, link, "司会"));
  await leave(host);
  mock.forgetSessions();
  await host.waitForResponse((response) => response.url().endsWith("/recordings") && response.ok());
  await button(host, `${mixed}を再生`).click();
  await expect(files(host).locator(".player")).toBeVisible();
  await expect(files(host).getByRole("alert")).toHaveCount(0);
});

test("a guest finds the recordings only for as long as the host allows it", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  const hosting = await enter(host, link, "司会");
  await enter(guest, link, "参加者E");
  await record(host, hosting);
  const refused = guest.waitForResponse((r) => r.url().endsWith("/recordings") && r.status() === 403);
  await leave(guest);
  await refused;
  // The host may still allow it. But each refusal is an error in the browser's console, so asking becomes rare.
  let asked = 0;
  guest.on("request", (request) => request.url().endsWith("/recordings") && asked++);
  const askedAgain = guest.waitForTimeout(12_000).then(() => asked);
  await expect(heading(guest, "会議から退出しました")).toBeVisible();
  await expect(files(guest)).toHaveCount(0);
  await expect(button(guest, "録画一覧を開く")).toHaveCount(0);
  await look(guest, "guest");
  expect(await askedAgain).toBe(1);

  await allow(host, hosting, "everyone");
  await button(guest, "録画一覧を開く").click();
  await button(guest, `${mixed}を再生`).click();
  await expect(files(guest).locator(".player")).toBeVisible();
  await allow(host, hosting, "hosts");
  await expect(heading(guest, "会議から退出しました")).toBeVisible();
  await expect(files(guest)).toHaveCount(0);
  await expect(guest.locator("audio")).toHaveCount(0);
});

test("a transcript opens from both lists after a call, each with the way back", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  await mock.useServices(services);
  const link = await createRoom(host, { title: "定例会議", access: "everyone" });
  const hosting = await enter(host, link, "司会");
  await enter(guest, link, "参加者E");
  await record(host, hosting);
  mock.texts.put();
  const reads = async (page: Page) => {
    await expect(heading(page, "発言録")).toBeFocused();
    await expect(page.getByText("定例会議")).toBeVisible();
    // It is not the page with an address, which a guest could not open.
    expect(new URL(page.url()).pathname).toBe("/join");
  };

  for (const page of [host, guest]) {
    await leave(page);
    await button(page, "発言録を開く").click();
    await reads(page);
    await button(page, "録画一覧に戻る").click();
    await expect(heading(page, "録画一覧")).toBeFocused();
    await button(page, "発言録を開く").click();
    await reads(page);

    // The browser's own buttons go the same way.
    await page.goBack();
    await expect(heading(page, "録画一覧")).toBeVisible();
    await page.goBack();
    await expect(heading(page, "会議から退出しました")).toBeVisible();
    await page.goForward();
    await page.goForward();
    await reads(page);
  }

  // After a reload it is the invite again, and the next call ends where every call ends.
  await host.reload();
  await host.getByLabel("表示名").fill("司会");
  await button(host, "参加する").click();
  await leave(host);
  await expect(heading(host, "会議から退出しました")).toBeVisible();
  await button(host, "録画一覧を開く").click();
  await button(host, "退出画面に戻る").click();
  await expect(heading(host, "会議から退出しました")).toBeVisible();
});

test("a transcript that is open after a call goes with the permission", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  await mock.useServices(services);
  const link = await createRoom(host, { access: "everyone" });
  const hosting = await enter(host, link, "司会");
  await enter(guest, link, "参加者E");
  await record(host, hosting);
  mock.texts.put();
  await leave(guest);
  await button(guest, "発言録を開く").click();
  await expect(heading(guest, "発言録")).toBeVisible();
  await allow(host, hosting, "hosts");
  // As the list does it.
  await expect(heading(guest, "会議から退出しました")).toBeVisible();
  await expect(button(guest, "発言録を開く")).toHaveCount(0);
});
