import { test as base, expect, type Browser, type BrowserContext, type Page } from "@playwright/test";
import { LIVEKIT_URL, MockServer } from "./mock-server";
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

export async function newPage(browser: Browser): Promise<Page> {
  const context = await browser.newContext({ baseURL: process.env.CLOWDERMEET_SERVER ?? WEB_ORIGIN, locale: "ja-JP" });
  await fakeScreen(context);
  return context.newPage();
}

export const test = base.extend<{ person: () => Promise<Page> }, { mock: MockServer }>({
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
    mock.livekitUrl = LIVEKIT_URL;
    mock.refuseRecording = false;
    mock.holdVideo = false;
    mock.interruptNext = false;
    mock.fileRequests = [];
    const pages: Page[] = [];
    await use(async () => {
      const page = await newPage(browser);
      pages.push(page);
      return page;
    });
    for (const page of pages) await page.context().close();
  },
});

export { expect };

export type Links = { host: string; coHost: string; guest: string };

export async function createRoom(page: Page, title = "テスト放送"): Promise<Links> {
  await page.goto("/");
  await page.getByLabel("ミーティング名").fill(title);
  await page.getByLabel("ホストの名前").fill("司会");
  await page.getByRole("button", { name: "共同ホストを追加" }).click();
  await page.getByLabel("共同ホスト1の名前").fill("相方");
  await page.getByRole("button", { name: "作成してリンクを発行" }).click();
  const link = (whose: string) => page.getByRole("textbox", { name: `${whose}のリンク`, exact: true }).inputValue();
  return {
    host: await link("ホスト 司会"),
    coHost: await link("共同ホスト 相方"),
    guest: await link("ゲスト"),
  };
}

export async function join(page: Page, url: string, name: string, camera = false) {
  await page.goto(url);
  await page.getByLabel("表示名").fill(name);
  if (camera) await page.getByRole("button", { name: "カメラをオン" }).click();
  await page.getByRole("button", { name: /参加(する)?$/ }).click();
  await expect(page.getByRole("button", { name: "退出" })).toBeVisible();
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
