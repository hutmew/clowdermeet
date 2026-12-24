// People who use the real clients: the web client in a headless Chromium of their own, and the desktop
// client with its synthetic tone and a window that is never shown.
import { createRequire } from "node:module";
import { appendFileSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createInterface, type Interface } from "node:readline";
import type { ChildProcess } from "node:child_process";
import { once } from "node:events";
import { join } from "node:path";
import type * as Playwright from "@playwright/test";
import type { JoinResponse } from "../../apps/web/src/generated/protocol.ts";
import {
  chordHertz,
  countCorners,
  drawClock,
  drawCorners,
  fullTime,
  phrase,
  pretendDevices,
  readClocks,
  type Act,
  type Colour,
  type Look,
  type Signal,
} from "./signal.ts";
import { desktopProgram, root, run, sleep, type Stack } from "./stack.ts";

const web = createRequire(new URL("../../apps/web/package.json", import.meta.url));
export const { chromium } = web("@playwright/test") as typeof Playwright;

export const quiet = [
  "--use-fake-device-for-media-stream",
  "--use-fake-ui-for-media-stream",
  "--mute-audio",
];

/** What the desktop client sends. It has no camera. */
export const desktopHertz = 440;

export const roleNames = { host: "ホスト", co_host: "共同ホスト", guest: "ゲスト" };

/** How loud a tone is in at least 20 ms of sound, 1 being the loudest possible. */
export function loudnessOf(hertz: number, samples: ArrayLike<number>, rate: number): number {
  let [re, im] = [0, 0];
  for (let n = 0; n < samples.length; n++) {
    const window = 1 - Math.cos((2 * Math.PI * (n + 0.5)) / samples.length);
    const angle = (2 * Math.PI * hertz * n) / rate;
    re += samples[n]! * window * Math.cos(angle);
    im += samples[n]! * window * Math.sin(angle);
  }
  return (2 * Math.hypot(re, im)) / samples.length;
}

export class WebPerson implements Signal {
  readonly name: string;
  readonly look: Look;
  page!: Playwright.Page;
  /** The last answer to joining, with what a dishonest person could take out of their browser. */
  joined: JoinResponse | null = null;
  readonly said: Signal["said"] = [];
  readonly drawn: number[] = [];
  private readonly folder: string;

  private constructor(name: string, look: Look, folder: string) {
    [this.name, this.look, this.folder] = [name, look, folder];
  }

  static async open(stack: Stack, name: string, look: Look): Promise<WebPerson> {
    const browser = await chromium.launch({ channel: "chromium", args: quiet });
    const person = new WebPerson(name, look, stack.folder);
    stack.beforeStop(async () => {
      // For whoever has kept the recordings and wants to compare.
      writeFileSync(join(stack.folder, `${name}-${process.hrtime.bigint()}.json`), JSON.stringify(person));
      await browser.close();
    });
    const context = await browser.newContext({ baseURL: stack.origin, locale: "ja-JP" });
    const shared = Object.entries({ chordHertz, phrase, drawClock, drawCorners, readClocks, countCorners, loudnessOf })
      .map(([name, body]) => `globalThis.${name} = ${body};`)
      .join("\n");
    await context.addInitScript({ content: `${shared}\n(${pretendDevices})(${JSON.stringify(look)});` });
    await context.exposeFunction("tell", ({ said, drawn }: Signal) => {
      person.said.push(...said);
      person.drawn.push(...drawn);
    });
    person.use(await context.newPage());
    return person;
  }

  private use(page: Playwright.Page) {
    this.page = page;
    page.on("response", async (response) => {
      if (/\/api\/.*\/(re)?join$/.test(response.url()) && response.ok()) this.joined = await response.json();
    });
    const log = join(this.folder, `${this.name}.log`);
    page.on("console", (message) => appendFileSync(log, `${message.type()} ${message.text()}\n`));
    page.on("pageerror", (error) => appendFileSync(log, `${error.stack}\n`));
  }

  get hertz() {
    return this.look.hertz;
  }

  toJSON() {
    return { name: this.name, ...this.look, said: this.said, drawn: this.drawn };
  }

  /** Goes on in a tab that `opened` makes, or else in a new one, which knows nothing of the old one. */
  async newTab(opened?: () => Promise<unknown>) {
    const context = this.page.context();
    if (!opened) return this.use(await context.newPage());
    const [page] = await Promise.all([context.waitForEvent("page"), opened()]);
    this.use(page);
  }

