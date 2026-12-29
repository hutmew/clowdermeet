// People who use the real clients: the web client in a headless Chromium of their own, and the desktop
// app with synthetic devices and a window that is never shown.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import {
  appendFileSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createInterface, type Interface } from "node:readline";
import type { ChildProcess } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { join } from "node:path";
import type * as Playwright from "@playwright/test";
import type { JoinResponse } from "../../apps/web/src/generated/protocol.ts";
import type { Line } from "./line.ts";
import { codeIn } from "./mail.ts";
import { readPeople, readText, type Box, type Picture, type Read } from "./reading.ts";
import { keys, serviceNames, type Service, type SpeechService } from "./services.ts";
import {
  chordHertz,
  countCorners,
  drawClock,
  drawCorners,
  drawScreen,
  fullTime,
  phrase,
  pretendDevices,
  readClocks,
  type Act,
  type Colour,
  type Look,
  type Signal,
} from "./signal.ts";
import { desktopProgram, sleep, until, type Stack } from "./stack.ts";

const web = createRequire(new URL("../../apps/web/package.json", import.meta.url));
export const { chromium } = web("@playwright/test") as typeof Playwright;

export const quiet = [
  "--use-fake-device-for-media-stream",
  "--use-fake-ui-for-media-stream",
  "--mute-audio",
];

/** What the desktop app says, without ever stopping. */
export const desktopHertz = 440;

/** What a picture shows of somebody: their camera or their screen. Its name ends with this in both clients. */
export type Shows = "映像" | "画面";

/** A clock that was read: when its picture was made, and how old that was. */
export type Seen = { colour: Colour; made: number; ageMs: number };

/** What somebody types to log in. */
export type Login = { email: string; password: string };

/** Every run has passwords of its own. */
export const newLogin = (who: string): Login => ({
  email: `${who}@example.com`,
  password: randomBytes(16).toString("hex"),
});

/** The two services that make transcripts and summaries. */
export type ServiceKind = "speech" | "summary";
const kindNames: Record<ServiceKind, string> = { speech: "音声を文章にするサービス", summary: "要約を作るサービス" };
const kindOf = (service: Service): ServiceKind =>
  (["elevenlabs", "azure"] satisfies SpeechService[]).some((speech) => speech === service) ? "speech" : "summary";
