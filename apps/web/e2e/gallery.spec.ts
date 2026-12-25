// Every view stands by itself, whatever the server and the devices do. See src/gallery. This file alone runs without
// scripts/with-stack.sh.
import { expect, test, type Page } from "@playwright/test";
import { names, sizeOf } from "../src/gallery/names";
import { violations } from "./axe";

/** The errors on the way there. */
async function open(page: Page, name: string, query = ""): Promise<string[]> {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const { width, height } = sizeOf(name);
  await page.setViewportSize({ width, height });
  await page.goto(`/gallery/${name}${query}`);
  await expect(page.locator("html"), name).toHaveAttribute("data-gallery", "ready");
  return errors;
}

test.use({ contextOptions: { reducedMotion: "reduce" } });

for (const [screen, list] of Object.entries(names)) {
  test(`the views of ${screen} stand and have no detectable accessibility violations`, async ({ page }) => {
    for (const name of list) {
      await test.step(name, async () => {
        expect.soft(await open(page, name, "?additions"), name).toEqual([]);
        expect.soft(await violations(page), name).toEqual([]);
      });
    }
  });
}

test("nor do the views that the design does not have", async ({ page }) => {
  await page.goto("/gallery");
  const list = page.locator("section").filter({ has: page.getByRole("heading", { name: "デザインにない表示" }) });
  const additions = await list.getByRole("link").allInnerTexts();
  expect(additions.length).toBeGreaterThan(0);
  for (const name of additions) {
    await test.step(name, async () => {
      expect.soft(await open(page, name), name).toEqual([]);
      expect.soft(await violations(page), name).toEqual([]);
    });
  }
});

test("a menu is worked with the keyboard and closes like one", async ({ page }) => {
  await open(page, "part-menu");
  const button = page.getByRole("button", { name: "マイクを選択" });
  const menu = page.getByRole("menu", { name: "マイク" });
  const items = menu.getByRole("menuitemradio");
  await button.click();
  await expect(menu).toHaveCount(0);

  await button.press("Enter");
  await expect(items.first()).toBeFocused();
  await expect(items.first()).toBeChecked();
  await page.keyboard.press("ArrowUp");
  await expect(menu.getByRole("menuitem", { name: "機器の設定" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(menu).toHaveCount(0);
  await expect(button).toBeFocused();

  await page.keyboard.press("Enter");
  await expect(items.nth(1)).toBeChecked();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(button).toBeFocused();

  await page.keyboard.press("Enter");
  await expect(menu).toBeVisible();
  await page.mouse.click(700, 700);
  await expect(menu).toHaveCount(0);
});

test("a dialog keeps the focus and gives it back", async ({ page }) => {
  await open(page, "part-dialog");
  const button = page.getByRole("button", { name: "機器の設定を開く" });
  const dialog = page.getByRole("dialog", { name: "機器の設定" });
  await dialog.getByRole("button", { name: "完了" }).click();
  await expect(dialog).toHaveCount(0);

  for (const close of [
    () => page.keyboard.press("Escape"),
    () => page.mouse.click(5, 5),
    () => dialog.getByRole("button", { name: "閉じる" }).click(),
  ]) {
    await button.press("Enter");
    await expect(dialog.getByRole("button", { name: "閉じる" })).toBeFocused();
    await close();
    await expect(dialog).toHaveCount(0);
    await expect(button).toBeFocused();
  }
});
