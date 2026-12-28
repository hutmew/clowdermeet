// The page that Egress records, without Egress and in a newer Chromium. e2e/failure.test.ts has the real one.
import type { Page } from "@playwright/test";
import { createRoom, expect, join, test } from "./fixtures";
import { LIVEKIT_URL } from "./mock-server";
import { Relay } from "./relay";
// @ts-expect-error untyped script shared with the rest of the repository
import { signToken } from "../../../scripts/livekit-token.mjs";

/** The longest time in ms without a new picture during the next `ms`. */
function longestStandstill(page: Page, ms: number): Promise<number> {
  return page.locator(".tile canvas").evaluate(async (canvas: HTMLCanvasElement, ms) => {
    const small = new OffscreenCanvas(64, 36).getContext("2d", { willReadFrequently: true })!;
    const begin = performance.now();
    let [longest, since, last] = [0, begin, ""];
    while (performance.now() - begin < ms) {
      const now = await new Promise<number>((next) => requestAnimationFrame(next));
      small.drawImage(canvas, 0, 0, 64, 36);
      const picture = small.getImageData(0, 0, 64, 36).data.join();
      if (picture !== last) [since, last] = [now, picture];
      longest = Math.max(longest, now - since);
    }
    return longest;
  }, ms);
}

const relay = new Relay();
const secondRelay = new Relay();
const brokenWay = new Relay();
const longWay = new Relay({ delayMs: 150, loseOneIn: 50 });
test.afterAll(() => [relay, secondRelay, brokenWay, longWay].forEach((each) => each.close()));
/** infra/compose.yaml gives the media this port. */
const mediaPort = Number(new URL(LIVEKIT_URL).port) + 2;

/** Opens the page and waits until it wants to be recorded. */
async function open(recorder: Page, room: string) {
  const video = { roomJoin: true, room, recorder: true, hidden: true, canPublish: false };
  const token: string = signToken({ identity: "EG_test", video });
  const started = recorder.waitForEvent("console", (message) => message.text() === "START_RECORDING");
  await recorder.goto(`/egress/?${new URLSearchParams({ url: LIVEKIT_URL, token })}`);
  await started;
}

type Counts = { requests: number; tracks: number };

/** Counts how often the page, which has not been opened yet, asks for a whole picture and begins with a track. */
async function count(page: Page): Promise<() => Promise<Counts>> {
  await page.addInitScript(() => {
    const counts = { requests: 0, tracks: 0 };
    Object.assign(window, { counts });
    const { postMessage } = MessagePort.prototype;
    MessagePort.prototype.postMessage = function (...message: unknown[]) {
      counts.requests++;
      return Reflect.apply(postMessage, this, message);
    };
    const { createElement } = Document.prototype;
    Document.prototype.createElement = function (this: Document, ...options: unknown[]) {
      // Each track gets a new one.
      if (options[0] === "video") counts.tracks++;
      return Reflect.apply(createElement, this, options);
    } as typeof createElement;
  });
  return () => page.evaluate(() => (window as unknown as { counts: Counts }).counts);
}

test("a camera goes on soon after pictures were lost for good", async ({ person, mock }) => {
  const [host, recorder] = [await person("A"), await person()];
  const link = await createRoom(host);
  await join(host, link, "司会", true);
  await relay.takeOver(recorder, mediaPort);
  await open(recorder, mock.lastRoomId);
  // The page begins anew with the same track when the camera has been off.
  const tile = recorder.locator(".tile");
  await host.getByRole("button", { name: "カメラを切る" }).click();
  await expect(tile).not.toHaveClass(/live/);
  await host.getByRole("button", { name: "カメラを入れる" }).click();
  await expect(tile).toHaveClass(/live/);

  const height = () => tile.locator("canvas").evaluate((canvas: HTMLCanvasElement) => canvas.height);
  await expect.poll(height).toBe(720);
  expect(await longestStandstill(recorder, 3000)).toBeLessThan(500);
  // Some pictures are needed by none of the others, but never four in a row.
  relay.losePictures(4);
  const standstill = await longestStandstill(recorder, 800);
  expect(standstill).toBeGreaterThan(200);
  // Chromium alone takes 3 s.
  expect(standstill).toBeLessThan(600);
  expect(await height()).toBe(720);
});

