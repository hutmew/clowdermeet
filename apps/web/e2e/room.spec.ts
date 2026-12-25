// What somebody sees of the room itself: what is open, what is large, and how long it has been going on.
import type { Page } from "@playwright/test";
import { createRoom, expect, expectPlaying, join, openPeople, people, recordingMark, test } from "./fixtures";

const panel = (page: Page) => page.getByRole("complementary", { name: "サイドパネル" });
const layout = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const large = (page: Page) => page.locator(".big figure");

test("it starts without the side panel, and shows nothing that the app cannot do yet", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await expect(host.getByRole("heading", { name: "ほかの参加者を待っています" })).toBeVisible();
  await join(guest, links.guest, "ゲスト太郎");
  await expect(host.getByRole("heading", { name: "ほかの参加者を待っています" })).toHaveCount(0);

  for (const page of [host, guest]) {
    await expect(panel(page)).toHaveCount(0);
    await openPeople(page);
    await expect(people(page, 2)).toBeVisible();
    await expect(page.getByRole("button", { name: /字幕|AI|発言/ })).toHaveCount(0);
    await expect(page.locator("main")).not.toContainText(/AI|字幕|発言録/);
  }
  await panel(host).getByRole("button", { name: "パネルを閉じる" }).press("Enter");
  await expect(panel(host)).toHaveCount(0);
  await expect(host.getByRole("button", { name: "参加者 2", exact: true })).toBeFocused();
  await openPeople(host);
  await host.keyboard.press("Escape");
  await expect(panel(host)).toHaveCount(0);

  await host.getByRole("button", { name: "その他の操作" }).click();
  const source = host.getByRole("menuitem", { name: "ソースコード" });
  // Not pressed: tests stay on this computer.
  await expect(source).toHaveAttribute("href", /^https:\/\//);
  await expect(source).toHaveAttribute("rel", /\bnoopener\b/);
  await expect(host.getByRole("menuitem").last()).toHaveText("ソースコード");
});

test("the keyboard goes into the side panel that it has opened, and never behind it", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
  const opener = host.getByRole("button", { name: "参加者 2", exact: true });
  const tab = (name: RegExp) => panel(host).getByRole("button", { name });

  await opener.press("Enter");
  await expect(tab(/^参加者/)).toBeFocused();
  await tab(/^録画一覧/).press("Enter");
  await expect(tab(/^録画一覧/)).toBeFocused();
  await host.keyboard.press("Escape");
  await expect(opener).toBeFocused();
  await host.getByRole("button", { name: "その他の操作" }).press("Enter");
  await host.getByRole("menuitem", { name: "録画一覧" }).press("Enter");
  await expect(tab(/^録画一覧/)).toBeFocused();
  // Each layout has its own panel. Nobody has asked for this one now.
  await layout(host, "ステージ").press("Enter");
  await expect(panel(host)).toHaveCount(0);
  await layout(host, "グリッド").press("Enter");
  await expect(panel(host)).toBeVisible();
  await expect(layout(host, "グリッド")).toBeFocused();

  await host.setViewportSize({ width: 390, height: 844 });
  await expect(panel(host)).toHaveCount(0);
  await opener.press("Enter");
  await expect(tab(/^参加者/)).toBeFocused();
  const stops: string[] = [];
  for (let i = 0; i < 25; i++) {
    await host.keyboard.press("Tab");
    const covered = await host.evaluate(() => {
      const stop = document.activeElement!;
      const { x, y, width, height } = stop.getBoundingClientRect();
      const seen = document.elementFromPoint(x + width / 2, y + height / 2);
      return seen && (stop.contains(seen) || seen.contains(stop)) ? "" : (stop.getAttribute("aria-label") ?? stop.outerHTML);
    });
    if (covered) stops.push(covered);
  }
  expect(stops).toEqual([]);
  await host.keyboard.press("Escape");
  await expect(host.getByRole("button", { name: "ゲスト太郎を大きく表示" })).toHaveCount(1);
});

test("Tab leads out of a menu to what stands beside its button", async ({ person }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  const button = (name: string) => host.getByRole("button", { name, exact: true });
  const menus = [
    { opener: recordingMark(host), before: host.getByRole("link", { name: /^clowdermeet/ }), after: button("グリッド") },
    { opener: button("マイクを選択"), before: button("ミュートする"), after: button("カメラを入れる") },
    { opener: button("その他の操作"), before: button("参加者 1"), after: button("退出") },
  ];
  for (const { opener, before, after } of menus) {
    for (const [key, next] of [["Tab", after], ["Shift+Tab", before]] as const) {
      await opener.press("Enter");
      await expect(host.getByRole("menu")).toBeVisible();
      await host.keyboard.press(key);
      await expect(host.getByRole("menu")).toHaveCount(0);
      await expect(next).toBeFocused();
    }
  }
});

