// People who use the real clients: the web client in a headless Chromium of their own, and the desktop
// client with its synthetic tone and a window that is never shown.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { appendFileSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createInterface, type Interface } from "node:readline";
import type { ChildProcess } from "node:child_process";
import { randomBytes } from "node:crypto";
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
import { desktopProgram, root, run, sleep, until, type Stack } from "./stack.ts";

const web = createRequire(new URL("../../apps/web/package.json", import.meta.url));
export const { chromium } = web("@playwright/test") as typeof Playwright;

export const quiet = [
  "--use-fake-device-for-media-stream",
  "--use-fake-ui-for-media-stream",
  "--mute-audio",
];

/** What the desktop client sends. It has no camera. */
export const desktopHertz = 440;

export const roleNames = { host: "ホスト", co_host: "共同ホスト", invited: "招待メンバー", guest: "ゲスト" };

/** What somebody types to log in. */
export type Login = { email: string; password: string };

/** Every run has passwords of its own. */
export const newLogin = (who: string): Login => ({
  email: `${who}@example.com`,
  password: randomBytes(16).toString("hex"),
});

/** What a notice says, without the words on its buttons. Empty if there is no notice. */
export function wordsOf(notice: Element | null): string {
  return [...(notice?.childNodes ?? [])].map((node) => (node.nodeType === Node.TEXT_NODE ? node.nodeValue : "")).join("");
}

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
    const inPage = { chordHertz, phrase, drawClock, drawCorners, readClocks, countCorners, loudnessOf, wordsOf };
    const shared = Object.entries(inPage)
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

  private async isHome() {
    await this.page.getByRole("heading", { name: "ホーム", exact: true }).waitFor();
  }

  /** On the page that a password link opens. Whoever has set a password there is logged in. */
  async setPassword(link: string, { password }: Login) {
    await this.page.goto(link);
    await this.page.getByLabel("新しいパスワード", { exact: true }).fill(password);
    await this.press("設定してログイン");
    await this.isHome();
  }

  /** On the first page. */
  async logIn({ email, password }: Login) {
    await this.page.goto("/");
    await this.page.getByLabel("メールアドレス").fill(email);
    await this.page.getByLabel("パスワード", { exact: true }).fill(password);
    await this.press("ログイン");
    await this.isHome();
  }

  /** In the settings of the own account. The very first one is called what its address begins with. */
  async nameAccount() {
    await this.page.goto("/settings");
    await this.page.getByLabel("名前", { exact: true }).fill(this.name);
    await this.press("保存する");
    await this.page.getByText("名前を変更しました。").waitFor();
  }

  /** As the administrator. Returns the link with which that person sets their password. */
  async makeAccount(name: string, { email }: Login): Promise<string> {
    await this.page.goto("/accounts");
    await this.page.getByLabel("メールアドレス").fill(email);
    await this.page.getByLabel("名前", { exact: true }).fill(name);
    await this.press("作成してリンクを発行");
    const link = this.page.getByRole("textbox", { name: `${name}さんのパスワード設定用リンク`, exact: true });
    return link.inputValue();
  }

  async join(link: string) {
    await this.page.goto(link);
    await this.enter();
  }

  /** From the page that asks for the name. */
  async enter() {
    await this.getReady();
    await this.page.getByRole("button", { name: /参加(する)?$/ }).click();
    await this.isInside();
  }

  /** Where guests cannot simply come in. Returns when the request is on its way, and the page goes on by itself. */
  async ask(link: string) {
    await this.page.goto(link);
    await this.getReady();
    await this.press("参加をリクエスト");
    await this.page.getByText(/^参加をリクエストしました。/).waitFor();
  }

  private async getReady() {
    await this.page.getByLabel("表示名").fill(this.name);
    await this.press("カメラをオン");
  }

  /** Waits until they are in the call. */
  async isInside() {
    await this.page.getByRole("button", { name: "退出", exact: true }).waitFor();
  }

  /** Returns when the button was pressed. */
  async leave(): Promise<number> {
    const button = this.page.getByRole("button", { name: "退出", exact: true });
    const pressed = await button.evaluate((button: HTMLButtonElement) => {
      button.click();
      return Date.now();
    });
    await this.page.getByRole("heading", { name: "会議から退出しました" }).waitFor();
    return pressed;
  }

  /** Like closing the tab. The browser stays. */
  async closeTab() {
    await this.page.close({ runBeforeUnload: true });
  }

  /** What everybody in the room is told about the recording. Empty if there is none. */
  notice(): Promise<string> {
    return this.page.locator("main.room").evaluate((room) => {
      const mark = room.querySelector('[data-testid="recording-notice"]')!.textContent!;
      return [mark, wordsOf(room.querySelector('[data-testid="recording-problem-notice"]'))].filter(Boolean).join(" / ");
    });
  }

  /** The mark in the top bar. For hosts and co-hosts it is a button, whose menu starts and stops the recording. */
  get recordingMark(): Playwright.Locator {
    return this.page.locator("header .rec");
  }

  /** What there is to see of the recording without pointing at it. */
  seesOfRecording(): Promise<string> {
    return this.recordingMark.innerText();
  }

  /** What the person is told about the connection. Empty if all is well, and never outside of the room. */
  connection(): Promise<string> {
    return this.page.locator("main").evaluate((main) =>
      main.matches(".room")
        ? wordsOf(main.querySelector('[data-testid="connection-notice"]'))
        : [...main.querySelectorAll<HTMLElement>("h1, [role=status], [role=alert]")].map((part) => part.innerText).join(" "),
    );
  }

  warning(): Promise<string> {
    return this.page.locator(".fields > .row small, .fields > .notice").last().innerText();
  }

  async press(name: string) {
    await this.page.getByRole("button", { name, exact: true }).click();
  }

  async record(what: "音声のみ" | "映像あり" | "映像も録画する" | "録画を停止") {
    await this.recordingMark.click();
    await this.page.getByRole("menuitem", { name: what, exact: true }).click();
  }

  stopRecording() {
    return this.record("録画を停止");
  }

  /** What the menu of a button has. It is closed again. */
  private async menuOf(button: Playwright.Locator): Promise<string[]> {
    await button.click();
    await this.page.getByRole("menu").waitFor();
    const choices = await this.page.getByRole("menuitem").allInnerTexts();
    await this.page.keyboard.press("Escape");
    return choices;
  }

  /** What can be done about the recording. */
  recordingChoices(): Promise<string[]> {
    return this.menuOf(this.recordingMark);
  }

  /** All that can be pressed, by the names that also those hear who do not see the icons. */
  async controls(): Promise<string[]> {
    const names = await this.page
      .getByRole("button")
      .evaluateAll((buttons) => buttons.map((button) => button.ariaLabel ?? button.textContent!));
    return [...names, ...(await this.moreControls())];
  }

  private moreControls(): Promise<string[]> {
    return this.menuOf(this.page.getByRole("button", { name: "その他の操作" }));
  }

  private get panel(): Playwright.Locator {
    return this.page.getByRole("complementary", { name: "サイドパネル" });
  }

  /** The side panel is closed whenever somebody comes in. */
  private async openPeople() {
    const button = this.page.getByRole("button", { name: /^参加者 \d+$/ });
    if ((await button.getAttribute("aria-expanded")) === "false") await button.click();
    await this.listOfPeople.waitFor();
  }

  /** Those who are in the call, and not those who ask to come in. */
  private get listOfPeople(): Playwright.Locator {
    return this.panel.getByRole("region", { name: /^参加者\s/ });
  }

  /** Name and role of each line in the list of participants, which has the person first. */
  async peopleListed(): Promise<{ name: string; role: string }[]> {
    await this.openPeople();
    return this.listOfPeople.getByRole("listitem").evaluateAll((lines) =>
      lines.map((line) => ({
        name: line.querySelector(".name")!.textContent!.replace("（あなた）", ""),
        // What is wrong with somebody's microphone stands behind it.
        role: line.querySelector("small")!.textContent!.split("　")[0]!,
      })),
    );
  }

  /** The role of everybody in the list of participants. */
  async people(): Promise<Record<string, string>> {
    return Object.fromEntries((await this.peopleListed()).map(({ name, role }) => [name, role]));
  }

  /** The names of those who ask to come in, for host and co-hosts. */
  async whoAsks(): Promise<string[]> {
    await this.openPeople();
    return this.panel.getByRole("region", { name: "参加のリクエスト" }).locator(".name").allInnerTexts();
  }

  /** Waits until somebody of this name asks to come in, and lets them. */
  async letIn(name: string) {
    await this.openPeople();
    await this.press(`${name}さんの参加を許可`);
  }

  /** Returns the moment right before it was confirmed. Until then the person was there. */
  async takeOut(name: string): Promise<number> {
    await this.openPeople();
    await this.press(`${name}さんを退出させる`);
    const question = this.page.getByRole("dialog");
    const confirm = question.getByRole("button", { name: "退出させる", exact: true });
    await confirm.waitFor();
    const before = Date.now();
    await confirm.click();
    await question.waitFor({ state: "hidden" });
    return before;
  }

  /** In the settings of the meeting during the call, where every change is saved at once. */
  private async changeSettings(change: (dialog: Playwright.Locator) => Promise<unknown>) {
    await this.press("その他の操作");
    await this.page.getByRole("menuitem", { name: "ミーティングの設定" }).click();
    const dialog = this.page.getByRole("dialog");
    const saved = this.page.waitForResponse((response) => response.request().method() === "PUT");
    await Promise.all([saved, change(dialog)]);
    assert.equal((await saved).status(), 200);
    await dialog.getByRole("button", { name: "完了" }).click();
  }

  chooseGuestEntry(choice: "許可" | "リクエスト" | "拒否") {
    return this.changeSettings((dialog) => dialog.getByRole("radio", { name: choice, exact: true }).check());
  }

  /** For somebody on the list of the invited. */
  markAsCoHost(name: string, marked: boolean) {
    return this.changeSettings((dialog) =>
      dialog.getByRole("checkbox", { name: `${name}さん：共同ホスト` }).setChecked(marked),
    );
  }

  get recordingList(): Playwright.Locator {
    return this.page.getByRole("region", { name: "録画一覧" });
  }

  /** In the side panel. */
  async openRecordings(): Promise<Playwright.Locator> {
    if ((await this.recordingList.count()) === 0) {
      await this.openPeople();
      await this.panel.getByRole("button", { name: "録画一覧" }).click();
      await this.recordingList.waitFor();
    }
    return this.recordingList;
  }

  /** Whether there is a way to the list of recordings. There are two, for the same people. */
  async mayOpenRecordings(): Promise<boolean> {
    if ((await this.panel.count()) === 0) await this.openPeople();
    const inPanel = (await this.panel.getByRole("button", { name: "録画一覧" }).count()) > 0;
    const inMenu = (await this.moreControls()).includes("録画一覧");
    assert.equal(inMenu, inPanel, `${this.name} finds the recordings in only one of two places`);
    return inPanel;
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
    return { ...seen, late, text: (await readText(path)).map(({ text }) => text) };
  }
}

