// What all parts of the test do with a meeting and with the files of a recording.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type {
  AudioTrack,
  InviteInfo,
  RecordingList,
  RecordingManifest,
  RecordingSummary,
} from "../../apps/web/src/generated/protocol.ts";
import { Cable } from "./cable.ts";
import { desktopHertz, DesktopPerson, newLogin, WebPerson } from "./people.ts";
import type { Services } from "./services.ts";
import { Sound } from "./sound.ts";
import { until, type Stack } from "./stack.ts";

/** The tone of everybody, in Hz. */
export const tones = { 司会: 660, 相方: 1000, 机上: desktopHertz, 遅刻: 820 };

/** For those who come with an account. The first one is the administrator's. */
export const logins = { 司会: newLogin("host"), 相方: newLogin("co-host"), 招待: newLogin("invited") };

export const notices = {
  audio: "音声のみを録音中",
  video: "映像と音声を録画中",
  /** Comes after one of the two above. */
  videoLost: " / 失われた映像があります。音声の録音は続いています。",
  /** What the mark in the top bar of the web client says to the two below. */
  failed: "録画失敗 / ",
  // Whoever may see the list of recordings is told more.
  failedVideo: "映像の一部または全部が保存できませんでした。音声はすべて保存されています。今は録画されていません。",
  failedVideoInList: "録画一覧から確認できます。",
  interrupted: "録画が途中で終了しました。今は録画されていません。",
  interruptedInList: "そこまでの音声は録画一覧から確認できます。",
};

type Plan = {
  title: string;
  /** Mail addresses, also of people who have no account yet. */
  coHosts?: string[];
  invited?: string[];
  /** Without these the page has the choices that every new meeting begins with. */
  guestEntry?: "許可" | "拒否";
  access?: "参加者全員";
};

/** On the pages for it, from the dashboard to that of the new meeting. Returns its link, which is the same for all. */
export async function createMeeting({ page }: WebPerson, plan: Plan): Promise<string> {
  const { title, coHosts = [], invited = [], guestEntry, access } = plan;
  await page.goto("/");
  await page.getByRole("link", { name: "新しいミーティング" }).click();
  // The page selects the title that is there. What somebody types before that would be mixed with it.
  await page.waitForFunction(() => document.activeElement?.matches("form input"));
  await page.getByLabel("ミーティング名").fill(title);
  for (const email of [...coHosts, ...invited]) {
    await page.getByLabel("招待する人のメールアドレス").fill(email);
    await page.getByRole("button", { name: "追加", exact: true }).click();
  }
  // The name of somebody comes to the host with them.
  for (const email of coHosts) await page.getByRole("checkbox", { name: `${email}：共同ホスト` }).check();
  if (guestEntry) await page.getByRole("radio", { name: guestEntry, exact: true }).check();
  if (access) await page.getByRole("radio", { name: access }).check();
  await page.getByRole("button", { name: "作成する" }).click();
  return page.getByRole("textbox", { name: "招待リンク", exact: true }).inputValue();
}

/**
 * The show: a host and a co-host in browsers, who have accounts, and a guest in the desktop app, whom the co-host lets
 * in, all with cameras. The cable is that of the co-host, who was invited before they had an account. Somebody else is
 * invited too and can come later: `invitation` is the link with which they register. The services for transcripts are in
 * the .env of the server, or the host, who is its administrator, sets `onPage` for everybody.
 */
export async function gather(stack: Stack, onPage?: Services) {
  await stack.start(onPage ? null : { speech: "elevenlabs", summary: "anthropic" });
  const [host, coHost] = await Promise.all([
    WebPerson.open(stack, "司会", { hertz: tones.司会, colour: "red" }),
    WebPerson.open(stack, "相方", { hertz: tones.相方, colour: "blue" }),
  ]);
  await host.setPassword(await stack.command("admin-link", logins.司会.email), logins.司会);
  await host.nameAccount();
  if (onPage) for (const service of Object.values(onPage)) await host.setService("/server", service, logins.司会);
  const [coHosts, invited] = [[logins.相方.email], [logins.招待.email]];
  const link = await createMeeting(host, { title: "通し確認", coHosts, invited });
  await coHost.register(await host.makeRegistrationLink(), logins.相方);
  const invitation = await host.makeRegistrationLink();
  const cable = await Cable.lay(coHost.page.context(), stack);
  await Promise.all([host.join(link), coHost.join(link)]);
  const desktop = new DesktopPerson(stack, "机上", { link, join: true });
  await until("the desktop client to wait", async () => (await desktop.label("entry-state"))?.startsWith("参加をリクエストしました"));
  await coHost.letIn("机上");
  await desktop.waitFor("leave");
  await desktop.showCamera();
  return { host, coHost, desktop, link, cable, invitation };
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

/** Waits until each of them sees exactly these people with these roles. */
export async function allSee(roles: Record<string, string>, people: (WebPerson | DesktopPerson)[]) {
  for (const person of people) {
    let seen = {};
    const right = async () => isDeepStrictEqual((seen = await person.people()), roles);
    await until(`${person.name} to see the roles`, right).catch(({ message }) =>
      assert.fail(`${message}: ${JSON.stringify(seen)}`),
    );
    // Once the app says it, its window has to show it.
    if (person instanceof DesktopPerson) assert.deepEqual(await person.peopleShown(), roles);
  }
}

/** Asks as the host: somebody who might have to ask for permission is not told. */
export async function isRecording(host: WebPerson, link: string): Promise<boolean> {
  const answer = await host.page.request.get(`/api/invites/${inviteOf(link)}`);
  const { recording_active } = (await answer.json()) as InviteInfo;
  assert.notEqual(recording_active, null);
  return recording_active!;
}

/** What names the meeting in its link. */
export const inviteOf = (link: string) => link.split("/").at(-1)!;

/**
 * Asks the server as this person, with their login and as a participant, whatever their client would let them do,
 * and also about the room of others.
 */
export function askServer(
  { page, joined }: WebPerson,
  method: string,
  path = "recording",
  body?: unknown,
  room = joined!.room_id,
) {
  return page.request.fetch(`/api/rooms/${room}/${path}`, {
    method,
    headers: joined ? { authorization: `Bearer ${joined.session_token}` } : {},
    data: body,
  });
}

/** All that have ended, once their videos have got their sound. */
export function recordings(person: WebPerson, room?: string): Promise<RecordingSummary[]> {
  return until("the videos to be finished", async () => {
    const list = (await (await askServer(person, "GET", "recordings", undefined, room)).json()) as RecordingList;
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