test("the running time goes on after a reload", async ({ person }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  const seconds = async () => {
    const [minutes, rest] = (await host.getByRole("timer", { name: "通話時間" }).innerText()).split(":").map(Number);
    return minutes! * 60 + rest!;
  };
  expect(await seconds()).toBeLessThan(5);
  await expect.poll(seconds).toBeGreaterThan(5);
  await host.reload();
  await expect(host.getByRole("button", { name: "退出" })).toBeVisible();
  expect(await seconds()).toBeGreaterThan(5);
});

test("the others stand in the order in which they came, also for somebody who comes back", async ({ person }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  let last = host;
  for (const name of ["一人目", "二人目", "三人目", "四人目"]) {
    // The media server only knows the second.
    await host.waitForTimeout(1100);
    last = await person();
    await join(last, links.guest, name);
  }
  const names = (page: Page) => page.locator(".videos figcaption .ellipsis");
  await expect(names(host)).toHaveText(["一人目", "二人目", "三人目", "四人目", "司会"]);
  for (let i = 0; i < 2; i++) {
    await last.reload();
    await expect(names(last)).toHaveText(["司会", "一人目", "二人目", "三人目", "四人目"]);
  }
});

test("everybody in the same size, or one of them large", async ({ person }) => {
  const host = await person();
  const coHost = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(coHost, links.coHost, "相方");
  await join(guest, links.guest, "ゲスト太郎");
  await expect(host.locator(".videos figure")).toHaveCount(3);
  await expect(layout(host, "グリッド")).toHaveAttribute("aria-pressed", "true");

  await host.keyboard.press("2");
  await expect(layout(host, "ステージ")).toHaveAttribute("aria-pressed", "true");
  await expect(large(host)).toHaveCount(1);
  await host.keyboard.press("1");
  await expect(large(host)).toHaveCount(0);
  // Not behind an open menu.
  await host.getByRole("button", { name: "その他の操作" }).click();
  await host.keyboard.press("2");
  await expect(host.getByRole("menu")).toBeVisible();
  await expect(large(host)).toHaveCount(0);
  await host.keyboard.press("Escape");

  // Pinning somebody leads to the stage, and there they stay whoever speaks.
  await host.getByRole("button", { name: "相方を大きく表示" }).press("Enter");
  await expect(large(host)).toHaveAccessibleName("相方");
  await expect(layout(host, "ステージ")).toHaveAttribute("aria-pressed", "true");
  await host.waitForTimeout(3000);
  await expect(large(host)).toHaveAccessibleName("相方");
  // The button changes its place with the person, and the keyboard goes along.
  for (const name of ["ゲスト太郎", "相方"]) {
    await host.getByRole("button", { name: `${name}を大きく表示` }).press("Enter");
    await expect(large(host)).toHaveAccessibleName(name);
    await expect(large(host).getByRole("button", { name: "固定を解除" })).toBeFocused();
  }
  await coHost.getByRole("button", { name: "退出" }).click();
  await expect(large(host)).toHaveAccessibleName("ゲスト太郎");
});

test("sharing the screen shows it large to everybody, and says when it is over", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会", true);
  await join(guest, links.guest, "ゲスト太郎", true);
  await guest.getByRole("button", { name: "画面を共有" }).click();
  await expect(guest.getByText("画面を共有しています")).toBeVisible();
  await expectPlaying(host, "ゲスト太郎の画面");
  await expectPlaying(host, "ゲスト太郎の映像");
  // Stopped in the browser's own bar, not with the button here.
  await guest.evaluate(() => {
    const screen = [...document.querySelectorAll("video")].find((video) => video.getAttribute("aria-label")?.endsWith("の画面"));
    const [track] = (screen!.srcObject as MediaStream).getVideoTracks();
    track!.stop();
    track!.dispatchEvent(new Event("ended"));
  });
  await expect(guest.getByText("画面共有を停止しました")).toBeVisible();
  await expect(guest.getByRole("button", { name: "画面を共有" })).toBeVisible();
  await expect(host.getByLabel("ゲスト太郎の画面", { exact: true })).toHaveCount(0);
});
