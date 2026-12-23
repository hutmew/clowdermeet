// The whole system in a few minutes: scripts/e2e.sh quick
import assert from "node:assert/strict";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import {
  allAreTold,
  askServer,
  Files,
  gather,
  heardBetween,
  isRecording,
  lateness,
  loudest,
  notices,
  recordings,
  tones,
  videoOffsets,
  type Links,
} from "./lib/meeting.ts";
import { DesktopPerson, desktopHertz, roleNames, WebPerson } from "./lib/people.ts";
import type { Colour } from "./lib/signal.ts";
import { lastFinished, lastSaid, Sound } from "./lib/sound.ts";
import { sleep, Stack, until } from "./lib/stack.ts";
import { readTracks, shown, watch } from "./lib/video.ts";

const stack = new Stack("quick", 17880);
const say = (text: string) => console.log(`    ${text}`);
const round = (value: number) => Math.round(value * 10) / 10;

const roles = { 司会: roleNames.host, 相方: roleNames.co_host, 机上: roleNames.guest };
type Name = keyof typeof tones;
const names = Object.keys(tones) as Name[];

let links: Links;
let host: WebPerson;
let coHost: WebPerson;
let late: WebPerson;
let desktop: DesktopPerson;

/** When things happened in a recording, in ms of the clock. */
type Times = { videoAsked: number; joined: number; left: number };

