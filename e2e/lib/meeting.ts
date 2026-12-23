// What all parts of the test do with a meeting and with the files of a recording.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type {
  InviteInfo,
  RecordingList,
  RecordingManifest,
  RecordingSummary,
} from "../../apps/web/src/generated/protocol.ts";
import { desktopHertz, DesktopPerson, WebPerson } from "./people.ts";
import { lateness, median, shift, Sound } from "./sound.ts";
import { until, type Stack } from "./stack.ts";

/** The tone of everybody, in Hz. */
export const tones = { 司会: 660, 相方: 1000, 机上: desktopHertz, 遅刻: 820 };

export type Links = { host: string; coHost: string; guest: string };

export const notices = {
  audio: "このミーティングは録音中です（音声のみ）",
  video: "このミーティングは録画中です（映像と音声）",
  videoLost: "このミーティングは録音中です（音声のみ）。失われた映像があります。音声の録音は続いています",
  failedVideo:
    "映像の一部または全部が保存できませんでした。音声はすべて保存されています。今は録画されていません。録画一覧で確認できます。",
};

export async function createMeeting({ page }: WebPerson, hostName: string, coHostName: string): Promise<Links> {
  await page.goto("/");
  await page.getByLabel("ミーティング名").fill("通し確認");
  await page.getByLabel("ホストの名前").fill(hostName);
  await page.getByRole("button", { name: "共同ホストを追加" }).click();
  await page.getByLabel("共同ホスト1の名前").fill(coHostName);
  await page.getByRole("button", { name: "作成してリンクを発行" }).click();
  const link = (label: string) => page.getByRole("textbox", { name: label }).inputValue();
  return {
    host: await link(`ホスト: ${hostName}`),
    coHost: await link(`共同ホスト: ${coHostName}`),
    guest: await link("ゲスト（全員共通）"),
  };
}

/** The show: a host and a co-host in browsers with cameras, and a guest in the desktop client. */
export async function gather(stack: Stack) {
  await stack.start();
  const [host, coHost] = await Promise.all([
    WebPerson.open(stack, "司会", { hertz: tones.司会, colour: "red" }),
    WebPerson.open(stack, "相方", { hertz: tones.相方, colour: "blue" }),
  ]);
  const links = await createMeeting(host, "司会", "相方");
  await Promise.all([host.join(links.host), coHost.join(links.coHost)]);
  const desktop = new DesktopPerson(stack, "机上", links.guest, true);
  await until("the desktop client to be in the room", () => desktop.shows("leave"));
  return { host, coHost, desktop, links };
}

/** Waits until all of them are told exactly this about the recording. */
export async function allAreTold(people: (WebPerson | DesktopPerson)[], notice: string, seconds = 30) {
  await Promise.all(
    people.map(async (person) => {
      let told = "nothing yet";
      await until(`${person.name} to be told "${notice}"`, async () => (told = await person.notice()) === notice, seconds)
        .catch((error) => assert.fail(`${error.message}, but was told "${told}"`));
    }),
  );
}

export async function isRecording(stack: Stack, link: string): Promise<boolean> {
  const answer = await fetch(`${stack.api}/api/invites/${link.split("/").at(-1)}`);
  return ((await answer.json()) as InviteInfo).recording_active;
}

/** Asks the server as this person, whatever their client would let them do. */
export function askServer(stack: Stack, { joined }: WebPerson, method: string, path = "recording", body?: unknown) {
  return fetch(`${stack.api}/api/rooms/${joined!.room_id}/${path}`, {
    method,
    headers: { authorization: `Bearer ${joined!.session_token}`, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
}

/** All that have ended, once their videos have got their sound. */
export function recordings(stack: Stack, person: WebPerson): Promise<RecordingSummary[]> {
  return until("the videos to be finished", async () => {
    const list = (await (await askServer(stack, person, "GET", "recordings")).json()) as RecordingList;
    const finished = list.recordings.every(({ video }) => video !== "finishing");
    return finished && list.recordings.toSorted((a, b) => a.started_at - b.started_at);
  }, 120);
}

export class Files {
  readonly folder: string;
  readonly manifest: RecordingManifest;
  readonly mixed: Sound;

  constructor(folder: string) {
    this.folder = folder;
    this.manifest = JSON.parse(readFileSync(join(folder, "manifest.json"), "utf8"));
    this.mixed = Sound.readWav(join(folder, this.manifest.mixed_file));
  }

  /** The audio files of everybody with this name. */
  of(name: string) {
    return this.manifest.participants
      .filter((track) => track.display_name === name)
      .map((track) => ({ track, sound: Sound.readWav(join(this.folder, track.file)) }));
  }

  only(name: string) {
    const [file, ...more] = this.of(name);
    assert.ok(file && more.length === 0, `exactly one file of ${name}`);
    return file;
  }

  video(n = 0) {
    const video = this.manifest.videos[n];
    assert.ok(video, "the manifest has the video");
    return {
      path: join(this.folder, video.file),
      /** The second of the audio files at which the video begins, as the manifest says. */
      begins: (video.started_at - this.manifest.started_at) / 1000,
    };
  }
}

/** The loudest that a tone gets over any 0.2 s between two seconds. */
export function loudest(sound: Sound, hertz: number, from = sound.begin, to = sound.end): number {
  const steps = sound.loudness(hertz, from, to);
  let most = 0;
  for (let n = 0; n + 40 <= steps.length; n += 20) {
    most = Math.max(most, steps.subarray(n, n + 40).reduce((a, b) => a + b) / 40);
  }
  return most;
}

/** First and last second at which a tone is heard, be it said ever so quietly. */
export function heardBetween(sound: Sound, hertz: number): [number, number] {
  const steps = sound.loudness(hertz, 0, sound.end);
  return [steps.findIndex((v) => v > 0.02) / 200, steps.findLastIndex((v) => v > 0.02) / 200];
}

/**
 * How many ms later than the manifest says the sound of the video begins, for each of the tones and in
 * four seconds at a time from `from` to `to` in the video. Zero is what everybody wants. Places where
 * the two do not sound alike are left out.
 */
export function videoOffsets(video: Sound, mixed: Sound, begins: number, tones: number[], from: number, to: number) {
  const found: { hertz: number; at: number; ms: number }[] = [];
  for (let at = from; at + 4 <= to; at += 2) {
    for (const hertz of tones) {
      const here = video.loudness(hertz, at, at + 4);
      const there = mixed.loudness(hertz, at + begins, at + begins + 4);
      const { ms, likeness } = shift(here, there, 1000);
      if (likeness > 0.8) found.push({ hertz, at, ms });
    }
  }
  return found;
}

export { lateness, median };
