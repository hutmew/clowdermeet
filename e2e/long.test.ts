// Half an hour with three people and their cameras, one of them in the app: scripts/e2e.sh long
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import { round, say, talkIsRight, videoIsRight } from "./lib/finished.ts";
import { allAreTold, Files, gather, notices, recordings } from "./lib/meeting.ts";
import { desktopHertz, type DesktopPerson, type WebPerson } from "./lib/people.ts";
import { median } from "./lib/sound.ts";
import { run, sleep, Stack, until } from "./lib/stack.ts";

const minutes = Number(process.env.MINUTES ?? 30);
const stack = new Stack("long", 17980);

let host: WebPerson;
let coHost: WebPerson;
let desktop: DesktopPerson;
let files: Files;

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

  const reload = { gone: 0, back: 0 };

  it("the recording runs to the end, and memory does not grow", { timeout: (minutes + 10) * 60_000 }, async () => {
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    const begin = Date.now();
    const samples: (Awaited<ReturnType<typeof memory>> & { minute: number })[] = [];
    const mark = desktop.mark();
    const steps = minutes * 2;
    for (let n = 0; n <= steps; n++) {
      await sleep(begin + n * 30_000 - Date.now());
      samples.push({ minute: n / 2, ...(await memory()) });
      const now = samples.at(-1)!;
      if (n % 10 === 0 || n === steps) {
        say(
          `minute ${now.minute}: server ${round(now.server)} MB, Egress ${round(now.egress)} MB and ` +
            `${round(now.egressCores)} cores, LiveKit ${round(now.livekit)} MB, desktop ${round(now.desktop)} MB`,
        );
      }
      await allAreTold([host, coHost, desktop], notices.video, 1);
      // The first third is talk, the second one music, and before the last one somebody reloads the page.
      if (n === Math.floor(steps / 3)) {
        const heard = desktop.heard(mark);
        for (const person of [host, coHost]) {
          const right = heard[person.name]!.filter((tone) => tone === person.hertz).length;
          say(`the desktop heard ${person.name} in ${right} of ${n * 30} s`);
          // The synthetic people are silent for a whole second now and then.
          assert.ok(right === heard[person.name]!.length && right > n * 30 * 0.85);
        }
        await host.perform("music");
      }
      if (n === Math.floor((2 * steps) / 3)) {
        await host.perform("talk");
        reload.gone = Date.now();
        await coHost.page.reload();
        await coHost.isInside();
        reload.back = Date.now();
      }
    }

    const asked = Date.now();
    await host.stopRecording();
    const goesOn = async (person: WebPerson | DesktopPerson) => {
      await allAreTold([person], "", 150);
      say(`${person.name} can go on ${round((Date.now() - asked) / 1000)} s after stop`);
    };
    await Promise.all([host, coHost, desktop].map(goesOn));
    const took = Date.now() - asked;
    // Where the time went.
    const log = readFileSync(join(stack.folder, "server.log"), "utf8").split("\n");
    for (const line of log) if (/stopping a recording:|the audio files are finished/.test(line)) say(line);
    assert.ok(took < 10_000, "a stop does not take longer the longer the recording is");
    const [recording] = await recordings(host);
    say(`the video is finished ${round((Date.now() - asked) / 1000)} s after stop`);
    assert.equal(recording?.video, "complete");
    files = new Files(join(stack.recordings, recording.id));
    for (const { name, size_bytes } of recording.files) say(`${name}: ${round(size_bytes / 1e6)} MB`);
    assert.deepEqual(readdirSync(files.folder).toSorted(), recording.files.map(({ name }) => name).toSorted());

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

  it("everybody has one file, in which only the reload is missing", () => {
    for (const name of ["司会", "机上"]) assert.deepEqual(files.gaps(files.only(name).track), []);
    const { track, sound } = files.only("相方");
    const [gap, ...more] = files.gaps(track);
    assert.ok(gap && more.length === 0, `one gap: ${JSON.stringify(files.gaps(track))}`);
    say(`reloaded at ${round(files.at(reload.gone))} s, nothing from ${gap[0].toFixed(2)} to ${gap[1].toFixed(2)} s`);
    const zero = files.manifest.started_at;
    const end = files.mixed.end - 0.5;
    talkIsRight("司会", files.only("司会").sound, zero, host, 0.5, end);
    talkIsRight("相方", sound, zero, coHost, 0.5, files.at(reload.gone));
    talkIsRight("相方", sound, zero, coHost, gap[1] + 1, end);
  });

  it("the clock of the desktop does not run away from that of the files", () => {
    // Its tone is steady, so the phase tells.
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

  it("the MP4 is right from the first second to the last", async () => {
    await videoIsRight(files, 0, [
      { person: host },
      { person: coHost, to: files.at(reload.gone) },
      { person: coHost, from: files.at(reload.back) + 3 },
      { person: desktop },
    ]);
  });

  it("the MP4 plays from the server at once, at any place", async () => {
    const size = statSync(files.video().path).size;
    const list = await host.openRecordings();
    const pressed = Date.now();
    await list.getByRole("button", { name: "映像（全員）を再生" }).click();
    const player = list.locator("video");
    await until("the video to play", () => player.evaluate((video: HTMLVideoElement) => video.currentTime > 0.1));
    say(`${round(size / 1e6)} MB play after ${Date.now() - pressed} ms`);
    assert.ok(Date.now() - pressed < 2000);
    const length = await player.evaluate((video: HTMLVideoElement) => video.duration);
    for (const target of [length - 2, 5, length / 2]) {
      const { at, tookMs, late } = await host.still(player, target, files.manifest.videos[0]!.started_at);
      say(`at ${round(target)} s the player shows ${round(at)} s after ${Math.round(tookMs)} ms, ${JSON.stringify(late)} ms late`);
      assert.ok(Math.abs(at - target) < 0.1 && tookMs < 2000);
      for (const colour of ["red", "blue", "yellow"] as const) assert.ok(Math.abs(late[colour]!) < 150);
    }
  });
});