  async join(link: string) {
    await this.page.goto(link);
    await this.enter();
  }

  /** From the page that asks for the name. */
  async enter() {
    await this.page.getByLabel("表示名").fill(this.name);
    await this.page.getByLabel("カメラをオンにして参加").check();
    await this.page.getByRole("button", { name: /参加(する)?$/ }).click();
    await this.page.getByRole("button", { name: "退出" }).waitFor();
  }

  /** Returns when the button was pressed. */
  async leave(): Promise<number> {
    const pressed = await this.page.getByRole("button", { name: "退出" }).evaluate((button: HTMLButtonElement) => {
      button.click();
      return Date.now();
    });
    await this.page.getByRole("heading", { name: "ミーティングから退出しました。" }).waitFor();
    return pressed;
  }

  /** Like closing the tab. The browser stays. */
  async closeTab() {
    await this.page.close({ runBeforeUnload: true });
  }

  /** What everybody in the room is told about the recording. Empty if there is none. */
  notice(): Promise<string> {
    return this.page.getByTestId("recording-notice").innerText();
  }

  /** What the person is told about the connection. Empty if all is well. */
  async connection(): Promise<string> {
    const ended = this.page.getByRole("heading", { name: /^(ミーティング.*した。|通話サーバー)/ });
    if ((await ended.count()) > 0) return ended.innerText();
    return this.page.locator("p.connection[role=status]").innerText();
  }

  warning(): Promise<string> {
    return this.page.locator("form p[role=status]").innerText();
  }

  async press(name: string) {
    await this.page.getByRole("button", { name, exact: true }).click();
  }

  async record(mode: "音声のみ" | "映像あり") {
    await this.press("録画を開始");
    await this.page.getByRole("menuitem", { name: mode }).click();
  }

  /** Name and role of everybody in the list of participants. */
  async people(): Promise<Record<string, string>> {
    const rows = await this.page.locator("ul.people li").evaluateAll((items) =>
      items.map((item) => [
        item.querySelector(".name")!.textContent!.replace("（あなた）", ""),
        item.querySelector(".role")?.textContent ?? "",
      ]),
    );
    return Object.fromEntries(rows);
  }

  /** Listens for two seconds to what the page plays, people as well as files. Returns how loud each tone gets. */
  hears(tones: number[]): Promise<Record<number, number>> {
    return this.page.evaluate(async (tones) => {
      const audio = new AudioContext();
      await audio.resume();
      const ears = [...document.querySelectorAll<HTMLMediaElement & { captureStream(): MediaStream }>("audio, video")]
        .filter((element) => !element.paused && !element.muted && element.volume > 0)
        .map((element) => (element.srcObject as MediaStream | null) ?? element.captureStream())
        .filter((stream) => stream.getAudioTracks().length > 0)
        .map((mediaStream) => {
          const ear = new AnalyserNode(audio, { fftSize: 2048 });
          new MediaStreamAudioSourceNode(audio, { mediaStream }).connect(ear);
          return ear;
        });
      const loudest = Object.fromEntries(tones.map((hertz) => [hertz, 0]));
      const samples = new Float32Array(2048);
      for (let n = 0; n < 40; n++) {
        await new Promise((resolve) => setTimeout(resolve, 50));
        for (const ear of ears) {
          ear.getFloatTimeDomainData(samples);
          for (const hertz of tones) {
            loudest[hertz] = Math.max(loudest[hertz]!, loudnessOf(hertz, samples, audio.sampleRate));
          }
        }
      }
      await audio.close();
      return loudest;
    }, tones);
  }

  /** The clock in the video of somebody as it is shown now, and how old it is. Null without a video. */
  async sees(name: string): Promise<{ colour: Colour; ageMs: number } | null> {
    const video = this.page.getByLabel(`${name}の映像`, { exact: true });
    if ((await video.count()) === 0) return null;
    const { clocks, now } = await video.evaluate((element) => {
      const video = element as HTMLVideoElement;
      const [width, height] = [video.videoWidth, video.videoHeight];
      if (!width) return { clocks: {}, now: 0 };
      const draw = new OffscreenCanvas(width, height).getContext("2d")!;
      draw.drawImage(video, 0, 0);
      return { clocks: readClocks(draw.getImageData(0, 0, width, height)), now: Date.now() };
    });
    const [[colour, value] = []] = Object.entries(clocks) as [Colour, number | null][];
    return colour && value != null ? { colour, ageMs: now - fullTime(value, now) } : null;
  }

