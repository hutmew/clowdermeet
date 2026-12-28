import { test as base, expect, type Browser, type BrowserContext, type Page } from "@playwright/test";
import type {
  CreateRoomRequest,
  GuestEntry,
  Meeting,
  RecordingAccess,
  RecordingId,
  RecordingList,
} from "../src/generated/protocol";
import { MockServer } from "./mock-server";
import { WEB_ORIGIN } from "./ports";

/** Screen sharing is replaced by a drawn canvas, so the real screen is never captured. */
export async function fakeScreen(context: BrowserContext) {
  await context.addInitScript(() => {
    if (!navigator.mediaDevices) return;
    navigator.mediaDevices.getDisplayMedia = async () => {
      const canvas = Object.assign(document.createElement("canvas"), { width: 640, height: 360 });
      const draw = canvas.getContext("2d")!;
      let frame = 0;
      setInterval(() => {
        draw.fillStyle = frame++ % 2 ? "#2a6" : "#26a";
        draw.fillRect(0, 0, 640, 360);
      }, 100);
      return canvas.captureStream(10);
    };
  });
}

/** A browser of its own, in which nobody is logged in. */
export async function newPage(browser: Browser): Promise<Page> {
  const context = await browser.newContext({ baseURL: process.env.CLOWDERMEET_SERVER ?? WEB_ORIGIN, locale: "ja-JP" });
  await fakeScreen(context);
  return context.newPage();
}

/** Those who have an account at the beginning of every test. A is the administrator. */
export type Letter = "A" | "B" | "C" | "D" | "E" | "F";
const letters: Letter[] = ["A", "B", "C", "D", "E", "F"];

export const nameOf = (letter: Letter) => `参加者${letter}`;
export const emailOf = (letter: Letter) => `${letter.toLowerCase()}@example.com`;
export const passwordOf = (letter: Letter) => `seven quiet lanterns ${letter}`;
/** What the mock has of it, for what only a test can do there. */
export const accountOf = (mock: MockServer, letter: Letter) =>
  mock.accounts.all.find(({ email }) => email === emailOf(letter))!;

/** Without the form, which login.spec.ts looks at. The page has the login from the next request on. */
export async function logIn(page: Page, letter: Letter) {
  const answer = await page.request.post("/api/login", { data: { email: emailOf(letter), password: passwordOf(letter) } });
  expect(answer.status()).toBe(200);
}

/** With the form that stands on this page, or in the dialog over it. */
export async function fillLogin(page: Page, letter: Letter) {
  const password = page.getByLabel("パスワード", { exact: true });
  await page.getByLabel("メールアドレス").fill(emailOf(letter));
  await password.fill(passwordOf(letter));
  // The page below the dialog has a button of this name too.
  await page.locator("form").filter({ has: password }).getByRole("button", { name: "ログイン", exact: true }).click();
}

type Fixtures = {
  /** Another browser. With a letter that account is logged in in it, without one nobody is. */
  person: (letter?: Letter) => Promise<Page>;
};

export const test = base.extend<Fixtures, { mock: MockServer }>({
  mock: [
    async ({}, use) => {
      const mock = new MockServer();
      await mock.start();
      await use(mock);
      await mock.stop();
    },
    { scope: "worker" },
  ],
  person: async ({ browser, mock }, use) => {
    await mock.reset();
    for (const letter of letters) {
      mock.accounts.add(emailOf(letter), nameOf(letter), {
        password: passwordOf(letter),
        email_proven: true,
        is_admin: letter === "A",
      });
    }
    const pages: Page[] = [];
    await use(async (letter) => {
      const page = await newPage(browser);
      pages.push(page);
      if (letter) await logIn(page, letter);
      return page;
    });
    for (const page of pages) await page.context().close();
  },
});

export { expect };

type RoomOptions<Who> = {
  title?: string;
  coHosts?: Who[];
  /** Without the mark of a co-host. */
  invited?: Who[];
  /** Without it guests come in without asking, unlike in a meeting that somebody makes on the page. */
  guestEntry?: GuestEntry;
  access?: RecordingAccess;
};

/** Like `createMeeting`, for the accounts of the mock. B is a co-host if nothing else is said. */
export const createRoom = (host: Page, { coHosts = ["B"], invited = [], ...more }: RoomOptions<Letter> = {}) =>
  createMeeting(host, { coHosts: coHosts.map(emailOf), invited: invited.map(emailOf), ...more });

/**
 * A meeting of whoever is logged in on this page, without the form for it, which home.spec.ts looks at. Its people go
 * by their addresses. Returns its one link.
 */
export async function createMeeting(host: Page, options: RoomOptions<string>): Promise<string> {
  const { title = "テスト放送", coHosts = [], invited = [], guestEntry = "open", access = "hosts" } = options;
  const listed = (emails: string[], co_host: boolean) => emails.map((email) => ({ email, co_host }));
  const data: CreateRoomRequest = {
    title,
    invited: [...listed(coHosts, true), ...listed(invited, false)],
    guest_entry: guestEntry,
    recording_access: access,
  };
  const answer = await host.request.post("/api/rooms", { data });
  expect(answer.status()).toBe(200);
  return ((await answer.json()) as Meeting).url;
}

