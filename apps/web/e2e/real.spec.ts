// Against crates/server, which also serves the page, with its real recorder and Egress instead of the mock:
// scripts/with-stack.sh --server pnpm --filter @clowdermeet/web e2e
import { stat } from "node:fs/promises";
import { expect, test, type Page } from "@playwright/test";
import type { RecordingManifest } from "../src/generated/protocol";
import {
  chooseRecording,
  createRoom,
  expectPlaying,
  join,
  newPage,
  openPeople,
  openRecords,
  people,
  voiceOf,
} from "./fixtures";

/** Three in the room, each with their role, and no recorder among them. */
async function expectRoles(page: Page) {
  await openPeople(page);
  const everybody = people(page, 3).getByRole("listitem");
  for (const [name, role] of [["司会", "ホスト"], ["相方", "共同ホスト"], ["ゲスト太郎", "ゲスト"]] as const) {
    await expect(everybody.filter({ hasText: name }).getByText(role, { exact: true })).toBeVisible();
  }
}

const listButton = (page: Page) => page.getByRole("button", { name: "録画一覧" });
const media = (element: HTMLMediaElement) => ({
  time: element.seeking ? 0 : element.currentTime,
  length: element.duration,
  error: element.error?.code ?? null,
});

test("real server: record, come back after a reload, share, play, seek and save", async ({ browser }) => {
  test.setTimeout(240_000);
  const host = await newPage(browser);
  const coHost = await newPage(browser);
  const guest = await newPage(browser);
  await host.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  const links = await createRoom(host, "実サーバー確認");
  await join(host, links.host, "司会", true);
  await join(coHost, links.coHost, "相方");
  await join(guest, links.guest, "ゲスト太郎", true);
  await expectPlaying(host, "ゲスト太郎の映像");
  for (const page of [host, coHost, guest]) await expectRoles(page);
  await expect(listButton(guest)).toHaveCount(0);

  await chooseRecording(host, "音声のみ");
  await expect(guest.getByTestId("recording-notice")).toHaveText("音声のみを録音中", { timeout: 30_000 });
  await host.waitForTimeout(3000);

  // The same participant again, without being asked for a name.
  await guest.reload();
  await expect(guest.getByTestId("recording-notice")).toContainText("録音中", { timeout: 30_000 });
  await openPeople(guest);
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
  await expect(guest.getByRole("button", { name: "カメラを切る" })).toBeVisible();
  await expectPlaying(host, "ゲスト太郎の映像");
  await expectRoles(host);

  await chooseRecording(host, "映像も録画する");
  await expect(guest.getByTestId("recording-notice")).toHaveText("映像と音声を録画中", { timeout: 60_000 });
  await expectRoles(guest);
  await host.waitForTimeout(8000);

  await openRecords(host);
  const list = host.getByRole("region", { name: "録画一覧" });
  await expect(list.getByText("完了した録画はまだありません。")).toBeVisible();
  // A co-host named in advance may stop what the host started.
  await chooseRecording(coHost, "録画を停止");
  await expect(guest.getByTestId("recording-notice")).toHaveText("", { timeout: 90_000 });
  await expect(list.getByText("映像あり")).toBeVisible({ timeout: 60_000 });

  await list.getByRole("button", { name: "全員の音声（ミックス）を再生" }).click();
  await expect.poll(async () => (await list.locator("audio").evaluate(media)).time).toBeGreaterThan(0.5);
  await list.getByRole("button", { name: "映像（全員）を再生" }).click();
  const video = list.locator("video");
  await expect.poll(async () => (await video.evaluate(media)).time).toBeGreaterThan(0.5);
  expect(await video.getAttribute("src")).toMatch(/^\/api\/recordings\/[^/]+\/files\/video\.mp4$/);
  const { length } = await video.evaluate(media);
  expect(length).toBeGreaterThan(7);
  for (const target of [length - 3, 1]) {
    await video.evaluate((v: HTMLVideoElement, at) => void (v.currentTime = at), target);
    await expect.poll(async () => (await video.evaluate(media)).time).toBeGreaterThan(target + 0.3);
    expect((await video.evaluate(media)).time).toBeLessThan(target + 3);
  }
  expect((await video.evaluate(media)).error).toBeNull();

  const save = list.getByRole("link", { name: "映像（全員）を保存" });
  const address = (await save.getAttribute("href"))!;
  const downloading = host.waitForEvent("download");
  await save.click();
  const download = await downloading;
  expect(download.suggestedFilename()).toBe("video.mp4");
  const saved = (await stat(await download.path())).size;
  const whole = await host.request.head(address);
  expect(saved).toBe(Number(whole.headers()["content-length"]));
  expect(saved).toBeGreaterThan(100_000);

  // One audio file for each person, the reloaded one too, with the time away declared.
  const manifest = (await (
    await host.request.get(address.replace("video.mp4", "manifest.json"))
  ).json()) as RecordingManifest;
  expect(manifest.participants.map((track) => track.display_name).sort()).toEqual(["ゲスト太郎", "司会", "相方"].sort());
  const reloaded = manifest.participants.find((track) => track.display_name === "ゲスト太郎")!;
  const gaps = reloaded.gaps.map((gap) => gap.length_samples / manifest.sample_rate);
  console.log("gaps of the reloaded person, in seconds:", gaps);
  expect(gaps.some((seconds) => seconds > 0.2 && seconds < 10)).toBe(true);

  // Guests get the list, and lose it, as the host says. The server holds to it for the files.
  const asGuest = async () => (await guest.request.get(address, { headers: { range: "bytes=0-99" } })).status();
  expect(await asGuest()).toBe(403);
  await host.getByRole("radio", { name: "参加者全員" }).check();
  await expect(listButton(guest)).toBeVisible({ timeout: 2000 });
  await openRecords(coHost);
  await expect(coHost.getByText("録画を見たり保存したりできる人")).toContainText("参加者全員");
  expect(await asGuest()).toBe(206);
  await listButton(guest).click();
  const guests = guest.getByRole("region", { name: "録画一覧" });
  await guests.getByRole("button", { name: "映像（全員）を再生" }).click();
  await expect.poll(async () => (await guests.locator("video").evaluate(media)).time).toBeGreaterThan(0.5);
  await host.getByRole("radio", { name: "ホストと共同ホストのみ" }).check();
  await expect(listButton(guest)).toHaveCount(0, { timeout: 2000 });
  await expect(guests).toHaveCount(0);
  await expect(guest.locator(".player")).toHaveCount(0);
  expect(await asGuest()).toBe(403);

  // A guest link made during the call works.
  await coHost.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await openPeople(coHost);
  await coHost.getByRole("button", { name: "ゲストの招待リンクをコピー" }).click();
  await expect(coHost.getByText("コピーしました")).toBeVisible();
  const invited = await newPage(browser);
  await join(invited, await coHost.evaluate(() => navigator.clipboard.readText()), "後から");
  await expect(invited.locator("footer").getByText("ゲスト", { exact: true })).toBeVisible();

  await invited.goto("/join/abc%ZZ");
  await expect(invited.getByRole("heading", { name: "この招待リンクは使えません" })).toBeVisible();

  for (const page of [host, coHost, guest, invited]) await page.context().close();
});