/** From the left and from the top. */
type Box = { x: number; y: number; width: number; height: number };

type DriverReply = {
  ok: boolean;
  error?: string;
  elements?: { label: string | null; bounds: Box; disabled: boolean }[];
  /** Of a screenshot, in pixels, and how many of them the window has for each of its own points. */
  width?: number;
  height?: number;
  scale?: number;
};

export class DesktopPerson {
  readonly name: string;
  readonly process: ChildProcess;
  private readonly stack: Stack;
  private readonly replies: Interface;
  private last: Promise<unknown> = Promise.resolve();
  private pictures = 0;
  private readonly log: string[] = [];

  /**
   * With `join` it enters at once, or asks and waits where a guest has to. Otherwise it stays on the page that asks
   * for the name.
   */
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

  private async find(id: string) {
    const { elements } = await this.ask(`find id:${id}`);
    return elements?.[0] ?? null;
  }

  /** What the element with this id says. Null if there is none. */
  async label(id: string): Promise<string | null> {
    const element = await this.find(id);
    return element && (element.label ?? "");
  }

  async shows(id: string): Promise<boolean> {
    return (await this.label(id)) !== null;
  }

  /** What everybody in the room is told about the recording. Empty if there is none. */
  async notice(): Promise<string> {
    return [await this.label("recording-notice"), await this.label("video-lost")].filter(Boolean).join(" / ");
  }

