// Half an hour with three people and video: scripts/e2e.sh long
import assert from "node:assert/strict";
import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import { allAreTold, Files, gather, lateness, median, notices, recordings, tones, videoOffsets } from "./lib/meeting.ts";
import { desktopHertz, type DesktopPerson, type WebPerson } from "./lib/people.ts";
import { Sound } from "./lib/sound.ts";
import { run, sleep, Stack } from "./lib/stack.ts";
import { readTracks, shown, watch } from "./lib/video.ts";

const minutes = Number(process.env.MINUTES ?? 30);
const stack = new Stack("long", 17980);
const say = (text: string) => console.log(`    ${text}`);
const round = (value: number) => Math.round(value * 10) / 10;
const web = [tones.司会, tones.相方];

let host: WebPerson;
let coHost: WebPerson;
let desktop: DesktopPerson;
let files: Files;
let drawn: number[][];

/** Megabytes in use now. */
async function memory() {
  const ids = await Promise.all([stack.container("egress"), stack.container("livekit")]);
  const format = "{{.MemUsage}} {{.CPUPerc}}";
  const { stdout } = await run("docker", ["stats", "--no-stream", "--format", format, ...ids]);
  const [egress, livekit] = stdout.trim().split("\n").map((line) => {
    const [, size, unit] = /^([\d.]+)([KMG])iB/.exec(line)!;
    return Number(size) * { K: 1 / 1024, M: 1, G: 1024 }[unit as "K" | "M" | "G"];
  }) as [number, number];
  const resident = async (pid?: number) =>
    Number((await run("ps", ["-o", "rss=", "-p", `${pid}`])).stdout) / 1024;
  return {
    egress,
    livekit,
    server: await resident(stack.server!.pid),
    desktop: await resident(desktop.process.pid),
    egressCores: parseFloat(stdout.split(" ").at(3)!) / 100,
  };
}

