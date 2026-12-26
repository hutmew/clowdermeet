import type { Page } from "@playwright/test";
import {
  answerRequest,
  ask,
  createRoom,
  expect,
  expectPlaying,
  join,
  nameOf,
  openPeople,
  recordingMark,
  setGuestEntry,
  test,
} from "./fixtures";

/** Where every tile is, measured with the tile area scrolled to its top. */
const measureTiles = (page: Page) =>
  page.locator(".stage").evaluate((area) => {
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
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会", true);
  await join(guest, link, "ゲスト太郎", true);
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

/** In one step. A locator first finds the tiles and then measures them, and in between another speaker may move them. */
const boxes = (page: Page, selector: string) =>
  page.evaluate(
    (selector) =>
      [...document.querySelectorAll(selector)].map((element) => {
        const { x, y, width, height } = element.getBoundingClientRect();
        return { x, y, width, height };
      }),
    selector,
  );

test("any number of people has room in both layouts", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await join(host, link, "司会", true);
  const sizes = [[1440, 900], [1000, 600], [768, 1024], [390, 844]] as const;

  for (let count = 2; count <= 6; count++) {
    await join(await person(), link, `ゲスト${count}`, count % 2 === 0);
    await expect(host.locator(".videos figure")).toHaveCount(count);
    for (const [width, height] of sizes) {
      const where = `${count} people in ${width}x${height}`;
      await host.setViewportSize({ width, height });
      expect(await measureTiles(host), where).toMatchObject({ tiles: count, overlapping: 0, aboveReach: 0 });
      const [area] = await boxes(host, ".stage");
      const tiles = await boxes(host, ".videos figure");
      for (const tile of tiles) {
        expect(tile.width, where).toBeCloseTo(tiles[0]!.width, 0);
        expect(tile.height, where).toBeCloseTo(tiles[0]!.height, 0);
        expect(tile.x, where).toBeGreaterThanOrEqual(area!.x - 1);
        expect(tile.x + tile.width, where).toBeLessThanOrEqual(area!.x + area!.width + 1);
        expect(tile.y + tile.height, where).toBeLessThanOrEqual(area!.y + area!.height + 1);
      }
      // Whatever the last row lacks is free on both sides of it.
      const row = tiles.filter(({ y }) => Math.abs(y - tiles.at(-1)!.y) < 1);
      const left = row[0]!.x - area!.x;
      const right = area!.x + area!.width - row.at(-1)!.x - row.at(-1)!.width;
      if (count !== 4) expect(Math.abs(left - right), where).toBeLessThan(2);

      await host.keyboard.press("2");
      const small = await boxes(host, ".film figure");
      const [film] = await boxes(host, ".film");
      expect(small, where).toHaveLength(count - 1);
      for (const { width, height } of small) {
        const beside = film!.height > film!.width;
        // As in the design, where three of them fill the place.
        expect(beside ? height : width, where).toBeLessThanOrEqual((beside ? film!.height : film!.width) / 3 + 1);
        expect(beside ? height : width, where).toBeGreaterThan(60);
      }
      await host.keyboard.press("1");
    }
  }
});

/** A microphone in which somebody goes on speaking. The browser takes the beeps of its own false one for noise. */
const speakAllTheTime = (page: Page) =>
  page.addInitScript(() => {
    const open = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async (wish) => {
      if (!wish?.audio) return open(wish);
      const context = new AudioContext();
      const voice = new OscillatorNode(context, { type: "sawtooth", frequency: 180 });
      const sound = context.createMediaStreamDestination();
      voice.connect(new GainNode(context, { gain: 0.4 })).connect(sound);
      voice.start();
      return sound.stream;
    };
  });

test("the stage follows whoever speaks, and no picture goes blank on the way", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await join(host, link, "司会", true);
  const guests = [await person(), await person()] as const;
  for (const [i, guest] of guests.entries()) {
    await speakAllTheTime(guest);
    await join(guest, link, `ゲスト${i + 1}`, true);
    await guest.getByRole("button", { name: "ミュートする" }).click();
    await expectPlaying(host, `ゲスト${i + 1}の映像`);
  }
  await expect(host.locator(".videos figure")).toHaveCount(3);
  await host.evaluate(() => {
    const state = window as unknown as { blank: number };
    state.blank = 0;
    const look = () => {
      state.blank += [...document.querySelectorAll<HTMLVideoElement>(".stage video")].filter((v) => !v.videoWidth).length;
      requestAnimationFrame(look);
    };
    look();
  });
  await host.keyboard.press("2");
  const large = host.locator(".big figure");
  for (const [i, guest] of [...guests.entries(), ...guests.entries()]) {
    await guest.getByRole("button", { name: "ミュートを解除" }).click();
    await expect(large).toHaveAccessibleName(`ゲスト${i + 1}`);
    await expect(host.locator(".film figure")).toHaveCount(2);
    await expect(guest.locator("figure.active")).toHaveCount(1);
    await guest.getByRole("button", { name: "ミュートする" }).click();
    // The media server only notices the silence a while later.
    await expect(guest.locator("figure.active")).toHaveCount(0, { timeout: 250 });
  }
  await host.keyboard.press("1");
  await expect(host.locator(".videos figure")).toHaveCount(3);
  for (const name of ["ゲスト1の映像", "ゲスト2の映像", "司会（あなた）の映像"]) await expectPlaying(host, name);
  expect(await host.evaluate(() => (window as unknown as { blank: number }).blank)).toBe(0);
});