describe("a meeting with the real clients", () => {
  before(async () => {
    ({ host, coHost, desktop, links } = await gather(stack));
    late = await WebPerson.open(stack, "遅刻", { hertz: tones.遅刻, colour: "green" });
  }, { timeout: 180_000 });

  after(() => stack.stop());

  it("(a) everybody hears everybody else", async () => {
    const all = [660, 1000, 440];
    for (const [person, others] of [[host, [1000, 440]], [coHost, [660, 440]]] as const) {
      await until(`${person.name} to hear ${others} and nothing else`, async () => {
        const loudness = await person.hears(all);
        return all.every((hertz) => others.some((other) => other === hertz) === loudness[hertz]! > 0.05);
      }, 15);
    }
    const mark = desktop.mark();
    await until("the desktop to hear both others", () => {
      const heard = desktop.heard(mark);
      return heard.司会?.length && heard.相方?.length;
    });
    const { 司会, 相方, ...others } = desktop.heard(mark);
    assert.deepEqual([new Set(司会), new Set(相方), others], [new Set([660]), new Set([1000]), {}]);
  });

  it("(a) everybody sees the video of the others", async () => {
    for (const [person, other, colour] of [[host, "相方", "blue"], [coHost, "司会", "red"]] as const) {
      const first = await until(`${person.name} to see ${other}`, () => person.sees(other));
      await sleep(1000);
      const second = await until(`${person.name} to go on seeing ${other}`, () => person.sees(other));
      assert.deepEqual([first.colour, second.colour], [colour, colour]);
      say(`${person.name} sees ${other} ${second.ageMs} ms late`);
      assert.ok(second.ageMs < 1000, "the video moves on");
      assert.equal(await person.page.getByLabel("机上の映像").count(), 0, "the desktop has no camera");
    }
    // Decoded pictures of each video in 5 s.
    const mark = desktop.mark();
    const reports = await until("the desktop to report on both videos", () => {
      const lines = desktop.lines(/ pictures/, mark);
      return new Set(lines.map((line) => /track=(\S+)/.exec(line)?.[1])).size === 2 && lines;
    });
    for (const line of reports) assert.ok(Number(/decoded: (\d+)/.exec(line)?.[1]) > 50, line);
    const [early, late] = [await desktop.clocks(), await desktop.clocks()];
    for (const clocks of [early, late]) assert.deepEqual(Object.keys(clocks).toSorted(), ["blue", "red"]);
    for (const colour of ["blue", "red"] as const) {
      const [first, second] = [early[colour]!, late[colour]!];
      say(`the desktop shows ${colour} ${second.ageMs} ms late, ${second.made - first.made} ms after the first time`);
      assert.ok(second.made > first.made && second.ageMs < 1000, "the video moves on");
    }
  });

  it("(a) everybody sees the right roles", async () => {
    for (const person of [host, coHost]) assert.deepEqual(await person.people(), roles);
    assert.deepEqual(await desktop.people(), roles);
  });

  it("(c) the address bar does not show the link, which would make anybody the host", () => {
    for (const { page } of [host, coHost]) assert.equal(page.url(), `${stack.origin}/join`);
  });

  const first = {} as Times;

  it("(b) the co-host records audio, and everybody is told, also who has not joined yet", async () => {
    await late.page.goto(links.guest);
    await until("the guest link to be ready", async () => (await late.warning()) === "現在、録画はしていません。");
    const outside = new DesktopPerson(stack, "廊下", links.guest, false);
    await until("the desktop client to know the link", async () => (await outside.text()).includes("ゲストとして参加します"));
    assert.equal(await outside.shows("recording-warning"), false);
    await allAreTold([host, coHost, desktop], "");

    await coHost.record("音声のみ");
    await allAreTold([host, coHost, desktop], notices.audio);
    await until("a warning for who has not joined yet", async () =>
      (await late.warning()).startsWith("このミーティングは現在録画（録音）中です。"),
    );
    await until("the same warning in the desktop client", () => outside.shows("recording-warning"));
    await outside.quit();
    const elapsed = async () => (await host.page.getByTestId("elapsed").innerText()).replace("0:", "");
    const before = Number(await elapsed());
    await sleep(3000);
    assert.ok(Number(await elapsed()) >= before + 2, "the time runs");
    first.joined = Date.now();
    await late.enter();
    await allAreTold([late], notices.audio);
  });

  it("(c) a guest has no recording button", async () => {
    // The driver of the desktop client can press what is there.
    await until("the desktop to have its other buttons", () => desktop.shows("mute"));
    for (const id of ["record", "record-stop", "record-video", "record-wait"]) {
      assert.equal(await desktop.shows(id), false, id);
    }
    const buttons = await late.page.getByRole("button").allInnerTexts();
    assert.ok(buttons.includes("退出"));
    assert.deepEqual(buttons.filter((text) => /録画(?!一覧)|停止/.test(text)), []);
    assert.equal(await host.page.getByRole("button", { name: "録画を停止" }).count(), 1);
  });

  it("(c) the server refuses a guest who asks all the same", async () => {
    for (const [method, body] of [["PUT", { mode: "video" }], ["PUT", { mode: "audio" }], ["DELETE"]] as const) {
      const answer = await askServer(stack, late, method, "recording", body);
      assert.equal(answer.status, 403, method);
      assert.equal((await answer.json()).code, "forbidden");
    }
    const nobody = await fetch(`${stack.api}/api/rooms/${late.joined!.room_id}/recording`, { method: "DELETE" });
    assert.equal(nobody.status, 401);
    await sleep(1000);
    await allAreTold([host, coHost, late, desktop], notices.audio, 1);
  });

  it("(b) the co-host adds video and stops", async () => {
    first.videoAsked = Date.now();
    await coHost.press("映像も録画する");
    await allAreTold([host, coHost, late, desktop], notices.video);
    say(`video ran ${round((Date.now() - first.videoAsked) / 1000)} s after it was asked for`);
    await sleep(10_000);
    first.left = Date.now();
    await late.leave();
    await sleep(8000);
    await coHost.press("録画を停止");
    await allAreTold([host, coHost, desktop], "");
    assert.equal((await recordings(stack, host)).length, 1);
  });

  filesAreRight("(d) audio, then video, with somebody who comes late and leaves early", 0, first);

  it("(b) the host records with video from the start", async () => {
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    // The steady tone keeps the video's sound from catching up, once in 20 times for more than 16 s.
    await sleep(25_000);
    await host.press("録画を停止");
    await allAreTold([host, coHost, desktop], "");
    assert.equal((await recordings(stack, host)).length, 2);
  });

  filesAreRight("(d) video from the start", 1);

  const reload = { gone: 0, back: 0 };

  it("(f) the co-host's page is reloaded during a recording", async () => {
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    await sleep(5000);
    reload.gone = Date.now();
    await coHost.page.reload();
    // The page has forgotten the person: it asks for the name again and warns about the recording.
    await until("the page to ask for the name", async () => (await coHost.warning()).startsWith("このミーティングは現在"));
    reload.back = Date.now();
    await coHost.enter();
    await allAreTold([coHost], notices.video);
    await until("everybody to be there once", async () =>
      Object.keys(await host.people()).length === 3 && (await host.page.locator("ul.people li").count()) === 3,
    );
    await sleep(8000);
  });

  it("(e) the recording ends by itself when everybody has left", async () => {
    // Each in a different way: the tab is closed, the app is quit, and the button is pressed.
    await coHost.closeTab();
    await until("the host to see that the co-host is gone", async () => !("相方" in (await host.people())), 5);
    await desktop.quit();
    await until("the host to be alone", async () => Object.keys(await host.people()).length === 1);
    assert.equal(await isRecording(stack, links.guest), true);
    await host.leave();
    const left = Date.now();
    await until("the recording to end", async () => !(await isRecording(stack, links.guest)), 60);
    say(`the recording was over ${round((Date.now() - left) / 1000)} s after the last person had left`);
  });

  it("(e) it is listed and plays for somebody who comes back through the link", async () => {
    await host.join(links.host);
    await host.press("録画一覧");
    const list = host.page.getByRole("region", { name: "録画一覧" });
    await until("three recordings", async () => (await list.locator("h3").count()) === 3);
    // The newest is on top.
    const newest = list.locator("li:has(h3)").first();
    assert.match(await newest.locator("h3").innerText(), /映像あり/);
    for (const [label, element] of [["全員の音声（ミックス）", "audio"], ["映像（全員）", "video"]] as const) {
      await newest.getByRole("button", { name: `${label}を再生` }).click();
      const player = newest.locator(element);
      await until(`${label} to play`, () => player.evaluate((media: HTMLMediaElement) => media.currentTime > 1));
      assert.equal(await player.evaluate((media: HTMLMediaElement) => media.error), null);
    }
    assert.equal(await newest.locator("video").evaluate((video: HTMLVideoElement) => video.videoWidth), 1280);
  });

  it("(f) the reloaded person has a second file, and only the time away is missing", async () => {
    const files = await filesOf(2);
    const all = files.of("相方");
    assert.equal(all.length, 2, "files of the person who reloaded");
    const [a, b] = all.map(({ sound }) => heardBetween(sound, tones.相方));
    const at = (time: number) => (time - files.manifest.started_at) / 1000;
    const last = at(lastSaid(tones.相方, reload.gone));
    say(`left at ${round(at(reload.gone))} s, last spoke at ${round(last)} s, first file sounds until ${round(a![1])} s`);
    say(`joined again at ${round(at(reload.back))} s, second file sounds from ${round(b![0])} s`);
    assert.ok(a![1] > last - 0.3 && a![1] < at(reload.gone) + 0.3);
    assert.ok(b![0] > at(reload.back) && b![0] < at(reload.back) + 2.5);
    for (const name of ["司会", "机上"] as const) assert.equal(files.of(name).length, 1);
    // The reload can cut a syllable, and half a one is not alike.
    a![1] = at(lastFinished(tones.相方, reload.gone - 100));
    for (const [n, { sound }] of all.entries()) {
      const { ms, likeness } = lateness(sound, files.manifest.started_at, tones.相方, [a, b][n]![0], [a, b][n]![1]);
      assert.ok(Math.abs(ms) < 150 && likeness > 0.9, `file ${n + 1} is ${ms} ms late, likeness ${likeness}`);
    }
  });

  it("(b) the desktop client is told too when it comes in during a recording", async () => {
    await host.record("音声のみ");
    await allAreTold([host], notices.audio);
    const latecomer = new DesktopPerson(stack, "廊下", links.guest, true);
    await until("the desktop client to be in the room", () => latecomer.shows("leave"));
    await allAreTold([latecomer], notices.audio);
    await latecomer.quit();
    await host.press("録画を停止");
    await allAreTold([host], "");
  });
});