  /** What there is to see of the recording without pointing at it. */
  async seesOfRecording(): Promise<string> {
    return (await this.readIn("recording-notice")).map(({ text }) => text).join(" ");
  }

  /** What the person is told about the connection. Empty if all is well. */
  async connection(): Promise<string> {
    return (await this.text()).find((line) => line.includes("接続")) ?? "";
  }

  /** Writes what the window shows to a new file. The size is that of the window. */
  private async picture(): Promise<{ path: string; width: number; height: number }> {
    const path = join(this.stack.folder, `desktop-${this.process.pid}-${this.pictures++}.png`);
    const { ok, error, width, height, scale } = await this.ask(`screenshot ${path}`);
    if (!ok) throw new Error(error);
    return { path, width: width! / scale!, height: height! / scale! };
  }

  /** All text in the window, as Apple's text recognition reads it, and where it is. */
  private async read(): Promise<Line[]> {
    const { path, width, height } = await this.picture();
    const lines = await readText(path);
    rmSync(path);
    return lines.map((line) => ({
      text: line.text,
      x: line.x * width,
      y: line.y * height,
      width: line.width * width,
      height: line.height * height,
    }));
  }

  /** The text in the element with this id. */
  private async readIn(id: string): Promise<Line[]> {
    const element = await this.find(id);
    if (!element) return [];
    const { x, y, width, height } = element.bounds;
    return (await this.read()).filter((line) => {
      const [across, down] = [line.x + line.width / 2, line.y + line.height / 2];
      return across > x && across < x + width && down > y && down < y + height;
    });
  }

