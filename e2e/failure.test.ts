// The media server and the video recorder break during a recording: scripts/e2e.sh failure
import assert from "node:assert/strict";
import { existsSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import {
  allAreTold,
  Files,
  gather,
  lateness,
  notices,
  recordings,
  tones,
} from "./lib/meeting.ts";
import type { DesktopPerson, WebPerson } from "./lib/people.ts";
import { fullTime } from "./lib/signal.ts";
import { root, run, sleep, Stack, until } from "./lib/stack.ts";
import { shown, watch } from "./lib/video.ts";

const stack = new Stack("failure", 18080);
const say = (text: string) => console.log(`    ${text}`);
const round = (value: number) => Math.round(value * 10) / 10;

let host: WebPerson;
let coHost: WebPerson;
let desktop: DesktopPerson;

/** Prints what each client shows whenever it changes. */
function follow(since: number) {
  let on = true;
  const screens = [host, coHost, desktop].map(async (person) => {
    for (let last = ""; on; await sleep(200)) {
      const now = [await person.notice(), await person.connection()].filter(Boolean).join(" / ") || "nothing";
      if (now !== last) say(`${round((Date.now() - since) / 1000)} s: ${person.name} is told: ${now}`);
      last = now;
    }
  });
  return async () => {
    on = false;
    await Promise.all(screens);
  };
}

async function everybodyHearsEverybody() {
  for (const [person, others] of [[host, [1000, 440]], [coHost, [660, 440]]] as const) {
    await until(`${person.name} to hear ${others}`, async () => {
      const loudness = await person.hears([...others]);
      return others.every((hertz) => loudness[hertz]! > 0.05);
    }, 60);
  }
  const mark = desktop.mark();
  await until("the desktop to hear both", () => Object.keys(desktop.heard(mark)).length === 2, 60);
}

async function filesOf(n: number): Promise<Files> {
  const recording = (await recordings(stack, host))[n];
  assert.ok(recording, `recording ${n + 1} is listed`);
  const folder = join(stack.recordings, recording.id);
  for (const name of readdirSync(folder)) say(`on disk: ${name}, ${round(statSync(join(folder, name)).size / 1e6)} MB`);
  say(`listed: ${recording.files.map((file) => file.name).join(", ")}`);
  for (const file of recording.files) assert.ok(existsSync(join(folder, file.name)), file.name);
  return new Files(folder);
}

/** Every syllable between two seconds is there and at its time. */
function isWhole(files: Files, from: number, to: number) {
  for (const name of ["司会", "相方"] as const) {
    const { ms, likeness } = lateness(files.only(name).sound, files.manifest.started_at, tones[name], from, to);
    say(`${name} from ${round(from)} to ${round(to)} s: ${round(ms)} ms late, likeness ${likeness.toFixed(3)}`);
    assert.ok(Math.abs(ms) < 150 && likeness > 0.9);
  }
}

describe("something breaks during a recording", () => {
  before(async () => {
    ({ host, coHost, desktop } = await gather(stack));
  }, { timeout: 180_000 });

  after(() => stack.stop());

  let broke = 0;
  let back = 0;

  it("the media server restarts: everybody comes back and the recording goes on", async (t) => {
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    await sleep(8000);
    const id = await stack.container("livekit");
    broke = Date.now();
    t.after(follow(broke));
    await run("docker", ["restart", "--timeout", "0", id]);
    await Promise.all(
      [host, coHost, desktop].map((person) =>
        until(`${person.name} to be told`, async () => (await person.connection()).includes("再接続"), 10),
      ),
    );
    await stack.healthy("livekit");
    await everybodyHearsEverybody();
    back = Date.now();
    say(`everybody hears everybody again after ${round((back - broke) / 1000)} s at most`);
    await sleep(10_000);
    for (const person of [host, coHost, desktop]) assert.equal(await person.connection(), "");
    await allAreTold([host, coHost, desktop], notices.video, 1);
    await host.press("録画を停止");
    await allAreTold([host, coHost, desktop], "", 90);
  });

  it("the files have one hole while the media server was away", async () => {
    const files = await filesOf(0);
    const at = (time: number) => (time - files.manifest.started_at) / 1000;
    const rate = files.manifest.sample_rate;
    say(`the media server was killed at ${round(at(broke))} s`);
    let whole = 0;
    for (const { display_name, gaps } of files.manifest.participants) {
      const [gap, ...more] = gaps.map((gap) => [gap.start_sample / rate, gap.length_samples / rate] as const);
      assert.ok(gap && more.length === 0, `one hole for ${display_name}: ${JSON.stringify(gaps)}`);
      say(`${display_name}: nothing from ${round(gap[0])} s on, for ${round(gap[1])} s`);
      assert.ok(Math.abs(gap[0] - at(broke)) < 1 && gap[1] < 15, "it is short");
      whole = Math.max(whole, gap[0] + gap[1]);
    }
    isWhole(files, 1, at(broke) - 0.5);
    isWhole(files, whole + 1, files.mixed.end - 1);

    const { path, begins } = files.video();
    const pictures = await watch(path);
    const zero = files.manifest.started_at + begins * 1000;
    for (const person of [host, coHost]) {
      const drawn = await person.drawn();
      const end = pictures.at(-1)!.time;
      const [all, late] = [1, end - 8].map((from) => shown(pictures, person.look.colour, zero, from, end, drawn));
      say(`the video of ${person.name} stands still for ${round(all!.frozenMs / 1000)} s`);
      assert.ok(all!.frozenMs < 20_000 && late!.frozenMs < 500 && late!.readable > 0.95, "it moves again");
    }
  });

  it("the video recorder is killed: everybody is told, and the audio goes on", async (t) => {
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    await sleep(14_000);
    const id = await stack.container("egress");
    broke = Date.now();
    t.after(follow(broke));
    await run("docker", ["kill", id]);
    // Egress writes the video in its own container and moves it to the recordings when it is finished.
    const { stdout } = await run("docker", ["diff", id]);
    const left = stdout.split("\n").filter((line) => line.endsWith(".mp4"));
    say(`the unfinished video is in the container: ${left.join(", ") || "no"}`);
    await allAreTold([host, coHost, desktop], notices.videoLost, 90);
    const known = (Date.now() - broke) / 1000;
    say(`everybody knew after ${round(known)} s`);
    assert.ok(known < 20, "nobody believes for long that video is being recorded");

    await run("docker", ["start", id]);
    await stack.healthy("egress");
    await host.press("映像も録画する");
    await allAreTold([host, coHost, desktop], `${notices.video}${notices.videoLost.slice(notices.audio.length)}`);
    await sleep(15_000);
    await host.press("録画を停止");
    await allAreTold([host, coHost, desktop], notices.failedVideo, 90);
  });

  it("the audio is whole, and the second video is there", async () => {
    const files = await filesOf(1);
    assert.deepEqual(files.manifest.participants.map((track) => track.gaps), [[], [], []]);
    isWhole(files, 1, files.mixed.end - 1);
    assert.equal(files.manifest.videos.length, 1);
    const pictures = await watch(files.video().path);
    say(`the second video begins at ${round(files.video().begins)} s and has ${pictures.length} pictures`);
    assert.ok(pictures.length > 300);

    const { stdout } = await run(join(root, "scripts/recover-video.sh"), [files.folder]);
    const recovered = await watch(stdout.trim());
    const made = recovered.flatMap(({ clocks: { red }, time }) => {
      const near = files.manifest.started_at + time * 1000;
      return red == null ? [] : [(fullTime(red, near) - files.manifest.started_at) / 1000];
    });
    const [first, last] = [made[0], made.at(-1)];
    say(`the first video is back from ${round(first!)} to ${round(last!)} s`);
    // The rest was in a piece that was not finished.
    assert.ok(last! - first! > 6 && recovered.length / recovered.at(-1)!.time > 29);
  });

  it("the video recorder stands still for a while: the pictures after it are in their place", async () => {
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    await sleep(10_000);
    const id = await stack.container("egress");
    await run("docker", ["pause", id]);
    await sleep(3000);
    await run("docker", ["unpause", id]);
    await sleep(10_000);
    await allAreTold([host, coHost, desktop], notices.video, 1);
    await host.press("録画を停止");
    await allAreTold([host, coHost, desktop], "", 90);

    const files = await filesOf(2);
    const { path, begins } = files.video();
    const pictures = await watch(path);
    const zero = files.manifest.started_at + begins * 1000;
    const late = (from: number, to: number) =>
      shown(pictures, host.look.colour, zero, from, to, []).lateMs;
    const end = pictures.at(-1)!.time;
    say(`from ${round(begins)} s, pictures ${round(late(2, 8))} ms late before and ${round(late(end - 5, end))} ms after`);
    assert.ok(Math.abs(late(2, 8)) <= 80 && Math.abs(late(end - 5, end)) <= 80);
  });
});
