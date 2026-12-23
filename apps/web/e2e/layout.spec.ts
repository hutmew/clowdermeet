import type { Page } from "@playwright/test";
import { expect, createRoom, expectPlaying, join, test } from "./fixtures";

/** Where every tile is, measured with the tile area scrolled to its top. */
const measureTiles = (page: Page) =>
  page.getByRole("main", { name: "映像" }).evaluate((area) => {
    area.scrollTop = 0;
    const top = area.getBoundingClientRect().top;
    const boxes = [...area.querySelectorAll("figure")].map((tile) => tile.getBoundingClientRect());
    const overlapping = boxes.flatMap((a, i) =>
      boxes
        .slice(i + 1)
        .filter((b) => a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1),
    );
    const bottom = Math.max(...boxes.map((b) => b.bottom));
    return {
      tiles: boxes.length,
      overlapping: overlapping.length,
      aboveReach: boxes.filter((b) => b.top < top - 1).length,
      belowReach: bottom - top > area.scrollHeight + 1,
    };
  });

test("a shared screen and the camera tiles never cover each other", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会", true);
  await join(guest, links.guest, "ゲスト太郎", true);
  await guest.getByRole("button", { name: "画面を共有" }).click();
  await expectPlaying(host, "ゲスト太郎の画面");

  for (const [width, height] of [[1280, 720], [1440, 900], [1920, 1080], [1000, 600]] as const) {
    await host.setViewportSize({ width, height });
    expect(await measureTiles(host), `${width}x${height}`).toEqual({
      tiles: 3,
      overlapping: 0,
      aboveReach: 0,
      belowReach: false,
    });
  }
});

test("on a phone width, the recording menu and its error stay on screen", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await host.setViewportSize({ width: 390, height: 800 });
  mock.refuseRecording = true;

  const inside = async (role: "menu" | "alert", text?: string) => {
    const target = text ? host.getByRole(role).filter({ hasText: text }) : host.getByRole(role);
    await expect(target).toBeVisible();
    const box = (await target.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(390);
  };
  await host.getByRole("button", { name: "録画を開始" }).click();
  await inside("menu");
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  await inside("alert", "この操作は許可されていません");
});