  /** All text in the window. */
  async text(): Promise<string[]> {
    return (await this.read()).map(({ text }) => text);
  }

  /** Name and role of everybody in the list of participants. */
  async people(): Promise<Record<string, string>> {
    // It is closed whenever somebody comes in.
    if (!(await this.shows("panel"))) await this.press("people");
    const lines = await this.readIn("panel");
    const roles = lines.filter(({ text }) => Object.values(roleNames).includes(text));
    return Object.fromEntries(
      roles.map((role) => {
        // Right above the role. The first letter of the name stands in a circle to the left.
        const above = lines.filter((line) => line.y < role.y && Math.abs(line.x - role.x) < 10);
        const name = above.toSorted((a, b) => b.y - a.y)[0]?.text ?? "";
        return [name.replace(/[（(]あなた[）)]$/, ""), role.text];
      }),
    );
  }

  /** The clocks that can be read in the window: when the pictures were made, and how old they are. */
  async clocks(): Promise<Partial<Record<Colour, { made: number; ageMs: number }>>> {
    // Before the screenshot, which can take a second itself on a busy Mac.
    const now = Date.now();
    const { path, height } = await this.picture();
    const png = `data:image/png;base64,${readFileSync(path).toString("base64")}`;
    // Below the pictures is a button that is as red as one of the clocks.
    const share = (await this.find("controls"))!.bounds.y / height;
    const browser = await chromium.launch({ channel: "chromium", args: quiet });
    try {
      const page = await browser.newPage();
      await page.addInitScript({ content: `globalThis.readClocks = ${readClocks};` });
      await page.goto("data:text/html,");
      const clocks = await page.evaluate(async ({ png, share }) => {
        const picture = await createImageBitmap(await (await fetch(png)).blob());
        const draw = new OffscreenCanvas(picture.width, picture.height).getContext("2d")!;
        draw.drawImage(picture, 0, 0);
        return readClocks(draw.getImageData(0, 0, picture.width, Math.floor(picture.height * share)));
      }, { png, share });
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

  /** The same for a button that is not there yet, or cannot be pressed yet. */
  async pressOnce(id: string) {
    await until(`${this.name} to have the button ${id}`, async () => {
      const { elements } = await this.ask(`find id:${id}`);
      return elements?.[0] && !elements[0].disabled;
    });
    await this.press(id);
  }

  /** Puts this into the field that has the focus, in place of what is there. */
  async type(text: string) {
    for (const command of ["key secondary-a", `type ${text}`]) {
      const { ok, error } = await this.ask(command);
      if (!ok) throw new Error(`${command}: ${error}`);
    }
  }

  /** What the app has written about this since `mark`. With --background it opens no browser and copies nothing. */
  private told(what: "login page" | "copied", mark: number): Promise<string> {
    return until(`${this.name} to tell the ${what}`, () => this.lines(new RegExp(`^${what}: `), mark)[0]?.split(": ")[1]);
  }

  /** With the account of whoever is logged in in this browser, before the call or during it. */
  async logIn({ page }: WebPerson) {
    const mark = this.mark();
    if (await this.shows("leave")) {
      await this.press("more");
      await this.press("more-login");
    } else {
      await this.press("login");
    }
    const tab = await page.context().newPage();
    await tab.goto(await this.told("login page", mark));
    await tab.getByRole("button", { name: "許可する", exact: true }).click();
    // The app itself answers with this page.
    await tab.getByText("ログインしました。アプリに戻ってください。").waitFor();
    await tab.close();
  }

  /** The link that a button copies. */
  async copy(id: string): Promise<string> {
    const mark = this.mark();
    await this.pressOnce(id);
    return this.told("copied", mark);
  }

  async quit() {
    if (this.process.exitCode !== null) return;
    const gone = once(this.process, "exit");
    this.process.stdin!.end();
    await Promise.race([gone, sleep(5000)]);
  }
}

type Line = Box & { text: string };

/** The places are shares of the picture. */
async function readText(picture: string): Promise<Line[]> {
  const { stdout } = await run(await textReader(), [picture]);
  return stdout
    .split("\n")
    .filter(Boolean)
    .map((line) => {
      const [x, y, width, height, text] = line.split("\t") as [string, string, string, string, string];
      return { x: Number(x), y: Number(y), width: Number(width), height: Number(height), text };
    });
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
