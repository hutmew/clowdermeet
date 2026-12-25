import type { Page } from "@playwright/test";
import { createRoom, expect, expectPlaying, join, openPeople, recordingMark, test } from "./fixtures";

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
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会", true);
  const sizes = [[1440, 900], [1000, 600], [768, 1024], [390, 844]] as const;

  for (let count = 2; count <= 6; count++) {
    await join(await person(), links.guest, `ゲスト${count}`, count % 2 === 0);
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
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会", true);
  const guests = [await person(), await person()] as const;
  for (const [i, guest] of guests.entries()) {
    await speakAllTheTime(guest);
    await join(guest, links.guest, `ゲスト${i + 1}`, true);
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
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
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
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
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
  await recordingMark(host).click();
  await inside("menu");
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  await inside("alert", "この操作は許可されていません");
});