  perform(act: Act) {
    return this.page.evaluate((act) => (window as unknown as { perform(act: Act): void }).perform(act), act);
  }

  /** The next pictures of the camera never leave the browser. Nobody can have them sent again. */
  losePictures(count: number) {
    return this.page.evaluate(
      (count) => (window as unknown as { losePictures(count: number): void }).losePictures(count),
      count,
    );
  }

  /**
   * Moves the player of a video and returns what it shows then: the exact second of that picture, how late the
   * clocks in it are if second 0 is `zeroMs` of the clock, how many corners of cameras there are, and the text.
   */
  async still(player: Playwright.Locator, second: number, zeroMs: number) {
    const { png, clocks, ...seen } = await player.evaluate(async (video: HTMLVideoElement, second) => {
      video.pause();
      const asked = performance.now();
      const shown = new Promise<number>((resolve) =>
        video.requestVideoFrameCallback((_, { mediaTime }) => resolve(mediaTime)),
      );
      video.currentTime = second;
      const at = await shown;
      const tookMs = performance.now() - asked;
      const [width, height] = [video.videoWidth, video.videoHeight];
      const canvas = Object.assign(document.createElement("canvas"), { width, height });
      const draw = canvas.getContext("2d")!;
      draw.drawImage(video, 0, 0);
      const picture = draw.getImageData(0, 0, width, height);
      return { at, tookMs, clocks: readClocks(picture), corners: countCorners(picture), png: canvas.toDataURL() };
    }, second);
    const now = zeroMs + seen.at * 1000;
    const late: Partial<Record<Colour, number>> = {};
    for (const [colour, value] of Object.entries(clocks) as [Colour, number | null][]) {
      late[colour] = value === null ? NaN : Math.round(now - fullTime(value, now));
    }
    const path = join(this.folder, `${this.name}-${Math.round(second * 1000)}.png`);
    writeFileSync(path, png.slice(png.indexOf(",") + 1), "base64");
    return { ...seen, late, text: await readText(path) };
  }
}

type DriverReply = { ok: boolean; error?: string; elements?: { label: string | null }[] };

export class DesktopPerson {
  readonly name: string;
  readonly process: ChildProcess;
  private readonly stack: Stack;
  private readonly replies: Interface;
  private last: Promise<unknown> = Promise.resolve();
  private pictures = 0;
  private readonly log: string[] = [];

  /** With `join` it enters at once, otherwise it stays on the page that asks for the name. */
  constructor(stack: Stack, name: string, link: string, join: boolean) {
    [this.stack, this.name] = [stack, name];
    const options = ["--server", stack.api, "--name", name, "--audio", "synthetic", "--background"];
    this.process = stack.spawn("desktop", desktopProgram, [link, ...options, ...(join ? ["--join"] : [])], {
      env: { GPUI_KIT_DRIVER: "stdin", RUST_LOG: "warn,libwebrtc=off,clowdermeet_desktop=debug" },
    });
    stack.beforeStop(() => this.quit());
    this.replies = createInterface(this.process.stdout!);
    createInterface(this.process.stderr!).on("line", (line) => this.log.push(line));
  }

  /** One command of gpui-kit's driver, which acts inside the app and not through the system. */
  ask(command: string): Promise<DriverReply> {
    const answer = this.last.then(async () => {
      this.process.stdin!.write(`${command}\n`);
      const [line] = await once(this.replies, "line", { signal: AbortSignal.timeout(20_000) });
      return JSON.parse(line) as DriverReply;
    });
    this.last = answer.catch(() => {});
    return answer;
  }

  /** What the element with this id says. Null if there is none. */
  async label(id: string): Promise<string | null> {
    const { elements } = await this.ask(`find id:${id}`);
    return elements?.[0] ? (elements[0].label ?? "") : null;
  }

  async shows(id: string): Promise<boolean> {
    return (await this.label(id)) !== null;
  }

  async notice(): Promise<string> {
    return (await this.label("recording-notice")) ?? "";
  }

