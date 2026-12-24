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
  const link = (label: string) => page.getByRole("textbox", { name: label }).inputValue();
  return {
    host: await link("ホスト: 司会"),
    coHost: await link("共同ホスト: 相方"),
    guest: await link("ゲスト（全員共通）"),
  };
}

export async function join(page: Page, url: string, name: string, camera = false) {
  await page.goto(url);
  await page.getByLabel("表示名").fill(name);
  if (camera) await page.getByLabel("カメラをオンにして参加").check();
  await page.getByRole("button", { name: /参加(する)?$/ }).click();
  await expect(page.getByRole("button", { name: "退出" })).toBeVisible();
}

/** What everybody is told about the voice of the person whose name contains this text. */
export const voiceOf = (page: Page, name: string) => page.getByRole("listitem").filter({ hasText: name });

/** True once the video element with this accessible name is showing moving frames. */
export async function expectPlaying(page: Page, name: string) {
  const video = page.getByLabel(name, { exact: true });
  await expect
    .poll(() => video.evaluate((v: HTMLVideoElement) => (v.videoWidth > 0 ? v.currentTime : 0)))
    .toBeGreaterThan(0.2);
}
