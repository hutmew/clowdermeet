import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, createRoom, expectPlaying, join, test } from "./fixtures";

const shots = process.env.SCREENSHOT_DIR;

async function check(page: Page, name: string) {
  if (shots) await page.screenshot({ path: `${shots}/${name}.png` });
  const { violations } = await new AxeBuilder({ page }).analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`)).toEqual([]);
}

test("no automatically detectable accessibility violations", async ({ person }) => {
  const host = await person();
  await host.goto("/");
  await check(host, "1-create");
  const links = await createRoom(host);
  await check(host, "2-links");

  const guest = await person();
  await guest.goto(links.guest);
  await guest.getByLabel("カメラをオンにして参加").check();
  await expectPlaying(guest, "カメラのプレビュー");
  await check(guest, "3-prejoin");

  await join(host, links.host, "司会", true);
  await join(guest, links.guest, "ゲスト太郎", true);
  await host.getByRole("button", { name: "録画を開始" }).click();
  await check(host, "4-menu");
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  await expect(host.getByRole("button", { name: "録画を停止" })).toBeVisible();
  await check(host, "5-recording");
  await host.getByRole("button", { name: "録画を停止" }).click();
  await host.getByRole("button", { name: "録画一覧" }).click();
  await expect(host.getByRole("button", { name: "全員の音声（ミックス）を再生" })).toBeVisible({ timeout: 10_000 });
  await check(host, "6-list");

  await host.setViewportSize({ width: 390, height: 800 });
  await check(host, "7-narrow");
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

test("nor on the screens for coming back, for guests, for co-hosts and without an invite", async ({ person, mock }) => {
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
  await coHost.getByRole("button", { name: "ゲストの招待リンクをコピー" }).click();
  await expect(coHost.getByRole("textbox", { name: "ゲストの招待リンク" })).toBeVisible();
  await check(coHost, "8-co-host");

  await host.getByRole("radio", { name: "参加者全員" }).check();
  await host.getByRole("button", { name: "録画を開始" }).click();
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  mock.interruptNext = true;
  await host.getByRole("button", { name: "録画を停止" }).click();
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
});
