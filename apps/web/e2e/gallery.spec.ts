// Every view stands by itself, whatever the server and the devices do. See src/gallery. This file alone runs without
// scripts/with-stack.sh.
import { expect, test, type Locator, type Page } from "@playwright/test";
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
  // One of them has the thousands of lines of a long recording, and all are looked at.
  test.slow();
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
  accounts: "accounts accounts-stop accounts-menu accounts-error accounts-narrow",
  password: "password password-weak password-short password-used password-narrow",
  "app login": "app-login app-login-refused app-login-broken app-login-narrow",
};

for (const [screen, list] of Object.entries(withAccounts)) {
  test(`with accounts, the views of ${screen} are there and fit into a window of 370 by 600`, ({ page }) =>
    fit(page, list, [[370, 600]]));
}

// What came with registering and with inviting by address, with the screens that it has changed.
const withRegistering = {
  login: "login login-closed login-dialog",
  registering: `register register-link register-link-bad register-link-needed register-link-unusable register-closed
    register-closed-contact register-domain register-no-mail register-no-address register-limit register-no-mail-limit
    register-mail-away register-logged-in register-code register-code-again register-code-wrong register-code-over
    register-late register-name register-name-errors register-taken register-busy`,
  "a forgotten password": `forgot forgot-logged-in forgot-no-mail forgot-no-mail-contact forgot-code forgot-password
    forgot-password-errors`,
  "the own address": `settings settings-unproven settings-unproven-refused settings-email settings-email-errors
    settings-email-code settings-email-no-mail`,
  "the page for administrators": `accounts accounts-domains accounts-domains-empty accounts-nobody
    accounts-anybody-question accounts-no-mail accounts-no-mail-domains accounts-links accounts-new-link
    accounts-make-admin accounts-make-admin-wrong accounts-remove-admin accounts-menu accounts-many accounts-stop
    accounts-stop-admin accounts-resumed accounts-error`,
  "inviting people": `create create-people create-people-own create-people-again create-people-no-address
    create-people-unknown create-people-limit create-people-failed meeting-moved meeting-co-host`,
};

for (const [screen, list] of Object.entries(withRegistering)) {
  test(`with registering, the views of ${screen} are there and fit into small windows`, ({ page }) =>
    fit(page, list, [[370, 600], [320, 600]]));
}

// What came with transcripts: the list of the recordings, the view of one, its questions, and what people are told.
const withTranscripts = {
  "the two fields": "parts-fields",
  "the longer hint": "create create-added meeting meeting-many",
  "the list of recordings": `records-texts records-texts-guest records-texts-stop records-texts-stop-again
    records-texts-no-service`,
  "a transcript": `transcript transcript-guest transcript-none transcript-waiting transcript-working transcript-silent
    transcript-failed transcript-failed-limit transcript-failed-changed transcript-holes transcript-loading
    transcript-load-failed transcript-playing transcript-long transcript-long-words`,
  "a transcript with a new one beside it": `transcript-again-waiting transcript-again-working transcript-again-failed
    transcript-parts-working transcript-parts-failed`,
  "the lines of a transcript": `transcript-lines transcript-search transcript-search-none transcript-replace
    transcript-correcting transcript-correcting-late`,
  "a summary": `transcript-summary-none transcript-summary-none-untold transcript-summary-working
    transcript-summary-working-old transcript-summary-old transcript-summary-failed transcript-summary-short`,
  "the questions about a transcript": `transcript-ask transcript-ask-untold transcript-ask-summary-untold
    transcript-ask-no-summary transcript-ask-errors transcript-ask-changed transcript-ask-again transcript-delete
    transcript-summary-again transcript-summary-delete`,
  "a call that is recorded": "room-told room-told-three room-reading",
  "the page before a call that is recorded": "prejoin-recording-told",
};

for (const [screen, list] of Object.entries(withTranscripts)) {
  test(`with transcripts, the views of ${screen} are there and fit into small windows`, ({ page }) =>
    fit(page, list, [[370, 600], [320, 600]]));
}

// The two services for texts, which people set for themselves and administrators for everybody.
const withServices = {
  "the server": `server server-saved server-env server-lost server-refused server-speech server-speech-errors
    server-summary server-remove`,
  "the own services": `settings-services settings-services-fixed settings-services-key settings-services-password
    settings-services-remove`,
};

for (const [screen, list] of Object.entries(withServices)) {
  test(`with services, the views of ${screen} are there and fit into small windows`, ({ page }) =>
    fit(page, list, [[370, 600], [320, 600]]));
}

test("the login fits into a window that is only 480 high, on its page and in its dialog", ({ page }) =>
  fit(page, "login login-dialog", [[640, 480]]));

