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

// The pages for somebody with an account, asking to come in, and what came with them. Each list is one screen.
const withAccounts = {
  login: "login login-error login-wait login-busy login-narrow login-dialog login-dialog-stranger",
  home: `home home-empty home-loading home-unreachable home-stale home-many home-menu home-link-unusable
    home-copy-failed home-narrow home-many-narrow`,
  create: `create create-empty create-added create-full create-full-scrolled create-error create-busy create-closed
    create-alone create-people-loading create-people-failed create-narrow`,
  meeting: `meeting-created meeting meeting-co-host meeting-replaced meeting-new-link meeting-copy-failed meeting-error
    meeting-many meeting-narrow meeting-new-link-narrow`,
  "any page": `page-loading page-unreachable page-forbidden records-home ended-removed ended-home missing
    missing-narrow`,
  prejoin: `prejoin-loading prejoin-invalid prejoin-logged-in prejoin-invited prejoin-logged-in-guest prejoin-guest-open
    prejoin-ask prejoin-waiting prejoin-waiting-late prejoin-waiting-offline prejoin-let-in-recorded prejoin-refused
    prejoin-refused-again prejoin-ended prejoin-full prejoin-ask-narrow prejoin-waiting-narrow prejoin-waiting-h600
    prejoin-closed prejoin-closed-stranger prejoin-closed-narrow`,
  room: `room-request-add room-requests-add room-requests-full-add room-requests-add-narrow room-settings-add
    room-settings-co-add room-settings-add-narrow room-settings-add-h600 room-remove-open-add room-remove-ask-add
    room-remove-closed-add room-remove-invited-add room-login-add room-people-invited-add room-guest-menu-add`,
  settings: "settings settings-errors settings-changed settings-many settings-end-others settings-narrow",
  accounts: `accounts accounts-link accounts-edit accounts-stop accounts-new-link accounts-menu accounts-error
    accounts-narrow`,
  password: "password password-weak password-short password-used password-narrow",
  "app login": "app-login app-login-refused app-login-broken app-login-narrow",
};

for (const [screen, list] of Object.entries(withAccounts)) {
  test(`with accounts, the views of ${screen} are there and fit into a window of 370 by 600`, async ({ page }) => {
    for (const name of list.split(/\s+/)) {
      await test.step(name, async () => {
        expect.soft(await open(page, name, "?additions"), name).toEqual([]);
        await page.setViewportSize({ width: 370, height: 600 });
        expect.soft(await tooWide(page), name).toEqual([]);
      });
    }
  });
}

/** Whatever scrolls sideways, or would if it could. */
function tooWide(page: Page): Promise<string[]> {
  return page.evaluate(() =>
    ["html", "#root", "main", ".scroller", ".invited", "dialog[open]", "[role=menu]"]
      .flatMap((selector) => [...document.querySelectorAll(selector)].map((element) => ({ selector, element })))
      .filter(({ element }) => element.scrollWidth > element.clientWidth)
      .map(({ selector, element }) => `${selector}: ${element.scrollWidth} in ${element.clientWidth}`),
  );
}

test("the notice about old data keeps its distance from the line above it, however wide the window is", async ({ page }) => {
  await open(page, "home-stale");
  for (const width of [1440, 800, 655, 390, 370]) {
    await page.setViewportSize({ width, height: 900 });
    const distance = await page.evaluate(() => {
      const edges = (selector: string) => document.querySelector(selector)!.getBoundingClientRect();
      const notice = edges(".files > .notice");
      return { above: notice.top - edges(".files > h2").bottom, below: edges(".files > ul").top - notice.bottom };
    });
    expect.soft(distance.above, `above, ${width} wide`).toBeCloseTo(14, 1);
    expect.soft(distance.below, `below, ${width} wide`).toBeCloseTo(4, 1);
  }
});

test("why a link could not be checked breaks after a sentence or a comma, not inside a word", async ({ page }) => {
  await open(page, "prejoin-unreachable");
  for (const width of [1440, 655, 390, 370]) {
    await page.setViewportSize({ width, height: 844 });
    const lines = await linesOf(page, "main [role=alert]");
    expect.soft(lines.length, `${width} wide`).toBeGreaterThan(1);
    expect.soft(lines.filter((line) => !/[。、]$/.test(line)), `${width} wide`).toEqual([]);
  }
});

/** The text of an element, line by line as it stands on the page. */
function linesOf(page: Page, selector: string): Promise<string[]> {
  return page.evaluate((selector) => {
    const lines: { top: number; text: string }[] = [];
    const texts = document.createTreeWalker(document.querySelector(selector)!, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    for (let node = texts.nextNode(); node; node = texts.nextNode()) {
      for (const [i, letter] of [...node.textContent!].entries()) {
        range.setStart(node, i);
        range.setEnd(node, i + 1);
        const { top } = range.getBoundingClientRect();
        const line = lines.at(-1);
        if (line && Math.abs(line.top - top) < 3) line.text += letter;
        else lines.push({ top, text: letter });
      }
    }
    return lines.map(({ text }) => text);
  }, selector);
}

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