test("a camera that has needed a whole picture already goes on as soon when pictures are lost after that", async ({ person, mock }) => {
  const [host, recorder] = [await person("A"), await person()];
  const link = await createRoom(host);
  await join(host, link, "司会", true);
  await secondRelay.takeOver(recorder, mediaPort);
  const counts = await count(recorder);
  await recorder.addInitScript(() => {
    const { requestVideoFrameCallback } = HTMLVideoElement.prototype;
    HTMLVideoElement.prototype.requestVideoFrameCallback = function (callback) {
      const show: VideoFrameRequestCallback = (now, picture) => {
        if ("holdBack" in window) requestVideoFrameCallback.call(this, show);
        else callback(now, picture);
      };
      return requestVideoFrameCallback.call(this, show);
    };
  });
  await open(recorder, mock.lastRoomId);
  expect(await longestStandstill(recorder, 2000)).toBeLessThan(500);
  const before = await counts();
  // As at the start of many tracks: pictures come and are not shown, but not for so long that it begins anew. A real
  // loss would make the media server send small and few pictures for the next seconds.
  await recorder.evaluate(async () => {
    Object.assign(window, { holdBack: true });
    await new Promise((over) => setTimeout(over, 500));
    delete (window as { holdBack?: true }).holdBack;
  });
  await recorder.waitForTimeout(1000);
  expect(await counts()).toEqual({ requests: before.requests + 1, tracks: before.tracks });

  secondRelay.losePictures(4);
  const standstill = await longestStandstill(recorder, 1500);
  expect(standstill).toBeGreaterThan(200);
  expect(standstill).toBeLessThan(600);
  expect(await counts()).toEqual({ requests: before.requests + 2, tracks: before.tracks });
});

test("a camera whose pictures are held back is asked for again", async ({ person, mock }) => {
  const [host, recorder] = [await person("A"), await person()];
  const link = await createRoom(host);
  await join(host, link, "司会", true);
  await recorder.addInitScript(() => {
    const { requestVideoFrameCallback } = HTMLVideoElement.prototype;
    let first: HTMLVideoElement | null = null;
    HTMLVideoElement.prototype.requestVideoFrameCallback = function (callback) {
      first ??= this;
      return this === first && "holdBack" in window ? 0 : requestVideoFrameCallback.call(this, callback);
    };
  });
  await open(recorder, mock.lastRoomId);
  await recorder.evaluate(() => Object.assign(window, { holdBack: true }));
  await recorder.waitForTimeout(3000);
  expect(await longestStandstill(recorder, 1000)).toBeLessThan(500);
});

test("a camera that was away begins anew and shows its last picture until then", async ({ person, mock }) => {
  const [host, recorder] = [await person("A"), await person()];
  const link = await createRoom(host);
  await join(host, link, "司会", true);
  const counts = await count(recorder);
  await brokenWay.takeOver(recorder, mediaPort);
  await open(recorder, mock.lastRoomId);
  await recorder.waitForTimeout(2000);
  const before = await counts();
  const withoutPicture = recorder.locator(".tile").evaluate(async (tile) => {
    let frames = 0;
    for (const end = performance.now() + 8000; performance.now() < end; ) {
      await new Promise((next) => requestAnimationFrame(next));
      // The new one is under the old one until it has a picture. The media server ends a track with 8 x 8 black ones.
      const shown = [...tile.querySelectorAll("canvas")].at(-1);
      if (!tile.classList.contains("live") || !shown || shown.width === 8) frames++;
    }
    return frames;
  });
  // For about two seconds.
  brokenWay.losePictures(45);
  expect(await withoutPicture).toBe(0);
  expect((await counts()).tracks).toBe(before.tracks + 1);
  expect(await longestStandstill(recorder, 1000)).toBeLessThan(500);
});