describe(`${minutes} minutes with three people and video`, () => {
  before(async () => {
    ({ host, coHost, desktop } = await gather(stack));
  }, { timeout: 180_000 });

  after(() => stack.stop());

  it("the recording runs to the end, and memory does not grow", { timeout: (minutes + 10) * 60_000 }, async () => {
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    const begin = Date.now();
    const samples: (Awaited<ReturnType<typeof memory>> & { minute: number })[] = [];
    const mark = desktop.mark();
    for (let n = 0; n <= minutes * 2; n++) {
      await sleep(begin + n * 30_000 - Date.now());
      samples.push({ minute: n / 2, ...(await memory()) });
      const now = samples.at(-1)!;
      if (n % 10 === 0 || n === minutes * 2) {
        say(
          `minute ${now.minute}: server ${round(now.server)} MB, Egress ${round(now.egress)} MB and ` +
            `${round(now.egressCores)} cores, LiveKit ${round(now.livekit)} MB, desktop ${round(now.desktop)} MB`,
        );
      }
      await allAreTold([host, coHost, desktop], notices.video, 1);
    }
    const heard = desktop.heard(mark);
    drawn = [await host.drawn(), await coHost.drawn()];

    const asked = Date.now();
    await host.press("録画を停止");
    await allAreTold([host, coHost, desktop], "", 150);
    const ready = (Date.now() - asked) / 1000;
    say(`files ready ${round(ready)} s after stop`);
    assert.ok(ready < 10, "a stop does not take longer the longer the recording is");

    for (const [name, hertz] of [["司会", 660], ["相方", 1000]] as const) {
      const right = heard[name]!.filter((tone) => tone === hertz).length;
      say(`the desktop heard ${name} in ${right} of ${minutes * 60} s`);
      // The synthetic people are silent for a whole second now and then.
      assert.ok(right === heard[name]!.length && right > minutes * 60 * 0.85);
    }

    // After five minutes everything that is used once is there.
    const settled = samples.filter(({ minute }) => minute >= Math.min(5, minutes / 2));
    for (const who of ["server", "egress", "livekit", "desktop"] as const) {
      const third = Math.ceil(settled.length / 3);
      const [early, end] = [settled.slice(0, third), settled.slice(-third)].map((part) => median(part.map((s) => s[who])));
      const most = Math.max(...samples.map((s) => s[who]));
      say(`${who}: ${round(early!)} MB early, ${round(end!)} MB late, at most ${round(most)} MB`);
      assert.ok(end! < early! * 1.25 + 20, `${who} grows`);
    }
  });

  it("all files are there", async () => {
    const [recording] = await recordings(stack, host);
    assert.equal(recording?.video, "complete");
    const folder = join(stack.recordings, recording!.id);
    files = new Files(folder);
    for (const name of readdirSync(folder)) {
      say(`${name}: ${round(statSync(join(folder, name)).size / 1e6)} MB`);
    }
    assert.deepEqual(files.manifest.participants.map((track) => track.gaps), [[], [], []]);
    say(`WAV ${round(files.mixed.end)} s, the server's list says ${(recording!.ended_at - recording!.started_at) / 1000} s`);
  });

  /** The first, the middle and the last part of something that lasts so many seconds. */
  const places = (seconds: number, length = 40) =>
    [["start", 10], ["middle", (seconds - length) / 2], ["end", seconds - length - 5]] as [string, number][];

  it("the people stay together", () => {
    const zero = files.manifest.started_at;
    const web = (["司会", "相方"] as const).map((name) => ({ hertz: tones[name], sound: files.only(name).sound }));
    const parts: { at: number; late: [number, number]; clear: boolean }[] = [];
    for (let at = 5; at + 20 < files.mixed.end; at += 20) {
      const [a, b] = web.map(({ hertz, sound }) => lateness(sound, zero, hertz, at, at + 20));
      parts.push({ at, late: [a!.ms, b!.ms], clear: Math.min(a!.likeness, b!.likeness) > 0.9 });
    }
    for (const [name, at] of places(files.mixed.end)) {
      const { late } = parts[Math.min(parts.length - 1, Math.round((at - 5) / 20))]!;
      say(`${name}: host ${round(late[0])} ms late, co-host ${round(late[1])} ms late`);
    }
    // When the Mac is busy, the delay of somebody can jump for some seconds. That blurs the likeness.
    const [clear, blurred] = [true, false].map((wanted) => parts.filter((part) => part.clear === wanted));
    const most = Math.max(...clear!.map(({ late }) => Math.abs(late[0] - late[1])));
    say(`host and co-host are never more than ${round(most)} ms apart in any 20 s`);
    say(`somebody's delay jumped at: ${blurred!.map(({ at }) => `${at} s`).join(", ") || "never"}`);
    assert.ok(most < 60 && blurred!.length <= parts.length * 0.05);

    // The desktop's tone is steady. Its phase tells how far its clock and the file move apart.
    const { sound } = files.only("机上");
    const wave = 1000 / desktopHertz;
    let [moved, last, least, greatest] = [0, sound.phaseMs(desktopHertz, 5), 0, 0];
    for (let at = 5; at + 1 < sound.end; at += 0.1) {
      const phase = sound.phaseMs(desktopHertz, at);
      moved += ((((phase - last + wave / 2) % wave) + wave) % wave) - wave / 2;
      [last, least, greatest] = [phase, Math.min(least, moved), Math.max(greatest, moved)];
    }
    say(`the desktop's tone moves by ${round(moved)} ms until the end (${round(least)} to ${round(greatest)} ms)`);
    assert.ok(greatest - least < 60);
  });

  it("the MP4 and the WAV files stay together", async () => {
    const { path, begins } = files.video();
    const video = await Sound.readMp4(path);
    const at = places(video.end).map(([name, from]) => {
      const found = videoOffsets(video, files.mixed, begins, web, from, from + 40).map(({ ms }) => ms);
      const ms = median(found);
      say(`${name}: the video's sound is ${round(ms)} ms off what the manifest says (${found.length} places)`);
      return ms;
    });
    assert.ok(at.every((ms) => Math.abs(ms) <= 40), "exact from the start to the end");
  });

  it("the MP4 shows both people to the end", async () => {
    const { path, begins } = files.video();
    const { video, audio } = readTracks(path);
    const pictures = await watch(path);
    const zero = files.manifest.started_at + begins * 1000;
    say(`${round(video.seconds)} s, ${pictures.length} pictures, ${round(pictures.length / video.seconds)} in a second, sound ${round(audio.seconds)} s`);
    assert.equal(pictures.length, video.samples.length);
    for (const [n, person] of [host, coHost].entries()) {
      const show = (from: number, to: number) => {
        const { lateMs, lost, frozenMs, readable } = shown(pictures, person.look.colour, zero, from, to, drawn[n]!);
        say(
          `${person.name} ${Math.round(from)} to ${Math.round(to)} s: ${round(lost * 100)} % of the pictures lost, ` +
            `still for at most ${Math.round(frozenMs)} ms, pictures ${Math.round(lateMs)} ms late`,
        );
        return { frozenMs, readable, lost };
      };
      for (const [, from] of places(video.seconds)) show(from, from + 40);
      const whole = show(5, video.seconds);
      assert.ok(whole.readable > 0.99 && whole.frozenMs < 1000 && whole.lost < 0.4);
    }
  });
});
