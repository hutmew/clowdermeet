import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import { expect, createRoom, join, test } from "./fixtures";

/** A short real video for the mock to serve: nothing on this machine can encode one outside a browser. */
async function recordCanvas(page: Page): Promise<Buffer> {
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

test("keyboard: audio recording, upgrade to video, stop, list and playback", async ({ person, mock }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  mock.videoFile = await recordCanvas(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
  // So that the guest may see the list later on.
  await host.getByRole("radio", { name: "参加者全員" }).check();

  const record = host.getByRole("button", { name: "録画を開始" });
  await record.focus();
  await host.keyboard.press("Enter");
  await expect(host.getByRole("menuitem", { name: "音声のみ" })).toBeFocused();
  await host.keyboard.press("ArrowDown");
  await expect(host.getByRole("menuitem", { name: "映像あり" })).toBeFocused();
  await host.keyboard.press("Escape");
  await expect(host.getByRole("menu")).toHaveCount(0);
  await expect(record).toBeFocused();
  await host.keyboard.press("Enter");
  await host.keyboard.press("Enter");

  const stop = host.getByRole("button", { name: "録画を停止" });
  await expect(stop).toBeFocused();
  await expect(host.getByTestId("elapsed")).toHaveText(/0:0[1-9]/);
  await expect(stop).toHaveAccessibleDescription(/0:0\d/);
  for (const page of [host, guest]) {
    await expect(page.getByTestId("recording-notice")).toHaveText("このミーティングは録音中です（音声のみ）");
    await expect(page.getByRole("timer")).toHaveText(/0:0\d/);
  }
  await expect(guest.getByRole("button", { name: /録画を/ })).toHaveCount(0);

  // A late joiner is told before joining.
  const late = await person();
  await late.goto(links.coHost);
  await expect(late.getByText("このミーティングは現在録画（録音）中です")).toBeVisible();
  await late.getByLabel("表示名").fill("相方");
  await late.getByRole("button", { name: "録画中のミーティングに参加" }).click();
  await expect(late.getByTestId("recording-notice")).toContainText("録音中");
  await expect(late.getByRole("button", { name: "録画を停止" })).toBeVisible();

  await host.getByRole("button", { name: "映像も録画する" }).press("Enter");
  await expect(guest.getByTestId("recording-notice")).toContainText("映像の録画を準備しています");
  await expect(guest.getByTestId("recording-notice")).toHaveText("このミーティングは録画中です（映像と音声）");
  await expect(host.getByRole("button", { name: "映像も録画する" })).toHaveCount(0);
  await expect(stop).toBeFocused();

  await host.keyboard.press("Enter");
  await expect(record).toBeVisible();
  await expect(record).toBeFocused();
  for (const page of [host, guest, late]) await expect(page.getByTestId("recording-notice")).toHaveText("");

  await guest.getByRole("button", { name: "録画一覧" }).click();
  const list = guest.getByRole("region", { name: "録画一覧" });
  await expect(list.getByText("映像あり")).toBeVisible({ timeout: 10_000 });
  await list.getByRole("button", { name: "全員の音声（ミックス）を再生" }).click();
  await expect
    .poll(() => list.locator("audio").evaluate((a: HTMLAudioElement) => a.currentTime))
    .toBeGreaterThan(0.2);
  await list.getByRole("button", { name: "映像（全員）を再生" }).click();
  await expect
    .poll(() => list.locator("video").evaluate((v: HTMLVideoElement) => (v.videoWidth === 320 ? v.currentTime : 0)))
    .toBeGreaterThan(0.2);
  const download = guest.waitForEvent("download");
  await list.getByRole("link", { name: "司会の音声を保存" }).click();
  expect((await download).suggestedFilename()).toBe("host.wav");

  // The list is still there after leaving.
  await guest.getByRole("button", { name: "退出" }).click();
  await expect(guest.getByRole("region", { name: "録画一覧" }).getByText("映像あり")).toBeVisible();
});

test("an open list gets the video as soon as a stop that was answered early is finished", async ({ person, mock }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  mock.videoFile = await recordCanvas(host);
  mock.holdVideo = true;
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
  await host.getByRole("radio", { name: "参加者全員" }).check();
  await host.getByRole("button", { name: "録画を開始" }).click();
  await host.getByRole("menuitem", { name: "映像あり" }).click();
  await expect(guest.getByTestId("recording-notice")).toHaveText("このミーティングは録画中です（映像と音声）");
  await guest.getByRole("button", { name: "録画一覧" }).click();
  const list = guest.getByRole("region", { name: "録画一覧" });

  await host.getByRole("button", { name: "録画を停止" }).click();
  await expect(guest.getByTestId("recording-notice")).toHaveText("録画を停止しています");
  await expect(host.getByRole("button", { name: "停止しています" })).toHaveAttribute("aria-disabled", "true");
  await expect(list.getByText("映像を処理しています")).toBeVisible();
  const manifest = async () => {
    const download = guest.waitForEvent("download");
    await list.getByRole("link", { name: "録画情報（manifest）を保存" }).click();
    return JSON.parse(await readFile(await (await download).path(), "utf8"));
  };
  expect(await manifest()).toEqual({ videos: [] });

  // Just after one of the regular requests, so that the next one is five seconds away.
  await guest.waitForResponse((r) => r.url().endsWith("/recordings"));
  await mock.finishVideo();
  await expect(list.getByText("映像あり")).toBeVisible({ timeout: 2000 });
  await expect(list.getByRole("button", { name: "映像（全員）を再生" })).toBeVisible();
  await expect(host.getByRole("button", { name: "録画を開始" })).toBeVisible();
  // Not the copy that was loaded before the video was added.
  expect(await manifest()).toEqual({ videos: ["composite.webm"] });
});

test("lost video is announced while audio goes on, and explained after the stop", async ({ person, mock }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
  await host.getByRole("button", { name: "録画を開始" }).click();
  await host.getByRole("menuitem", { name: "映像あり" }).click();
  await expect(guest.getByTestId("recording-notice")).toHaveText("このミーティングは録画中です（映像と音声）");

  await mock.loseVideo();
  for (const page of [host, guest]) {
    await expect(page.getByTestId("recording-notice")).toHaveText(
      "このミーティングは録音中です（音声のみ）。失われた映像があります。音声の録音は続いています",
    );
    await expect(page.getByRole("timer")).toBeVisible();
  }
  await expect(host.getByRole("button", { name: "映像も録画する" })).toBeVisible();

  await host.getByRole("button", { name: "録画を停止" }).click();
  await expect(guest.getByTestId("recording-notice")).toContainText("音声はすべて保存されています");
  await expect(host.getByRole("button", { name: "録画を開始" })).toBeVisible();
});

test("the elapsed time does not depend on this computer's clock", async ({ person }) => {
  const host = await person();
  const behind = await person();
  const ahead = await person();
  for (const [page, shift] of [[behind, -300_000], [ahead, 300_000]] as const) {
    await page.context().addInitScript((ms) => {
      const real = Date.now;
      Date.now = () => real() + ms;
    }, shift);
  }
  const links = await createRoom(host);
  await join(behind, links.host, "司会");
  await join(ahead, links.guest, "ゲスト太郎");

  await behind.getByRole("button", { name: "録画を開始" }).click();
  await behind.getByRole("menuitem", { name: "音声のみ" }).click();
  for (const page of [behind, ahead]) await expect(page.getByRole("timer")).toHaveText(/^0:0[1-9]$/);
  await expect(behind.getByTestId("elapsed")).toHaveText(/^0:0[1-9]$/);
});

test("a refusal by the server is shown", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  mock.refuseRecording = true;
  await host.getByRole("button", { name: "録画を開始" }).click();
  await host.getByRole("menuitem", { name: "映像あり" }).click();
  await expect(host.getByRole("alert").filter({ hasText: "この操作は許可されていません" })).toBeVisible();
  await expect(host.getByTestId("recording-notice")).toHaveText("");
});