/** Of a resource of Azure. */
export const resourceName = "speech-of-the-tests";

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
  readonly cut: Signal["cut"] = [];
  readonly drawn: number[] = [];
  private readonly stack: Stack;

  private constructor(name: string, look: Look, stack: Stack) {
    [this.name, this.look, this.stack] = [name, look, stack];
  }

  static async open(stack: Stack, name: string, look: Look): Promise<WebPerson> {
    const browser = await chromium.launch({ channel: "chromium", args: quiet });
    const person = new WebPerson(name, look, stack);
    stack.beforeStop(async () => {
      // For whoever has kept the recordings and wants to compare.
      writeFileSync(join(stack.folder, `${name}-${process.hrtime.bigint()}.json`), JSON.stringify(person));
      await browser.close();
    });
    const context = await browser.newContext({ baseURL: stack.origin, locale: "ja-JP" });
    const inPage = { chordHertz, phrase, drawClock, drawCorners, drawScreen, readClocks, countCorners, loudnessOf, wordsOf };
    const shared = Object.entries(inPage)
      .map(([name, body]) => `globalThis.${name} = ${body};`)
      .join("\n");
    await context.addInitScript({ content: `${shared}\n(${pretendDevices})(${JSON.stringify(look)});` });
    await context.exposeFunction("tell", ({ said, cut, drawn }: Signal) => {
      person.said.push(...said);
      person.cut.push(...cut);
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
    const log = join(this.stack.folder, `${this.name}.log`);
    page.on("console", (message) => appendFileSync(log, `${message.type()} ${message.text()}\n`));
    page.on("pageerror", (error) => appendFileSync(log, `${error.stack}\n`));
  }

  get hertz() {
    return this.look.hertz;
  }

  toJSON() {
    return { name: this.name, ...this.look, said: this.said, cut: this.cut, drawn: this.drawn };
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

  /**
   * One of the two services, as an administrator for the whole server or for the own meetings. With `wrong` somebody
   * types that password first, and only the second time their own.
   */
  async setService(path: "/server" | "/settings", service: Service, { password }: Login, wrong?: Login) {
    const name = kindNames[kindOf(service)];
    await this.page.goto(path);
    await this.press(`${name}：設定する`);
    const dialog = this.page.getByRole("dialog", { name });
    await dialog.getByRole("radio", { name: serviceNames[service], exact: true }).check();
    if (service === "azure") await dialog.getByLabel("リソースの名前", { exact: true }).fill(resourceName);
    await dialog.getByLabel("API キー", { exact: true }).fill(keys[service]);
    const save = async (password: string) => {
      await dialog.getByLabel("現在のパスワード", { exact: true }).fill(password);
      await dialog.getByRole("button", { name: "保存する", exact: true }).click();
    };
    if (wrong) {
      await save(wrong.password);
      await dialog.getByRole("alert").getByText("現在のパスワードが違います。").waitFor();
    }
    await save(password);
    await dialog.waitFor({ state: "hidden" });
  }

  /** On the page that is open. */
  async removeService(kind: ServiceKind, { password }: Login) {
    await this.press(`${kindNames[kind]}：削除`);
    const question = this.page.getByRole("dialog", { name: "サービスの設定を削除" });
    await question.getByLabel("現在のパスワード", { exact: true }).fill(password);
    await question.getByRole("button", { name: "削除する", exact: true }).click();
    await question.waitFor({ state: "hidden" });
  }

  private partOfService(kind: ServiceKind): Playwright.Locator {
    return this.page.getByRole("group", { name: kindNames[kind], exact: true });
  }

  /** Which one is set and what is known of it, on the page that is open. The app says the same in the same words. */
  async serviceSet(kind: ServiceKind): Promise<string> {
    const text = await this.partOfService(kind).locator(".heading-line + *").innerText();
    return text.replace(/\n+/, " ");
  }

  /** All that the page says of it, with the buttons. */
  allOfService(kind: ServiceKind): Promise<string> {
    return this.partOfService(kind).innerText();
  }

  /** On the page that is open. Returns what came of it. */
  async tryKey(kind: ServiceKind): Promise<string> {
    await this.press(`${kindNames[kind]}：試す`);
    const said = this.partOfService(kind).locator(".notice");
    await said.waitFor();
    return said.innerText();
  }

  /** As the administrator. Returns the link with which one person makes an account. */
  async makeRegistrationLink(): Promise<string> {
    await this.page.goto("/accounts");
    await this.press("リンクを作る");
    return this.page.getByRole("textbox", { name: "登録用リンク", exact: true }).inputValue();
  }

  /** With the link that somebody has sent. Whoever has made an account is logged in. */
  async register(link: string, { email, password }: Login) {
    await this.page.goto(link);
    await this.page.getByLabel("メールアドレス").fill(email);
    if (this.stack.sendsMail) await this.prove(this.page, email);
    else await this.press("次へ");
    await this.page.getByLabel("名前", { exact: true }).fill(this.name);
    await this.page.getByLabel("パスワード", { exact: true }).fill(password);
    await this.press("登録してログイン");
    await this.isHome();
  }

  /**
   * Somebody has forgotten the password, and gives the account another one. In a tab of its own, so that a call goes on.
   * Both the form for logging in and the settings of somebody who is logged in lead there.
   */
  async resetPassword({ email, password }: Login) {
    const page = await this.page.context().newPage();
    await page.goto("/settings");
    await page.getByRole("link", { name: "パスワードを忘れた方はこちら" }).click();
    await page.getByRole("heading", { name: "パスワードの再設定" }).waitFor();
    await page.getByLabel("メールアドレス").fill(email);
    await this.prove(page, email);
    await page.getByLabel("新しいパスワード", { exact: true }).fill(password);
    await page.getByRole("button", { name: "設定してログイン", exact: true }).click();
    // Where it has begun.
    await page.getByRole("heading", { name: "設定", exact: true }).waitFor();
    await page.close();
  }

  /** Has a code sent to this address, and types the one that is in the mail. */
  private async prove(page: Playwright.Page, email: string) {
    const { mail } = this.stack;
    const number = mail.to(email).length + 1;
    await page.getByRole("button", { name: "確認コードを送る", exact: true }).click();
    await page.getByLabel("確認コード", { exact: true }).fill(codeIn(await mail.wait(email, number)));
    await page.getByRole("button", { name: "次へ", exact: true }).click();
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

  /** Where audio and words of a recorded call may go. Empty if they stay on our server. */
  noticeOfTexts(): Promise<string> {
    return this.page.locator("main.room").evaluate((room) => wordsOf(room.querySelector('[data-testid="told-notice"]')));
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

  /** From the button in the dock. The browser asks nobody which screen that is. */
  async share() {
    await this.press("画面を共有");
    await this.page.getByRole("button", { name: "共有を停止", exact: true }).waitFor();
  }

  /** The clock in the video of somebody as it is shown now, and how old it is. Null without a video. */
  async sees(name: string, what: Shows = "映像"): Promise<Seen | null> {
    const video = this.page.getByLabel(`${name}の${what}`, { exact: true });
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
    if (!colour || value == null) return null;
    const made = fullTime(value, now);
    return { colour, made, ageMs: now - made };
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
    const { png, clocks, width, height, ...seen } = await player.evaluate(async (video: HTMLVideoElement, second) => {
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
      const png = canvas.toDataURL();
      return { at, tookMs, clocks: readClocks(picture), corners: countCorners(picture), png, width, height };
    }, second);
    const now = zeroMs + seen.at * 1000;
    const late: Partial<Record<Colour, number>> = {};
    for (const [colour, value] of Object.entries(clocks) as [Colour, number | null][]) {
      late[colour] = value === null ? NaN : Math.round(now - fullTime(value, now));
    }
    const path = join(this.stack.folder, `${this.name}-${Math.round(second * 1000)}.png`);
    writeFileSync(path, png.slice(png.indexOf(",") + 1), "base64");
    const picture: Picture = { path, width, height };
    const read: Read = { ...picture, words: await readText(picture) };
    return { ...seen, late, read };
  }
}

/** Something in the window with an id. */
type Part = {
  label: string | null;
  value: string | null;
  bounds: Box;
  visible: boolean;
  disabled: boolean;
  checked?: boolean;
  selected?: boolean;
  /** The ids of what it stands in, and its own at the end. */
  path: string[];
};

/** How the driver is told which element. */
const selector = (id: string, within?: string) => `id:"${id}"${within ? ` within=${within}` : ""}`;

type DriverReply = {
  ok: boolean;
  error?: string;
  elements?: Part[];
  windows?: { id: number; title: string }[];
  /** Of a screenshot, in pixels, and how many of them the window has for each of its own points. */
  width?: number;
  height?: number;
  scale?: number;
};

type Start = {
  /** Without a link the app starts where somebody can log in. */
  link?: string;
  /** It enters at once, or asks and waits where a guest has to. Otherwise it stays on the page that asks for the name. */
  join?: boolean;
  colour?: Colour;
  /** Its network, if that is to be cut. */
  line?: Line;
};

export class DesktopPerson {
  readonly name: string;
  readonly look: Look;
  readonly process: ChildProcess;
  /** Where the app saves files without asking. */
  readonly saved: string;
  private readonly stack: Stack;
  private readonly replies: Interface;
  private last: Promise<unknown> = Promise.resolve();
  private pictures = 0;
  private readonly log: string[] = [];
  /** Reads the clocks. */
  private eyes: Promise<Playwright.Page> | null = null;

  constructor(stack: Stack, name: string, { link, join: enters, colour = "yellow", line }: Start = {}) {
    [this.stack, this.name, this.look] = [stack, name, { hertz: desktopHertz, colour }];
    this.saved = mkdtempSync(join(stack.folder, "saved-"));
    const options = ["--server", line?.api ?? stack.api, "--background", "--save-to", this.saved];
    options.push("--devices", "synthetic", "--colour", colour);
    if (link) options.push(link, "--name", name);
    if (enters) options.push("--join");
    this.process = stack.spawn("desktop", desktopProgram, options, {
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

  /** The same for a command that has to work. */
  private async do(command: string): Promise<DriverReply> {
    const reply = await this.ask(command);
    if (!reply.ok) throw new Error(`${this.name}, ${command}: ${reply.error}`);
    return reply;
  }

  /** Within another element, where the page below a dialog has something with the same id. */
  async find(id: string, within?: string): Promise<Part | null> {
    const { elements } = await this.ask(`find ${selector(id, within)}`);
    return elements?.[0] ?? null;
  }

  /** Those with this name, whatever they are. */
  async named(label: string): Promise<Part[]> {
    return (await this.ask(`find label:"${label}"`)).elements ?? [];
  }

  /** What the element with this id says. Null if there is none. */
  async label(id: string): Promise<string | null> {
    const element = await this.find(id);
    return element && (element.label ?? "");
  }

  async shows(id: string): Promise<boolean> {
    return (await this.label(id)) !== null;
  }

  async waitFor(id: string, seconds?: number): Promise<Part> {
    return until(`${this.name} to have ${id}`, () => this.find(id), seconds);
  }

  async waitUntilGone(id: string, seconds?: number) {
    await until(`${this.name} to have no ${id} any more`, async () => !(await this.shows(id)), seconds);
  }

  /** Waits until the element with this id says this. */
  async waitForWords(id: string, words: string, seconds?: number) {
    let said: string | null = null;
    await until(`${id} to say "${words}"`, async () => (said = await this.label(id)) === words, seconds).catch(
      ({ message }) => assert.fail(`${this.name}: ${message}, but it says "${said}"`),
    );
  }

  /** What everybody in the room is told about the recording. Empty if there is none. */
  async notice(): Promise<string> {
    return [await this.label("recording-notice"), await this.label("video-lost")].filter(Boolean).join(" / ");
  }

  /** Where audio and words of a recorded call may go. Empty if they stay on our server. */
  async noticeOfTexts(): Promise<string> {
    return (await this.label("told-notice")) ?? "";
  }

  /** What there is to see of the recording without pointing at it. */
  async seesOfRecording(): Promise<string> {
    return (await this.text("recording-notice")).join(" ");
  }

  /** What the person is told about the connection. Empty if all is well. */
  async connection(): Promise<string> {
    if (await this.shows("returning-page")) return `${await this.label("title")} ${await this.label("page-text")}`;
    return (await this.label("connection-notice")) ?? "";
  }

  /** Writes what the window shows to a new file. `scale` is how many pixels it has for each point of the window. */
  private async picture(): Promise<Picture & { scale: number }> {
    const path = join(this.stack.folder, `desktop-${this.process.pid}-${this.pictures++}.png`);
    const { width, height, scale } = await this.do(`screenshot ${path}`);
    return { path, scale: scale!, width: width! / scale!, height: height! / scale! };
  }

  /** The text in the element with this id, or all text in the window, of which small words can be missing. */
  async text(id?: string): Promise<string[]> {
    if (id && !(await this.shows(id))) return [];
    const piece = id ? (await this.inSight(id)).bounds : undefined;
    const picture = await this.picture();
    const words = await readText(picture, piece);
    rmSync(picture.path);
    return words.map(({ text }) => text);
  }

  private async peopleListed(): Promise<Part[]> {
    // The panel is closed whenever somebody comes in, and it can have the recordings.
    if (!(await this.shows("panel"))) await this.press("people");
    else if (!(await this.shows("people-list"))) await this.press("people-tab");
    return (await this.do("find role:ListItem within=people-list")).elements ?? [];
  }

  /** Name and role of everybody in the list of participants, as the app says them to those who do not see it. */
  async people(): Promise<Record<string, string>> {
    return Object.fromEntries(
      (await this.peopleListed()).map(({ label }) => {
        const [name, role] = label!.split("　") as [string, string];
        return [name.replace("（あなた）", ""), role];
      }),
    );
  }

  /** The same as it can be read in one picture of the window, which stays for whoever wants to compare. */
  async peopleShown(): Promise<Record<string, string>> {
    const lines = await this.peopleListed();
    const panel = await this.inSight("panel");
    return readPeople(await this.picture(), panel.bounds, lines.map(({ bounds }) => bounds));
  }

  /** The clocks in a piece of the window. We see ourselves as in a mirror. */
  private async clocksIn(piece: Box, isMirrored = false): Promise<Seen[]> {
    // Before the screenshot, which can take a second itself on a busy Mac.
    const now = Date.now();
    const { path, scale } = await this.picture();
    const png = `data:image/png;base64,${readFileSync(path).toString("base64")}`;
    rmSync(path);
    this.eyes ??= this.openEyes();
    const clocks = await (await this.eyes).evaluate(async ({ png, scale, piece, isMirrored }) => {
      const picture = await createImageBitmap(await (await fetch(png)).blob());
      const [w, h] = [piece.width, piece.height].map((length) => Math.round(length * scale)) as [number, number];
      const draw = new OffscreenCanvas(w, h).getContext("2d")!;
      if (isMirrored) draw.setTransform(-1, 0, 0, 1, w, 0);
      draw.drawImage(picture, -Math.round(piece.x * scale), -Math.round(piece.y * scale));
      return readClocks(draw.getImageData(0, 0, w, h));
    }, { png, scale, piece, isMirrored });
    return Object.entries(clocks).flatMap(([colour, value]) => {
      if (value == null) return [];
      const made = fullTime(value, now);
      return [{ colour: colour as Colour, made, ageMs: now - made }];
    });
  }

  private async openEyes(): Promise<Playwright.Page> {
    const browser = await chromium.launch({ channel: "chromium", args: quiet });
    this.stack.beforeStop(() => browser.close());
    const page = await browser.newPage();
    await page.addInitScript({ content: `globalThis.readClocks = ${readClocks};` });
    await page.goto("data:text/html,");
    return page;
  }

  /** The clock in the picture of somebody, as the window shows it now. Null without a picture. */
  async sees(name: string, what: Shows = "映像"): Promise<Seen | null> {
    const ids = { 映像: "camera-", 画面: "screen-" };
    // The small round pictures in the lists have the same name.
    const picture = (await this.named(`${name}の${what}`)).find(({ path }) => path.at(-1)!.startsWith(ids[what]));
    return picture ? this.clockIn(picture) : null;
  }

  /** The clock of the own camera, before the call and during it. */
  async seesItself(): Promise<Seen | null> {
    const names = ["preview", ...(await this.named(`${this.name}（あなた）の映像`)).map(({ path }) => path.at(-1)!)];
    const id = names.find((id) => id === "preview" || id.startsWith("camera-"));
    const picture = (await this.find("preview")) ?? (id ? await this.find(id) : null);
    return picture ? this.clockIn(picture, true) : null;
  }

  /** The clocks of everybody whom the video shows that the player has now. */
  async seesInPlayer(): Promise<Seen[]> {
    // The list can end in the middle of the picture. Its controls stand below it, so they are there with all of it.
    await this.inSight("player-toggle");
    return this.clocksIn((await this.inSight("player-picture")).bounds);
  }

  private async clockIn({ bounds }: Part, isMirrored?: boolean): Promise<Seen | null> {
    const [seen] = await this.clocksIn(bounds, isMirrored);
    return seen ?? null;
  }

  /** The tones heard from each person since `mark`, one entry a second. What a recording says is from "recording". */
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

  /** Presses what has this id, as soon as it is there and can be pressed. Returns when that was done. */
  async press(id: string, within?: string): Promise<number> {
    await until(`${this.name} to be able to press ${id}`, async () => !(await this.inSight(id, within)).disabled);
    await this.do(`click ${selector(id, within)}`);
    return Date.now();
  }

  /** Scrolls the page until the middle of the element can be seen. */
  private inSight(id: string, within?: string): Promise<Part> {
    return until(`${this.name} to have ${id} in sight`, async () => {
      const element = await this.find(id, within);
      return element && (await this.isInSight(element)) && element;
    });
  }

  /** Scrolls towards it if it is not. */
  private async isInSight({ visible, path, bounds: { x, y, width, height } }: Part): Promise<boolean> {
    const window = await this.size();
    const [across, down] = [x + width / 2, y + height / 2];
    if (visible && across > 0 && across < window.width && down > 0 && down < window.height) return true;
    // The panel beside the call scrolls by itself, and otherwise the whole page does.
    const around = path.includes("panel") ? (await this.find("panel"))!.bounds : { x: 0, y: 0, ...window };
    const [middle, half] = [around.x + around.width / 2, around.y + around.height / 2];
    await this.do(`scroll ${middle} ${half} 0 ${Math.round(half - down)} pixel`);
    return false;
  }

  /** Of the window. */
  private async size(): Promise<{ width: number; height: number }> {
    const { windows } = (await this.do("windows")) as unknown as {
      windows: { width: number; height: number; target?: boolean }[];
    };
    return windows.find(({ target }) => target) ?? windows[0]!;
  }

  /** Moves the pointer there. */
  async pointAt(id: string) {
    await this.do(`move id:${id}`);
  }

  /** All windows of the app, the first one first. */
  async windows(): Promise<{ id: number; title: string }[]> {
    return (await this.do("windows")).windows!;
  }

  /** From now on everything is done in this window. */
  async goTo({ id }: { id: number }) {
    await this.do(`target ${id}`);
  }

  async key(...keys: string[]) {
    await this.do(`key ${keys.join(" ")}`);
  }

  /** Puts this into the field that has the focus, in place of what is there. */
  async type(text: string) {
    await this.key("secondary-a");
    await this.do(`type "${text}"`);
  }

  /** The same for the field with this id. */
  async fill(id: string, text: string, within?: string) {
    await this.press(id, within);
    await this.type(text);
  }

  /** What the app has written about this since `mark`. With --background it opens no browser and copies nothing. */
  private told(what: "login page" | "copied" | "saved", mark: number, seconds?: number): Promise<string> {
    const told = () => this.lines(new RegExp(`^${what}: `), mark)[0]?.split(": ")[1];
    return until(`${this.name} to tell the ${what}`, told, seconds);
  }

  /** On the page or in the dialog for it. */
  async logInWith({ email, password }: Login) {
    await this.fill("email", email);
    // These fields are called what stands above them.
    await this.fill("パスワード", password);
    await this.press("log-in");
  }

  /** Presses what sends a code to this address, and types the one that is in the mail. */
  async prove(email: string, send: string) {
    const { mail } = this.stack;
    const number = mail.to(email).length + 1;
    await this.press(send);
    await this.fill("code", codeIn(await mail.wait(email, number)));
    await this.press("code-next");
  }

  /** From the page for logging in, with the link that somebody has sent. If the server sends mail, a code comes next. */
  async startRegistering(link: string, email: string) {
    await this.press("register");
    await this.fill("register-link", link);
    await this.fill("register-email", email);
    await this.press("register-send");
  }

  async finishRegistering(name: string, { password }: Login) {
    await this.fill("register-name", name);
    await this.fill("パスワード", password);
    await this.press("register-finish");
  }

  /** From the page for logging in. */
  async resetPassword({ email, password }: Login) {
    await this.press("forgot");
    await this.fill("forgot-email", email);
    await this.prove(email, "forgot-send");
    await this.fill("新しいパスワード", password);
    await this.press("forgot-set");
  }

  /** With the account of whoever is logged in in this browser, before the call or during it. */
  async logIn({ page }: WebPerson) {
    const mark = this.mark();
    if (await this.shows("leave")) {
      await this.press("more");
      await this.press("more-login");
    } else if (!(await this.shows("login-browser"))) {
      await this.press("login");
    }
    await this.press("login-browser");
    const tab = await page.context().newPage();
    await tab.goto(await this.told("login page", mark));
    await tab.getByRole("button", { name: "許可する", exact: true }).click();
    // The app itself answers with this page.
    await tab.getByText("ログインしました。アプリに戻ってください。").waitFor();
    await tab.close();
  }

  /** From the menu of the account, which every page has. */
  async chooseInAccount(what: "settings" | "accounts" | "server" | "logout") {
    await this.press("account");
    await this.press(what);
  }

  /** On the page of the server or in the own settings, and does not wait for what comes of it. */
  async startSettingService(service: Service, { password }: Login) {
    const dialog = "service-dialog";
    await this.press(`${kindOf(service)}-change`);
    await this.press(service, dialog);
    if (service === "azure") await this.fill("service-resource", resourceName, dialog);
    await this.fill("API キー", keys[service], dialog);
    await this.fill("現在のパスワード", password, dialog);
    await this.press("service-save", dialog);
  }

  /** The same, and it is saved. */
  async setService(service: Service, login: Login) {
    await this.startSettingService(service, login);
    await this.waitUntilGone("service-dialog");
  }

  async removeService(kind: ServiceKind, { password }: Login) {
    await this.press(`${kind}-remove`);
    await this.fill("現在のパスワード", password, "service-question");
    await this.press("service-confirm");
    await this.waitUntilGone("service-question");
  }

  /** The link that a button copies. */
  async copy(id: string): Promise<string> {
    const mark = this.mark();
    await this.press(id);
    return this.told("copied", mark);
  }

  /** Switches the camera on during a call. */
  async showCamera() {
    await this.press("camera-on");
    await this.waitFor("camera-off");
  }

  /** The file is in `saved` then. Returns where. */
  save(recording: string, file: string, seconds?: number): Promise<string> {
    return this.saveWith(`save-${recording}-${file}`, seconds);
  }

  /** The same for the button with this id. */
  async saveWith(id: string, seconds = 60): Promise<string> {
    const mark = this.mark();
    await this.press(id);
    return this.told("saved", mark, seconds);
  }

  /** The second at which the player is, and how long the file is. */
  async playsAt(): Promise<{ at: number; end: number }> {
    const { value } = await this.waitFor("player-line");
    const [at, end] = value!.split("/").map((time) =>
      time.trim().split(":").reduce((sum, part) => 60 * sum + Number(part), 0),
    );
    return { at: at!, end: end! };
  }

  /** Presses the line of the player at this second. */
  async goToSecond(second: number) {
    const { x, y, width, height } = (await this.inSight("player-line")).bounds;
    const { end } = await this.playsAt();
    // It is 15 points wide and never leaves the line.
    await this.do(`click ${x + 7.5 + ((width - 15) * second) / end} ${y + height / 2}`);
    await until(`the player to be at ${second} s`, async () => Math.abs((await this.playsAt()).at - second) <= 1, 5);
  }

  async quit() {
    if (this.process.exitCode !== null) return;
    const gone = once(this.process, "exit");
    this.process.stdin!.end();
    await Promise.race([gone, sleep(5000)]);
  }
}