test("a camera that gives a picture only now and then is left alone", async ({ person, mock }) => {
  const [host, recorder] = [await person("A"), await person()];
  await host.addInitScript(() => {
    const { mediaDevices } = navigator;
    const { getUserMedia } = mediaDevices;
    mediaDevices.getUserMedia = async (wanted) => {
      if (!wanted?.video) return getUserMedia.call(mediaDevices, wanted);
      const canvas = Object.assign(document.createElement("canvas"), { width: 1280, height: 720 });
      const draw = canvas.getContext("2d")!;
      let picture = 0;
      setInterval(() => {
        draw.fillStyle = picture++ % 2 ? "#2a6" : "#26a";
        draw.fillRect(0, 0, 1280, 720);
      }, 1400);
      return canvas.captureStream();
    };
  });
  const link = await createRoom(host);
  await join(host, link, "司会", true);
  const counts = await count(recorder);
  await open(recorder, mock.lastRoomId);
  await expect(recorder.locator(".tile")).toHaveClass(/live/);
  const before = await counts();
  await recorder.waitForTimeout(15_000);
  expect((await counts()).tracks).toBe(before.tracks);
});

test("a shared screen that rarely changes is left alone", async ({ person, mock }) => {
  const [host, recorder] = [await person("A"), await person()];
  const link = await createRoom(host);
  await join(host, link, "司会");
  await host.evaluate(() => {
    navigator.mediaDevices.getDisplayMedia = async () => {
      const canvas = Object.assign(document.createElement("canvas"), { width: 1280, height: 720 });
      const draw = canvas.getContext("2d")!;
      let slide = 0;
      const next = () => {
        draw.fillStyle = slide++ % 2 ? "#2a6" : "#26a";
        draw.fillRect(0, 0, 1280, 720);
        setTimeout(next, 300 + Math.random() * 700);
      };
      next();
      return canvas.captureStream();
    };
  });
  await host.getByRole("button", { name: "画面を共有" }).click();
  const counts = await count(recorder);
  await open(recorder, mock.lastRoomId);
  const before = await counts();
  await recorder.waitForTimeout(30_000);
  expect(await counts()).toEqual(before);
});

test("a shared screen that is no longer shown is forgotten", async ({ person, mock }) => {
  const [host, coHost, recorder] = [await person("A"), await person("B"), await person()];
  const link = await createRoom(host);
  await join(host, link, "司会");
  // The media server knows only the second in which somebody came.
  await host.waitForTimeout(1000);
  await join(coHost, link, "相方");
  const counts = await count(recorder);
  await open(recorder, mock.lastRoomId);
  const share = (page: Page) => page.getByRole("button", { name: "画面を共有" }).click();
  await share(coHost);
  await expect(recorder.locator(".tile.live", { hasText: "相方の画面" })).toBeVisible();
  const before = await counts();
  // Both go on, and the page shows the screen of whoever came first.
  await share(host);
  await expect(recorder.locator(".tile.live", { hasText: "司会の画面" })).toBeVisible();
  await recorder.waitForTimeout(5000);
  expect(await counts()).toEqual({ requests: before.requests, tracks: before.tracks + 1 });
});

test("a camera that is far away is seldom asked for a whole picture", async ({ person, mock }) => {
  const [host, recorder] = [await person("A"), await person()];
  await longWay.takeOver(host, mediaPort);
  const link = await createRoom(host);
  await join(host, link, "司会", true);
  const counts = await count(recorder);
  await open(recorder, mock.lastRoomId);
  const before = await counts();
  // It often waits for a packet that has to be sent again.
  expect(await longestStandstill(recorder, 25_000)).toBeGreaterThan(300);
  const after = await counts();
  // Twice at most in this time. A subscription that was made again begins with a new track, which counts anew.
  expect(after.requests - before.requests).toBeLessThanOrEqual(2 * (1 + after.tracks - before.tracks));
});