test("the side panel stands beside the pictures, or lies over them in a narrow window", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(guest, link, "ゲスト太郎");
  const panel = host.getByRole("complementary", { name: "サイドパネル" });
  await expect(host.locator(".videos figure")).toHaveCount(2);

  await host.setViewportSize({ width: 801, height: 900 });
  await openPeople(host);
  const [stage] = await boxes(host, ".stage");
  const beside = (await panel.boundingBox())!;
  expect(beside.x).toBeGreaterThanOrEqual(stage!.x + stage!.width);

  // Otherwise it would suddenly cover everybody.
  await host.setViewportSize({ width: 800, height: 900 });
  await expect(panel).toHaveCount(0);
  const before = await boxes(host, ".videos figure");
  await openPeople(host);
  expect(await boxes(host, ".videos figure")).toEqual(before);
  const over = (await panel.boundingBox())!;
  expect(over.x).toBeLessThanOrEqual(before[0]!.x);
  expect(over.width).toBeGreaterThan(700);
  await host.keyboard.press("2");
  await expect(panel).toHaveCount(0);
});

test("the whole screen, and back", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await join(host, link, "司会");
  const isFull = () => host.evaluate(() => document.fullscreenElement !== null);
  const button = host.getByRole("button", { name: "全画面を切り替える" });
  await button.click();
  await expect.poll(isFull).toBe(true);
  await button.click();
  await expect.poll(isFull).toBe(false);
  await host.getByRole("button", { name: "その他の操作" }).click();
  await host.getByRole("menuitem", { name: "全画面表示" }).click();
  await expect.poll(isFull).toBe(true);
});

test("on a phone width, the recording menu and its error stay on screen", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await join(host, link, "司会");
  await host.setViewportSize({ width: 390, height: 800 });
  mock.refuseRecording = true;

  const inside = async (role: "menu" | "alert", text?: string) => {
    const target = text ? host.getByRole(role).filter({ hasText: text }) : host.getByRole(role);
    await expect(target).toBeVisible();
    const box = (await target.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(390);
  };
  await recordingMark(host).click();
  await inside("menu");
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  await inside("alert", "この操作は許可されていません");
});

/** Nothing can be scrolled to the side. */
async function nothingSticksOut(page: Page, where: string) {
  const wide = await page.evaluate(() =>
    ["html", "#root", "main", "dialog[open]", ".panel", ".panel .scroller"]
      .flatMap((selector) => [...document.querySelectorAll(selector)])
      .filter((element) => element.scrollWidth > element.clientWidth)
      .map((element) => `${element.tagName}: ${element.scrollWidth} in ${element.clientWidth}`),
  );
  expect(wide, where).toEqual([]);
}

/** Presses a button of the open dialog, which has to be in sight in a window of this height. */
async function answerDialog(page: Page, name: string, windowHeight = 600) {
  await nothingSticksOut(page, name);
  const dialog = page.getByRole("dialog");
  const button = dialog.getByRole("button", { name, exact: true }).last();
  await button.scrollIntoViewIfNeeded();
  const { y, height } = (await button.boundingBox())!;
  expect(y, name).toBeGreaterThanOrEqual(0);
  expect(y + height, name).toBeLessThanOrEqual(windowHeight);
  await button.click();
  await expect(dialog).toHaveCount(0);
}

