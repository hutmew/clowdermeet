import type { Page } from "@playwright/test";
import { violations } from "./axe";
import {
  chooseRecording,
  createRoom,
  expect,
  expectPlaying,
  join,
  openPeople,
  openRecords,
  recordingMark,
  test,
} from "./fixtures";

const shots = process.env.SCREENSHOT_DIR;

async function check(page: Page, name: string) {
  if (shots) await page.screenshot({ path: `${shots}/${name}.png` });
  expect(await violations(page)).toEqual([]);
}

test("no automatically detectable accessibility violations", async ({ person }) => {
  const host = await person();
  await host.goto("/");
  await check(host, "1-create");
  const links = await createRoom(host);
  await check(host, "2-links");

  const guest = await person();
  await guest.goto(links.guest);
  await guest.getByRole("button", { name: "カメラをオン" }).click();
  await guest.getByText("機器の設定").click();
  await expectPlaying(guest, "カメラのプレビュー");
  await check(guest, "3-prejoin");

  await join(host, links.host, "司会", true);
  await join(guest, links.guest, "ゲスト太郎", true);
  await recordingMark(host).click();
  await check(host, "4-menu");
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  await expect(recordingMark(host)).toHaveAccessibleName(/^音声のみを録音中/);
  await openPeople(host);
  await check(host, "5-recording");
  await chooseRecording(host, "録画を停止");
  await openRecords(host);
  await expect(host.getByRole("button", { name: "全員の音声（ミックス）を再生" })).toBeVisible({ timeout: 10_000 });
  await check(host, "6-list");

  await host.setViewportSize({ width: 390, height: 800 });
  await check(host, "7-narrow");
});

test("nor in the layouts, the menus and the dialog of a call", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await expect(host.getByRole("heading", { name: "ほかの参加者を待っています" })).toBeVisible();
  await check(host, "15-alone");

  await join(guest, links.guest, "ゲスト太郎", true);
  await expectPlaying(host, "ゲスト太郎の映像");
  await host.getByRole("button", { name: "その他の操作" }).click();
  await check(host, "16-more-menu");
  await host.getByRole("menuitem", { name: "レイアウト" }).click();
  await check(host, "17-layout-menu");
  await host.getByRole("menuitemradio", { name: "ステージ" }).click();
  await expect(host.locator(".big figure")).toHaveAccessibleName("ゲスト太郎");
  await check(host, "18-stage");

  await guest.getByRole("button", { name: "画面を共有" }).click();
  await expectPlaying(host, "ゲスト太郎の画面");
  await check(host, "19-shared-screen");
  await host.getByRole("button", { name: "マイクを選択" }).click();
  await check(host, "20-microphone-menu");
  await host.getByRole("menuitem", { name: "機器の設定" }).click();
  await expect(host.getByRole("dialog", { name: "機器の設定" })).toBeVisible();
  await check(host, "21-devices");
});

test("nor while nobody hears somebody who does not know why", async ({ person }) => {
  const host = await person();
  const links = await createRoom(host);
  await host.context().addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      throw new DOMException("Permission denied", "NotAllowedError");
    };
  });
  await join(host, links.host, "司会");
  await expect(host.getByRole("button", { name: "もう一度試す" })).toBeVisible();
  await check(host, "12-not-heard");
  await host.setViewportSize({ width: 390, height: 800 });
  await check(host, "13-not-heard-narrow");
});

test("nor on the screens before a call that is recorded, for coming back, for guests, for co-hosts and without an invite", async ({ person, mock }) => {
  const host = await person();
  const coHost = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(coHost, links.coHost, "相方");
  await join(guest, links.guest, "ゲスト太郎");
  await coHost.evaluate(() => {
    navigator.clipboard.writeText = () => Promise.reject(new DOMException("no", "NotAllowedError"));
  });
  await openPeople(coHost);
  await coHost.getByRole("button", { name: "ゲストの招待リンクをコピー" }).click();
  await expect(coHost.getByRole("textbox", { name: "ゲストの招待リンク" })).toBeVisible();
  await check(coHost, "8-co-host");

  await openRecords(host);
  await host.getByRole("radio", { name: "参加者全員" }).check();
  await chooseRecording(host, "音声のみ");
  const late = await person();
  await late.goto(links.guest);
  await expect(late.getByRole("button", { name: "録画中の会議に参加" })).toBeVisible();
  await check(late, "22-prejoin-recorded");
  await late.goto("/join/unknown");
  await expect(late.getByRole("heading", { name: "この招待リンクは使えません" })).toBeVisible();
  await check(late, "23-unusable-link");
  mock.interruptNext = true;
  await chooseRecording(host, "録画を停止");
  await guest.getByRole("button", { name: "退出" }).click();
  await expect(guest.getByText("この録画は途中で中断されました")).toBeVisible();
  await check(guest, "9-guest-after-leaving");

  await mock.closeApi();
  try {
    await host.reload();
    await expect(host.getByRole("status")).toContainText("自動でもう一度試します");
    await check(host, "10-returning");
  } finally {
    await mock.listenApi();
  }

  await guest.goto("/join");
  await check(guest, "11-no-invite");
  await guest.goto("/?link");
  await guest.getByLabel("招待リンク").fill("https://meet.example/");
  await check(guest, "14-link");
});
