// What all parts of the test do with a meeting and with the files of a recording.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type {
  AudioTrack,
  InviteInfo,
  RecordingList,
  RecordingManifest,
  RecordingSummary,
} from "../../apps/web/src/generated/protocol.ts";
import { Cable } from "./cable.ts";
import { desktopHertz, DesktopPerson, WebPerson } from "./people.ts";
import { Sound } from "./sound.ts";
import { until, type Stack } from "./stack.ts";

/** The tone of everybody, in Hz. */
export const tones = { 司会: 660, 相方: 1000, 机上: desktopHertz, 遅刻: 820 };

export type Links = { host: string; coHost: string; guest: string };

export const notices = {
  audio: "音声のみを録音中",
  video: "映像と音声を録画中",
  /** Comes after one of the two above. */
  videoLost: " / 失われた映像があります。音声の録音は続いています。",
  /** What the mark in the top bar of the web client says to the two below. */
  failed: "録画失敗 / ",
  // Whoever may see the list of recordings is told more, and the desktop client has none.
  failedVideo: "映像の一部または全部が保存できませんでした。音声はすべて保存されています。今は録画されていません。",
  failedVideoInList: "録画一覧から確認できます。",
  interrupted: "録画が途中で終了しました。今は録画されていません。",
  interruptedInList: "そこまでの音声は録画一覧から確認できます。",
};

export async function createMeeting({ page }: WebPerson, hostName: string, coHostName: string): Promise<Links> {
  await page.goto("/");
  await page.getByLabel("ミーティング名").fill("通し確認");
  await page.getByLabel("ホストの名前").fill(hostName);
  await page.getByRole("button", { name: "共同ホストを追加" }).click();
  await page.getByLabel("共同ホスト1の名前").fill(coHostName);
  await page.getByRole("button", { name: "作成してリンクを発行" }).click();
  const link = (label: string) => page.getByRole("textbox", { name: label, exact: true }).inputValue();
  return {
    host: await link(`ホスト ${hostName}のリンク`),
    coHost: await link(`共同ホスト ${coHostName}のリンク`),
    guest: await link("ゲストのリンク"),
  };
}

/**
 * The show: a host and a co-host in browsers with cameras, and a guest in the desktop client. The cable is
 * that of the co-host.
 */
export async function gather(stack: Stack) {
  await stack.start();
  const [host, coHost] = await Promise.all([
    WebPerson.open(stack, "司会", { hertz: tones.司会, colour: "red" }),
    WebPerson.open(stack, "相方", { hertz: tones.相方, colour: "blue" }),
  ]);
  const links = await createMeeting(host, "司会", "相方");
  const cable = await Cable.lay(coHost.page.context(), stack);
  await Promise.all([host.join(links.host), coHost.join(links.coHost)]);
  const desktop = new DesktopPerson(stack, "机上", links.guest, true);
  await until("the desktop client to be in the room", () => desktop.shows("leave"));
  return { host, coHost, desktop, links, cable };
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

/** Asks the server as this person, whatever their client would let them do, and also about the room of others. */
export function askServer(
  stack: Stack,
  { joined }: WebPerson,
  method: string,
  path = "recording",
  body?: unknown,
  room = joined!.room_id,
) {
  return fetch(`${stack.api}/api/rooms/${room}/${path}`, {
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

  /** The second of the audio files at a time of the clock. */
  at(time: number): number {
    return (time - this.manifest.started_at) / 1000;
  }

  /**
   * The seconds from which to which the manifest says that nothing came. When the media server gives up on
   * somebody without a network, WebRTC delivers a last bit of faint noise, which makes two gaps out of one.
   */
  gaps({ gaps }: AudioTrack): [from: number, to: number][] {
    const joined: [number, number][] = [];
    for (const { start_sample, length_samples } of gaps) {
      const [from, to] = [start_sample, start_sample + length_samples].map((n) => n / this.manifest.sample_rate);
      const last = joined.at(-1);
      if (last && from! - last[1] < 0.1) last[1] = to!;
      else joined.push([from!, to!]);
    }
    return joined;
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