test("in a small and low window the pages outside a call fit, and their dialogs can be answered", async ({ person, mock }) => {
  const host = await person("A");
  const long = "とても長い名前のミーティングwithoutanyspacesinitatall".repeat(2);
  mock.accounts.add("very.long.address.of.somebody@department.example.com", "長い名前の人".repeat(10));
  await createRoom(host, { title: long, access: "everyone" });
  const meeting = `/meetings/${mock.lastRoomId}`;
  await person("A");
  await host.setViewportSize({ width: 370, height: 600 });

  const fits = (where: string) => nothingSticksOut(host, where);
  for (const [address, title] of [
    ["/", "ホーム"],
    ["/new", "ミーティングを作成"],
    [meeting, long],
    [`${meeting}/recordings`, "録画一覧"],
    ["/settings", "設定"],
    ["/accounts", "アカウント管理"],
  ] as const) {
    await host.goto(address);
    await expect(host.getByRole("heading", { level: 1, name: title, exact: true })).toBeVisible();
    // The list of meetings and the like come a moment later.
    await host.waitForLoadState("networkidle");
    await fits(address);
  }

  const press = (name: string) => host.getByRole("button", { name, exact: true }).click();
  const answer = (name: string) => answerDialog(host, name);
  const more = async (action: string) => {
    await press(`${nameOf("B")}さんの操作`);
    await host.getByRole("menuitem", { name: action, exact: true }).click();
  };
  await more("変更");
  await answer("変更");
  await more("停止する");
  await answer("停止する");
  await host.goto(meeting);
  await press("招待リンクを作り直す");
  await answer("作り直す");
  await host.goto("/settings");
  await press("ほかの端末をすべてログアウト");
  await answer("ログアウトさせる");
});

test("in a small and low window asking, answering, the settings and taking out fit too", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const stranger = await person("D");
  const long = "とても長い名前の人withoutanyspacesinitatall".repeat(2).slice(0, 60);
  const link = await createRoom(host, { guestEntry: "ask", invited: ["C"], title: "長い題名".repeat(20) });
  for (const page of [host, guest, stranger]) await page.setViewportSize({ width: 370, height: 600 });
  await guest.goto(link);
  await expect(guest.getByRole("button", { name: "参加をリクエスト" })).toBeVisible();
  await nothingSticksOut(guest, "before asking");
  await ask(guest, link, long);
  await nothingSticksOut(guest, "waiting");
  await join(host, link, "司会");
  await expect(host.getByTestId("requests-notice")).toBeVisible();
  await nothingSticksOut(host, "the line");
  await host.getByTestId("requests-notice").getByRole("button", { name: "確認する" }).click();
  await nothingSticksOut(host, "the request");
  await answerRequest(host, long, "許可");
  await expect(guest.getByRole("button", { name: "退出" })).toBeVisible();

  await host.getByRole("button", { name: "ミーティングの設定" }).click();
  await expect(host.getByRole("radio", { name: "リクエスト" })).toBeVisible();
  await answerDialog(host, "完了");
  await setGuestEntry(host, mock.lastRoomId, "open");
  await join(stranger, link, "聞く人");
  await stranger.getByRole("button", { name: "その他の操作" }).click();
  await stranger.getByRole("menuitem", { name: "ログイン" }).click();
  await expect(stranger.getByRole("dialog", { name: "ログイン" })).toBeVisible();
  await answerDialog(stranger, "閉じる");

  await openPeople(host);
  await nothingSticksOut(host, "the list");
  await host.getByRole("button", { name: `${long}さんを退出させる` }).click();
  await expect(host.getByRole("checkbox")).toBeVisible();
  await answerDialog(host, "退出させる");
  await expect(guest.getByRole("heading", { name: "会議から退出させられました" })).toBeVisible();
  await nothingSticksOut(guest, "taken out");
  await setGuestEntry(host, mock.lastRoomId, "closed");
  await guest.goto(link);
  await expect(guest.getByRole("heading", { name: "招待された人だけが参加できます" })).toBeVisible();
  await nothingSticksOut(guest, "closed");
});