/** Every one of these views is there, and nothing in it is wider than the window has room for. */
async function fit(page: Page, views: string, windows: [width: number, height: number][]) {
  for (const name of views.split(/\s+/)) {
    await test.step(name, async () => {
      expect.soft(await open(page, name, "?additions"), name).toEqual([]);
      for (const [width, height] of windows) {
        await page.setViewportSize({ width, height });
        expect.soft(await tooWide(page), `${name}, ${width} by ${height}`).toEqual([]);
      }
    });
  }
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

test("the grey text of the field for an address can be read whole, however narrow the window is", async ({ page }) => {
  for (const name of ["create", "meeting", "room-settings-add"]) {
    for (const width of [1440, 655, 440, 430, 414, 390, 375, 360, 320]) {
      await page.setViewportSize({ width, height: 844 });
      await open(page, name, "?additions");
      const [text, room] = await page.getByRole("textbox", { name: "招待する人のメールアドレス" }).evaluate((field) => {
        const input = field as HTMLInputElement;
        const { font, paddingLeft, paddingRight } = getComputedStyle(input);
        const ruler = Object.assign(new OffscreenCanvas(1, 1).getContext("2d")!, { font });
        const room = input.clientWidth - parseFloat(paddingLeft) - parseFloat(paddingRight);
        return [ruler.measureText(input.placeholder).width, room];
      });
      expect.soft(text, `${name}, ${width} wide`).toBeGreaterThan(50);
      expect.soft(text, `${name}, ${width} wide`).toBeLessThanOrEqual(room!);
    }
  }
});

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

test("the field for the code has the focus, and another code is sent only when it can be", async ({ page }) => {
  await open(page, "part-code");
  const field = page.getByRole("textbox", { name: "確認コード" });
  const again = page.getByRole("button", { name: "もう一度送る" });
  await page.getByRole("button", { name: "別のメールアドレスにする" }).press("Enter");
  await expect(field).toBeFocused();
  await field.fill("0123 4567");
  await again.press("Enter");
  await expect(page.getByText("もう一度送りました。前の確認コードは使えません。")).toBeVisible();
  await expect(field).toBeFocused();
  // It keeps its place in the order of the keyboard, unlike a button that is switched off.
  await expect(again).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(again).toBeFocused();
});

test("a question with a password asks for it, and has its field ready after a wrong one", async ({ page }) => {
  await open(page, "part-question");
  const field = page.getByLabel("現在のパスワード", { exact: true });
  await page.getByRole("button", { name: "やめる" }).press("Enter");
  await page.getByRole("button", { name: "質問を開く" }).press("Enter");
  await expect(field).toBeFocused();
  await page.keyboard.press("Enter");
  expect(await field.evaluate((input: HTMLInputElement) => input.validity.valueMissing)).toBe(true);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await field.fill("not the right one");
  await page.getByRole("button", { name: "管理者にする" }).click();
  await expect(page.getByRole("alert")).toHaveText("現在のパスワードが違います。");
  await expect(field).toBeFocused();
  // It is selected, so typing replaces it.
  await page.keyboard.type("x");
  await expect(field).toHaveValue("x");
});

test("a field for one line that wraps has no line breaks, and grows with what stands in it", async ({ page }) => {
  await open(page, "parts-fields");
  const [empty, full, late] = await page.getByRole("textbox", { name: "発言" }).all();
  const height = async (field: Locator) => (await field.boundingBox())!.height;
  const [one, several] = [await height(empty!), await height(full!)];
  expect(several).toBeGreaterThan(one * 1.5);
  await empty!.fill("あ".repeat(500));
  expect(await height(empty!)).toBeGreaterThan(several);
  for (const field of [empty!, full!, late!]) {
    expect(await field.evaluate((area) => area.scrollHeight - area.clientHeight)).toBeLessThanOrEqual(0);
  }

  // What comes from elsewhere can have some. The cursor stays where it was.
  await full!.fill("前後");
  await full!.press("ArrowLeft");
  await page.keyboard.insertText("一行目\n二行目");
  await page.keyboard.insertText("と");
  await expect(full!).toHaveValue("前一行目 二行目と後");
  await expect(late!).toHaveAccessibleDescription("空にして変更すると、この発言は消えます。");
  expect(await late!.getAttribute("aria-invalid")).toBe("true");
});

test("in a field for one line Return takes it and Escape gives it up, but not while a word is composed", async ({ page }) => {
  await open(page, "parts-fields");
  const field = page.getByRole("textbox", { name: "発言" }).last();
  /** Whether somebody around the field would still do something with the last key. */
  await page.evaluate(() =>
    document.addEventListener("keydown", (event) => (document.body.dataset.free = String(!event.defaultPrevented))),
  );
  const isFree = () => page.evaluate(() => document.body.dataset.free);
  await field.fill("一度目");
  await field.press("Enter");
  await expect(field).toHaveValue("一度目");
  expect(await isFree()).toBe("false");
  await field.fill("二度目");
  await field.press("Escape");
  await expect(field).toHaveValue("一度目");
  expect(await isFree()).toBe("false");

  const keys = await page.context().newCDPSession(page);
  await field.press("End");
  await keys.send("Input.imeSetComposition", { text: "です", selectionStart: 2, selectionEnd: 2 });
  await expect(field).toHaveValue("一度目です");
  for (const key of ["Escape", "Enter"]) {
    await keys.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code: key });
    expect(await isFree(), key).toBe("true");
  }
  await expect(field).toHaveValue("一度目です");
  await keys.send("Input.insertText", { text: "です" });
  // Safari tells of the key that took the word only afterwards, with this number and nothing else.
  await field.dispatchEvent("keydown", { key: "Enter", keyCode: 229, bubbles: true, cancelable: true });
  expect(await isFree()).toBe("true");
  // So nothing of that was taken.
  await field.press("Escape");
  await expect(field).toHaveValue("一度目");
});

