// The reader too: it has to notice what a picture does not show, or shows wrongly.
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import type * as Playwright from "@playwright/test";
import { chromium, quiet } from "./people.ts";
import { readPeople, readText, roleNames, showsName, type Picture, type Read } from "./reading.ts";

const { host, co_host: coHost, guest } = roleNames;

describe("reading", () => {
  let browser: Playwright.Browser;
  let page: Playwright.Page;
  const folder = mkdtempSync(join(tmpdir(), "clowdermeet-reading-"));
  let pictures = 0;

  before(async () => {
    browser = await chromium.launch({ channel: "chromium", args: quiet });
    page = await browser.newPage({ viewport: { width: 640, height: 360 }, deviceScaleFactor: 2 });
  });
  after(async () => {
    await browser.close();
    rmSync(folder, { recursive: true });
  });

  async function show(html: string): Promise<Picture> {
    await page.setContent(`<body style="margin: 0; background: #101d28; color: white; font: 13px sans-serif">${html}`);
    const path = join(folder, `${pictures++}.png`);
    await page.screenshot({ path });
    return { path, ...page.viewportSize()! };
  }

  describe("a list of people", () => {
    const line = (n: number) => ({ x: 0, y: 65 * n, width: 300, height: 65 });
    const lines = [line(0), line(1), line(2)];
    const list = { x: 0, y: 0, width: 300, height: 195 };
    const listOf = (people: [string, string][]) =>
      show(people.map(([name, role]) => `<p style="margin: 0; height: 53px; padding: 12px 50px 0">${name}<br>${role}</p>`).join(""));

    it("has everybody with their role", async () => {
      const picture = await listOf([["参加者A（あなた）", host], ["参加者B", coHost], ["参加者C", guest]]);
      const people = { 参加者A: host, 参加者B: coHost, 参加者C: guest };
      assert.deepEqual(await readPeople(picture, list, lines), people);
      // As if the last line had been overlooked at first.
      assert.deepEqual(await readPeople(picture, { ...list, height: 130 }, lines), people);
    });

    it("says what stands there, also if it is wrong or missing", async () => {
      const picture = await listOf([["参加者A（あなた）", host], ["参加者B", guest], ["", ""], ["参加者D", guest]]);
      const whole = { ...list, height: 260 };
      assert.deepEqual(await readPeople(picture, whole, lines), { 参加者A: host, 参加者B: guest, 参加者D: guest });
    });

    it("has nobody whose name stands on its head or is cut off", async () => {
      const onItsHead = '<span style="display: inline-block; transform: rotate(180deg)">参加者A</span>';
      const picture = await listOf([[onItsHead, host], ["参加者B（あなた", coHost], ["参加者C", guest]]);
      assert.deepEqual(await readPeople(picture, list, lines), { 参加者C: guest });
    });
  });

  describe("a name in a video", () => {
    const labels = async (...names: string[]): Promise<Read> => {
      const label = (name: string, n: number) => `<b style="position: absolute; top: 300px; left: ${20 + 200 * n}px">${name}</b>`;
      const picture = await show(names.map(label).join(""));
      return { ...picture, words: await readText(picture) };
    };
    async function* only(other: Read) {
      yield other;
    }

    it("is found where it was overlooked", async () => {
      const read = await labels("司会", "相方");
      assert.equal(await showsName("相方", { ...read, words: [] }, () => only(read)), true);
    });

    it("is not taken from a picture of another moment", async () => {
      const [with_, without] = [await labels("司会", "相方"), await labels("司会", "")];
      assert.equal(await showsName("相方", without, () => only(with_)), false);
      assert.equal(await showsName("司会", without, () => only(with_)), true);
    });
  });
});