  /** What the person is told about the connection. Empty if all is well. */
  async connection(): Promise<string> {
    return (await this.text()).find((line) => line.includes("接続")) ?? "";
  }

  /** Writes what the window shows to a new file. */
  private async picture(): Promise<string> {
    const path = join(this.stack.folder, `desktop-${this.process.pid}-${this.pictures++}.png`);
    const reply = await this.ask(`screenshot ${path}`);
    if (!reply.ok) throw new Error(reply.error);
    return path;
  }

  /** All text in the window, as Apple's text recognition reads it. */
  async text(): Promise<string[]> {
    const picture = await this.picture();
    const text = await readText(picture);
    rmSync(picture);
    return text;
  }

  /** Name and role of everybody in the list of participants. */
  async people(): Promise<Record<string, string>> {
    const found: Record<string, string> = {};
    let name = "";
    // The role is below the name.
    for (const line of await this.text()) {
      if (Object.values(roleNames).includes(line)) found[name] = line;
      else if (line !== "発言中") name = line.replace("（あなた）", "");
    }
    return found;
  }

  /** The clocks that can be read in the window: when the pictures were made, and how old they are. */
  async clocks(): Promise<Partial<Record<Colour, { made: number; ageMs: number }>>> {
    // Before the screenshot, which can take a second itself on a busy Mac.
    const now = Date.now();
    const picture = await this.picture();
    const png = `data:image/png;base64,${readFileSync(picture).toString("base64")}`;
    const browser = await chromium.launch({ channel: "chromium", args: quiet });
    try {
      const page = await browser.newPage();
      await page.addInitScript({ content: `globalThis.readClocks = ${readClocks};` });
      await page.goto("data:text/html,");
      const clocks = await page.evaluate(async (png) => {
        const picture = await createImageBitmap(await (await fetch(png)).blob());
        const draw = new OffscreenCanvas(picture.width, picture.height).getContext("2d")!;
        draw.drawImage(picture, 0, 0);
        return readClocks(draw.getImageData(0, 0, picture.width, picture.height));
      }, png);
      return Object.fromEntries(
        Object.entries(clocks).flatMap(([colour, value]) => {
          if (value == null) return [];
          const made = fullTime(value, now);
          return [[colour, { made, ageMs: now - made }]];
        }),
      );
    } finally {
      await browser.close();
    }
  }

  /** The tones heard from each person since `mark`, one entry a second. */
  heard(mark = 0): Record<string, number[]> {
    const found: Record<string, number[]> = {};
    for (const line of this.log.slice(mark)) {
      const match = /heard from="([^"]*)" heard\.hertz=(\d+) heard\.amplitude=(\d+)/.exec(line);
      if (match && Number(match[3]) > 300) (found[match[1]!] ??= []).push(Number(match[2]));
    }
    return found;
  }

  /** Now, for `heard` and `lines`. */
  mark(): number {
    return this.log.length;
  }

  /** What the app has logged since `mark`. */
  lines(pattern: RegExp, mark = 0): string[] {
    return this.log.slice(mark).filter((line) => pattern.test(line));
  }

  /** Presses the button with this id. Returns when that was done. */
  async press(id: string): Promise<number> {
    const { ok, error } = await this.ask(`click id:${id}`);
    if (!ok) throw new Error(`${id}: ${error}`);
    return Date.now();
  }

  async quit() {
    if (this.process.exitCode !== null) return;
    const gone = once(this.process, "exit");
    this.process.stdin!.end();
    await Promise.race([gone, sleep(5000)]);
  }
}

async function readText(picture: string): Promise<string[]> {
  const { stdout } = await run(await textReader(), [picture]);
  return stdout.trim().split("\n");
}

/** Builds the small text recognition program once. */
async function textReader(): Promise<string> {
  const source = join(root, "e2e/lib/read-text.swift");
  const program = join(root, "target/e2e/read-text");
  if (!existsSync(program) || statSync(program).mtimeMs < statSync(source).mtimeMs) {
    mkdirSync(join(root, "target/e2e"), { recursive: true });
    const env = { ...process.env, DEVELOPER_DIR: "/Library/Developer/CommandLineTools" };
    await run("swiftc", ["-O", source, "-o", program], { env });
  }
  return program;
}