test("a field of several lines keeps them, and says what is wrong with them", async ({ page }) => {
  await open(page, "parts-fields");
  const [empty, , wrong] = await page.getByRole("textbox", { name: "名前や用語（任意）" }).all();
  await empty!.click();
  await page.keyboard.type("図鑑");
  await page.keyboard.press("Enter");
  await page.keyboard.type("用水路");
  await expect(empty!).toHaveValue("図鑑\n用水路");
  await expect(empty!).toHaveAccessibleDescription(/^番組名、人の名前、専門用語など/);
  await expect(wrong!).toHaveAttribute("aria-invalid", "true");
  await expect(page.getByRole("alert").first()).toHaveText(/^名前や用語には/);
});

test("a recording plays from a second that was asked for, also before the browser knows the file", async ({ page }) => {
  await open(page, "part-menu");
  await page.evaluate((path) => import(path), "/e2e/player-page.tsx");
  const audio = page.locator("audio");
  const press = (name: string) => page.getByRole("button", { name, exact: true }).click();
  const second = () => audio.evaluate(({ currentTime, paused }: HTMLAudioElement) => (paused ? -1 : currentTime));
  const isAt = async (from: number) => {
    // It goes on from there, and has not begun anywhere else.
    await expect.poll(second, `from ${from}`).toBeGreaterThan(from + 0.2);
    expect(await second(), `from ${from}`).toBeLessThan(from + 8);
    await expect(page.getByRole("button", { name: "再生を一時停止" })).toBeVisible();
  };

  await press("file 1 at 40");
  // The place is right at once, whatever the browser still has to load.
  await expect(page.getByRole("slider", { name: "再生位置" })).toHaveAttribute("aria-valuetext", /^0:4\d \/ 1:00$/);
  await isAt(40);
  await press("file 1 at 10");
  await isAt(10);
  await press("再生を一時停止");
  await expect(page.getByRole("button", { name: "再生を再開" })).toBeVisible();
  await press("file 1 at 40");
  await isAt(40);
  await press("file 2 at 10");
  await isAt(10);
  await expect(audio).toHaveCount(1);
  await press("file 1 at 0");
  await isAt(0);
});

test("four choices stand in one line at 320 pixels, and one that is switched off cannot be chosen", async ({ page }) => {
  await open(page, "part-segments");
  await page.setViewportSize({ width: 320, height: 600 });
  expect(await tooWide(page)).toEqual([]);
  for (const group of await page.getByRole("radiogroup", { name: "登録できる人" }).all()) {
    const boxes = await group.locator("label").evaluateAll((all) =>
      all.map((label) => ({ top: label.getBoundingClientRect().top, spills: label.scrollWidth > label.clientWidth })),
    );
    expect(boxes).toHaveLength(4);
    expect(new Set(boxes.map(({ top }) => top)).size).toBe(1);
    expect(boxes.some(({ spills }) => spills)).toBe(false);
    // Nor does the line go into the margin of its card.
    const [line, room] = await group.evaluate((group) => {
      const { paddingLeft, paddingRight } = getComputedStyle(group.parentElement!);
      const room = group.parentElement!.clientWidth - parseFloat(paddingLeft) - parseFloat(paddingRight);
      return [group.querySelector(".choice")!.getBoundingClientRect().width, room];
    });
    expect(line).toBeLessThanOrEqual(room!);
  }
  const [first, second] = await page.getByRole("radiogroup", { name: "登録できる人" }).all();
  await expect(second!.getByRole("radio", { name: "だれでも" })).toBeDisabled();
  await first!.getByRole("radio", { name: "拒否" }).check();
  await expect(first!.getByText(/^拒否：だれも登録できません。/)).toBeVisible();
});