async function filesOf(n: number): Promise<Files> {
  const recording = (await recordings(stack, host))[n];
  assert.ok(recording, `recording ${n + 1} is listed`);
  return new Files(join(stack.recordings, recording.id));
}

function filesAreRight(title: string, n: number, times?: Times) {
  describe(title, () => {
    let files: Files;
    let videoSound: Sound;
    const present = names.filter((name) => times || name !== "遅刻");
    before(async () => {
      files = await filesOf(n);
      videoSound = await Sound.readMp4(files.video().path);
    });

    /** The seconds of the audio files in which somebody was there for certain. */
    const during = (name: Name): [number, number] => {
      const at = (time: number) => (time - files.manifest.started_at) / 1000;
      return name === "遅刻" ? [at(times!.joined) + 2.5, at(times!.left) - 0.5] : [0.5, files.mixed.end - 1];
    };

    it("everybody has one file with their own tone and no other", () => {
      assert.deepEqual(files.manifest.participants.map((track) => track.display_name).toSorted(), present.toSorted());
      for (const name of present) {
        const { sound } = files.only(name);
        const loudness = names.map((other) => loudest(sound, tones[other]));
        say(`${name}: ${names.map((other, k) => `${tones[other]} Hz ${loudness[k]!.toFixed(4)}`).join(", ")}`);
        names.forEach((other, k) => {
          if (other === name) assert.ok(loudness[k]! > 0.1, `${name} is in the own file`);
          else assert.ok(loudness[k]! < 0.01, `${other} is in the file of ${name}`);
        });
      }
    });

    it("every tone is at the time at which it was made, in the own file and in the mix", () => {
      for (const name of present) {
        const [from, to] = during(name);
        const { sound } = files.only(name);
        assert.equal(sound.samples.length, files.mixed.samples.length);
        if (name === "机上") {
          for (const file of [sound, files.mixed]) {
            const quiet = file.loudness(desktopHertz, from, to).filter((value) => value < 0.15).length;
            assert.equal(quiet, 0, "the steady tone has no holes");
          }
          continue;
        }
        const own = lateness(sound, files.manifest.started_at, tones[name], from, to);
        const mixed = lateness(files.mixed, files.manifest.started_at, tones[name], from, to);
        say(`${name}: ${round(own.ms)} ms late in the own file, ${round(mixed.ms)} ms in the mix`);
        assert.ok(own.likeness > 0.9 && mixed.likeness > 0.9, `likeness ${own.likeness} ${mixed.likeness}`);
        assert.ok(Math.abs(own.ms) < 150, `${name} is ${round(own.ms)} ms off`);
        assert.ok(Math.abs(mixed.ms - own.ms) < 3, "the mix is together with the file");
      }
    });

    if (times) {
      it("who comes late and leaves early is heard only in between", () => {
        const { sound, track } = files.only("遅刻");
        const [begin, end] = heardBetween(sound, tones.遅刻);
        const at = (time: number) => (time - files.manifest.started_at) / 1000;
        say(`joined at ${round(at(times.joined))} s, heard from ${round(begin)} s`);
        const last = at(lastSaid(tones.遅刻, times.left));
        say(`left at ${round(at(times.left))} s, last spoke at ${round(last)} s, heard until ${round(end)} s`);
        const offset = track.offset_samples / files.manifest.sample_rate;
        assert.ok(offset > at(times.joined) && offset < at(times.joined) + 2.5, `the manifest says ${offset} s`);
        assert.ok(begin > offset && begin < offset + 1, "no word is lost at the beginning");
        assert.ok(end > last - 0.3 && end < at(times.left) + 0.3, "nor at the end");
      });
    }

    it("the MP4 and the WAV files are apart by what the manifest says", () => {
      const { begins } = files.video();
      const web = present.filter((name) => name !== "机上").map((name) => tones[name]);
      const found = videoOffsets(videoSound, files.mixed, begins, web, 0, videoSound.end);
      assert.ok(found.length >= 5, `only ${found.length} places could be compared`);
      const single = found.map((place) => Math.round(place.ms));
      say(`begins at ${round(begins)} s, single places are off by ${single.join(" ")} ms`);
      assert.ok(single.every((ms) => Math.abs(ms) <= 40), "the sound is that of the audio files");
    });

    it("the MP4 can be decoded and shows the people", async () => {
      const { path, begins } = files.video();
      const { video, audio } = readTracks(path);
      const pictures = await watch(path);
      const zero = files.manifest.started_at + begins * 1000;
      say(`${round(video.seconds)} s with ${pictures.length} pictures, sound ${round(audio.seconds)} s`);
      assert.equal(pictures.length, video.samples.length);
      assert.ok(Math.abs(pictures.length / video.seconds - 30) < 0.5);
      assert.ok(Math.abs(video.seconds - audio.seconds) < 0.2);
      for (const person of [host, coHost, ...(times ? [late] : [])]) {
        const to = person === late ? (times!.left - zero) / 1000 - 0.5 : video.seconds;
        const result = shown(pictures, person.look.colour, zero, 1, to, await person.drawn());
        const { lateMs, lost, frozenMs, readable } = result;
        say(
          `${person.name} is in ${round(readable * 100)} % of them, ${round(lost * 100)} % of the camera's pictures are ` +
            `lost, still for at most ${round(frozenMs)} ms, ${round(lateMs)} ms late`,
        );
        assert.ok(result.readable > 0.9, `${person.name} is shown`);
        assert.ok(result.frozenMs < 500 && Math.abs(result.lateMs) < 500, "the video moves on, in time");
      }
      const later = pictures.filter(({ time }) => times && zero + time * 1000 > times.left + 3000);
      assert.equal(later.filter(({ clocks }) => "green" in clocks).length, 0, "who has left is no longer shown");
      const extra = new Set(pictures.flatMap(({ clocks }) => Object.keys(clocks) as Colour[]));
      assert.deepEqual([...extra].toSorted(), times ? ["blue", "green", "red"] : ["blue", "red"]);
    });
  });
}
