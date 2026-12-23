// Against crates/server, which also serves the page, with its real recorder and Egress instead of the mock:
// scripts/with-stack.sh --server pnpm --filter @ai-meet/web e2e
import { expect, test, type Page } from "@playwright/test";
import { createRoom, expectPlaying, join, newPage } from "./fixtures";

/** Three in the room, each with their role, and no recorder among them. */
async function expectRoles(page: Page) {
  const people = page.getByRole("region", { name: "参加者（3人）" });
  for (const [name, role] of [["司会", "ホスト"], ["相方", "共同ホスト"], ["ゲスト太郎", "ゲスト"]] as const) {
    await expect(people.getByRole("listitem").filter({ hasText: name }).getByText(role, { exact: true })).toBeVisible();
  }
}

test("real server: roles, record audio, add video, stop, list and play", async ({ browser }) => {
  const host = await newPage(browser);
  const coHost = await newPage(browser);
  const guest = await newPage(browser);
  const links = await createRoom(host, "実サーバー確認");
  await join(host, links.host, "司会", true);
  await join(coHost, links.coHost, "相方");
  await join(guest, links.guest, "ゲスト太郎", true);
  await expectPlaying(host, "ゲスト太郎の映像");
  for (const page of [host, coHost, guest]) await expectRoles(page);

  await host.getByRole("button", { name: "録画を開始" }).click();
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  await expect(guest.getByTestId("recording-notice")).toHaveText("このミーティングは録音中です（音声のみ）", {
    timeout: 30_000,
  });
  await host.waitForTimeout(3000);
  await host.getByRole("button", { name: "映像も録画する" }).click();
  await expect(guest.getByTestId("recording-notice")).toHaveText("このミーティングは録画中です（映像と音声）", {
    timeout: 60_000,
  });
  await expectRoles(guest);
  await host.waitForTimeout(5000);

  await host.getByRole("button", { name: "録画一覧" }).click();
  const list = host.getByRole("region", { name: "録画一覧" });
  await expect(list.getByText("完了した録画はまだありません。")).toBeVisible();
  // A co-host named in advance may stop what the host started.
  await coHost.getByRole("button", { name: "録画を停止" }).click();
  await expect(guest.getByTestId("recording-notice")).toHaveText("", { timeout: 90_000 });
  await expect(list.getByText("映像あり")).toBeVisible({ timeout: 10_000 });

  await list.getByRole("button", { name: "全員の音声（ミックス）を再生" }).click();
  await expect
    .poll(() => list.locator("audio").evaluate((a: HTMLAudioElement) => a.currentTime))
    .toBeGreaterThan(0.5);
  await list.getByRole("button", { name: "映像（全員）を再生" }).click();
  await expect
    .poll(() => list.locator("video").evaluate((v: HTMLVideoElement) => (v.videoWidth > 0 ? v.currentTime : 0)))
    .toBeGreaterThan(0.5);

  for (const page of [host, coHost, guest]) await page.context().close();
});