export async function join(page: Page, url: string, name: string, camera = false) {
  await page.goto(url);
  await page.getByLabel("表示名").fill(name);
  if (camera) await page.getByRole("button", { name: "カメラをオン" }).click();
  await page.getByRole("button", { name: /参加(する)?$/ }).click();
  await expect(page.getByRole("button", { name: "退出" })).toBeVisible();
}

/** Asks to come in, in a meeting where a guest has to. Afterwards this page waits. */
export async function ask(page: Page, url: string, name: string) {
  await page.goto(url);
  await page.getByLabel("表示名").fill(name);
  await page.getByRole("button", { name: "参加をリクエスト" }).click();
  await expect(page.getByText(/^参加をリクエストしました。/)).toBeVisible();
}

/** What the host or a co-host in the call says to somebody who has asked under this name. */
export async function answerRequest(page: Page, name: string, answer: "許可" | "拒否") {
  await openPeople(page);
  await page.getByRole("button", { name: `${name}さんの参加を${answer}`, exact: true }).click();
}

/** Without the dialog for it, as another device or the page of the meeting does. */
export async function setGuestEntry(page: Page, roomId: string, guest_entry: GuestEntry) {
  const answer = await page.request.put(`/api/rooms/${roomId}/guest-entry`, { data: { guest_entry } });
  expect(answer.status()).toBe(200);
}

/** A recording of this meeting that is over, without a call for it. The host of the meeting is logged in on this page. */
export async function recordOnce(host: Page, roomId: string): Promise<RecordingId> {
  const recording = `/api/rooms/${roomId}/recording`;
  expect((await host.request.put(recording, { data: { mode: "audio" } })).status()).toBe(200);
  expect((await host.request.delete(recording)).status()).toBe(200);
  const { recordings } = (await (await host.request.get(`${recording}s`)).json()) as RecordingList;
  return recordings.at(-1)!.id;
}

/** What the page takes for the time from now on, and after every reload. */
export async function letTimePass(page: Page, minutes: number) {
  const shift = (ms: number) => {
    const now = Date.now;
    Date.now = () => now() + ms;
  };
  await page.addInitScript(shift, minutes * 60_000);
  await page.evaluate(shift, minutes * 60_000);
}

/** A short real video for the mock to serve: nothing on this machine can encode one outside a browser. */
export async function recordCanvas(page: Page): Promise<Buffer> {
  const base64 = await page.evaluate(async () => {
    const canvas = Object.assign(document.createElement("canvas"), { width: 320, height: 180 });
    const draw = canvas.getContext("2d")!;
    const recorder = new MediaRecorder(canvas.captureStream(10), { mimeType: "video/webm" });
    const chunks: Blob[] = [];
    recorder.ondataavailable = (e) => chunks.push(e.data);
    recorder.start();
    for (let i = 0; i < 10; i++) {
      draw.fillStyle = i % 2 ? "#963" : "#369";
      draw.fillRect(0, 0, 320, 180);
      await new Promise((done) => setTimeout(done, 100));
    }
    await new Promise((done) => {
      recorder.onstop = done;
      recorder.stop();
    });
    const bytes = new Uint8Array(await new Blob(chunks).arrayBuffer());
    return btoa(String.fromCharCode(...bytes));
  });
  return Buffer.from(base64, "base64");
}

/** The side panel is closed whenever somebody comes in, also after a reload. */
export async function openPeople(page: Page) {
  const button = page.getByRole("button", { name: /^参加者 \d+$/ });
  if ((await button.getAttribute("aria-expanded")) === "false") await button.click();
}

export async function openRecords(page: Page) {
  await openPeople(page);
  await page.getByRole("button", { name: "録画一覧" }).click();
}

/** The list of everybody in the call. It is in the side panel. */
export const people = (page: Page, count: number) => page.getByRole("region", { name: `参加者　${count}人` });

/** What a host or co-host starts and stops the recording with. Its name says how far it is. */
export const recordingMark = (page: Page) => page.locator("header").getByRole("button", { name: /録画|録音/ });

/** For everybody. */
export const recordingTime = (page: Page) => page.locator("header .rec").getByRole("timer");

export async function chooseRecording(page: Page, choice: "音声のみ" | "映像あり" | "映像も録画する" | "録画を停止") {
  await recordingMark(page).click();
  await page.getByRole("menuitem", { name: choice }).click();
}

/** What everybody is told about the voice of the person whose name contains this text. The list has to be open. */
export const voiceOf = (page: Page, name: string) => page.getByRole("listitem").filter({ hasText: name });

/** True once the video element with this accessible name is showing moving frames. */
export async function expectPlaying(page: Page, name: string) {
  const video = page.getByLabel(name, { exact: true });
  await expect
    .poll(() => video.evaluate((v: HTMLVideoElement) => (v.videoWidth > 0 ? v.currentTime : 0)))
    .toBeGreaterThan(0.2);
}
