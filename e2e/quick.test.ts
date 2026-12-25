// The whole system in a few minutes: scripts/e2e.sh quick
import assert from "node:assert/strict";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import type { Cable } from "./lib/cable.ts";
import { round, say, talkIsRight, videoIsRight } from "./lib/finished.ts";
import {
  allAreTold,
  askServer,
  createMeeting,
  Files,
  gather,
  heardBetween,
  isRecording,
  loudest,
  notices,
  recordings,
  tones,
  type Links,
} from "./lib/meeting.ts";
import { DesktopPerson, desktopHertz, roleNames, WebPerson } from "./lib/people.ts";
import { chordHertz, type Colour } from "./lib/signal.ts";
import { stepMs } from "./lib/sound.ts";
import { sleep, Stack, until } from "./lib/stack.ts";

const stack = new Stack("quick", 17880);
after(() => stack.stop());

const roles = { 司会: roleNames.host, 相方: roleNames.co_host, 机上: roleNames.guest };
type Name = keyof typeof tones;
const names = Object.keys(tones) as Name[];

let links: Links;
let host: WebPerson;
let coHost: WebPerson;
let late: WebPerson;
let desktop: DesktopPerson;
let cable: Cable;

/** When things happened in a recording, in ms of the clock. */
type Times = { joined: number; videoAsked: number; videoTold: number; left: number };

describe("a meeting with the real clients", () => {
  before(async () => {
    ({ host, coHost, desktop, links, cable } = await gather(stack));
    late = await WebPerson.open(stack, "遅刻", { hertz: tones.遅刻, colour: "green" });
  }, { timeout: 180_000 });

  it("everybody hears everybody else", async () => {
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

  it("everybody sees the video of the others", async () => {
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

  it("everybody sees the right roles", async () => {
    for (const person of [host, coHost]) assert.deepEqual(await person.people(), roles);
    assert.deepEqual(await desktop.people(), roles);
  });

  it("the address bar does not show the link, which would make anybody the host", () => {
    for (const { page } of [host, coHost]) assert.equal(page.url(), `${stack.origin}/join`);
  });

  const first = {} as Times;

  it("the co-host records audio, and everybody is told, also who has not joined yet", async () => {
    await late.page.goto(links.guest);
    await until("the guest link to be ready", async () => (await late.warning()) === "現在、録画はしていません。");
    const outside = new DesktopPerson(stack, "廊下", links.guest, false);
    await until("the desktop client to know the link", async () => {
      const text = (await outside.text()).join(" ");
      return text.includes("通し確認") && text.includes("ゲスト");
    });
    assert.equal(await outside.shows("recording-warning"), false);
    await allAreTold([host, coHost, desktop], "");

    await coHost.record("音声のみ");
    await allAreTold([host, coHost, desktop], notices.audio);
    for (const person of [host, coHost, desktop]) assert.match(await person.seesOfRecording(), /録音中/, person.name);
    await until("a warning for who has not joined yet", async () =>
      (await late.warning()).startsWith("この会議は録画中です。"),
    );
    await until("the same warning in the desktop client", () => outside.shows("recording-warning"));
    await outside.quit();
    const elapsed = async () => Number((await host.recordingMark.getByRole("timer").innerText()).replace("0:", ""));
    const before = await elapsed();
    await sleep(3000);
    assert.ok((await elapsed()) >= before + 2, "the time runs");
    first.joined = Date.now();
    await late.enter();
    await allAreTold([late], notices.audio);
  });

  it("a guest has no recording button", async () => {
    // The driver of the desktop client can press what is there.
    await until("the desktop to have its other buttons", () => desktop.shows("mute"));
    for (const id of ["record", "recording", "record-stop", "record-video", "record-wait"]) {
      assert.equal(await desktop.shows(id), false, id);
    }
    const controls = await late.controls();
    for (const name of ["退出", "レイアウト"]) assert.ok(controls.includes(name), name);
    assert.deepEqual(controls.filter((name) => /録画|録音|停止/.test(name)), []);
    assert.deepEqual(await host.recordingChoices(), ["映像も録画する", "録画を停止"]);
  });

  it("the server refuses a guest who asks all the same", async () => {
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

  it("the co-host adds video and stops", async () => {
    first.videoAsked = Date.now();
    await coHost.record("映像も録画する");
    await allAreTold([host, coHost, late, desktop], notices.video);
    first.videoTold = Date.now();
    for (const person of [host, late, desktop]) assert.match(await person.seesOfRecording(), /録画中/, person.name);
    await sleep(9000);
    // Without a pause, so that the last moment can be heard.
    await late.perform("music");
    await sleep(1000);
    first.left = await late.leave();
    await sleep(8000);
    await coHost.stopRecording();
    await allAreTold([host, coHost, desktop], "");
    assert.equal((await recordings(stack, host)).length, 1);
  });

  filesAreRight("audio, then video, with somebody who comes late and leaves early", 0, first);

  it("the host records with video: talk, music without a pause, silence and talk", async () => {
    const everybody = [host, coHost];
    await host.record("映像あり");
    await allAreTold([...everybody, desktop], notices.video);
    await sleep(6000);
    await host.perform("music");
    await sleep(8000);
    await Promise.all([...everybody.map((person) => person.perform("silence")), desktop.press("mute")]);
    await sleep(6000);
    await Promise.all([...everybody.map((person) => person.perform("talk")), desktop.press("unmute")]);
    await sleep(6000);
    await host.stopRecording();
    await allAreTold([...everybody, desktop], "");
    assert.equal((await recordings(stack, host)).length, 2);
  });

  filesAreRight("talk, music and silence", 1);

  const times = { reloaded: 0, back: 0, cut: 0, mended: 0, closed: 0, desktopLeft: 0, hostLeft: 0 };

  it("the co-host reloads the page, and later loses the network for a while", async () => {
    const isThereOnce = async () => {
      const everybody = await host.peopleListed();
      return everybody.length === 3 && everybody.filter(({ name }) => name === "相方").length === 1;
    };
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    await sleep(3000);
    await coHost.perform("music");
    await sleep(1000);
    times.reloaded = Date.now();
    await coHost.page.reload();
    // The page brings the same person back by itself.
    await coHost.page.getByRole("button", { name: "退出" }).waitFor();
    times.back = Date.now();
    await allAreTold([coHost], notices.video);
    await until("everybody to be there once", isThereOnce);
    await sleep(6000);

    await coHost.perform("music");
    await sleep(1000);
    times.cut = Date.now();
    await cable.cut();
    await sleep(8000);
    await cable.mend();
    times.mended = Date.now();
    await until("the co-host to be seen again", async () => {
      const seen = await host.sees("相方");
      return seen && seen.ageMs < 1000;
    });
    say(`seen again ${round((Date.now() - times.mended) / 1000)} s after the network was back`);
    await until("the co-host to be told that all is well", async () => (await coHost.connection()) === "");
    await allAreTold([coHost], notices.video, 1);
    await until("everybody to be there once", isThereOnce);
    await coHost.perform("talk");
    await sleep(7000);
  });

  it("the recording ends by itself when everybody has left", async () => {
    // Each in a different way, and in the middle of a sound: the tab is closed, and the buttons are pressed.
    await Promise.all([host.perform("music"), coHost.perform("music")]);
    await sleep(1000);
    times.closed = Date.now();
    await coHost.closeTab();
    await until("the host to see that the co-host is gone", async () => !("相方" in (await host.people())), 5);
    times.desktopLeft = Date.now();
    await desktop.press("leave");
    await until("the host to be alone", async () => Object.keys(await host.people()).length === 1);
    await desktop.quit();
    assert.equal(await isRecording(stack, links.guest), true);
    times.hostLeft = await host.leave();
    await until("the recording to end", async () => !(await isRecording(stack, links.guest)), 60);
    say(`the recording was over ${round((Date.now() - times.hostLeft) / 1000)} s after the last person had left`);
  });

  it("nobody's last words are missing", async () => {
    const files = await filesOf(2);
    for (const [name, hertz, left] of [
      ["相方", chordHertz, times.closed],
      ["机上", desktopHertz, times.desktopLeft],
      ["司会", chordHertz, times.hostLeft],
    ] as const) {
      const [, end] = heardBetween(files.only(name).sound, hertz);
      endsWith(name, end - files.at(left));
    }
  });

  it("who was away has one file, and only the time away is missing", async () => {
    const files = await filesOf(2);
    for (const name of ["司会", "机上"]) assert.equal(files.of(name).length, 1);
    const { track, sound } = files.only("相方");
    const gaps = files.gaps(track);
    say(`reloaded at ${round(files.at(times.reloaded))} s, back at ${round(files.at(times.back))} s`);
    say(`cut off at ${round(files.at(times.cut))} s, connected at ${round(files.at(times.mended))} s`);
    say(`nothing from ${gaps.map(([from, to]) => `${from.toFixed(2)} to ${to.toFixed(2)}`).join(" s, and from ")} s`);
    // The last one goes from the closing of the tab to the end.
    assert.equal(gaps.length, 3, "one gap for each time away");
    const [reload, cut, end] = gaps as [[number, number], [number, number], [number, number]];
    for (const [[from, to], left, back] of [
      [reload, times.reloaded, times.back],
      [cut, times.cut, times.mended],
    ] as const) {
      // Without a network WebRTC goes on with the last sound for a moment.
      assert.ok(Math.abs(from - files.at(left)) < 0.6, `a gap begins at ${from} s`);
      assert.ok(to > files.at(left) && to < files.at(back) + 2.5, `a gap ends at ${to} s`);
    }
    assert.ok(Math.abs(end[1] - files.mixed.end) < 0.1);
    for (const [from, to] of [[0.5, files.at(times.reloaded)], [reload[1] + 1, files.at(times.cut)], [cut[1] + 1, files.at(times.closed)]] as const) {
      talkIsRight("相方", sound, files.manifest.started_at, coHost, from, to);
    }
    await videoIsRight(files, 0, [
      { person: host, to: files.at(times.hostLeft) },
      { person: coHost, to: files.at(times.reloaded) },
      { person: coHost, from: reload[1] + 2, to: files.at(times.cut) },
      { person: coHost, from: cut[1] + 2, to: files.at(times.closed) },
    ]);
  });

  it("the recordings are listed and play for somebody who comes back through the link", async () => {
    await host.join(links.host);
    const recorded = (await host.openRecordings()).locator("li:has(h3)");
    const withVideo = recorded.filter({ has: host.page.getByText("映像あり", { exact: true }) });
    await until("three recordings with video", async () => (await withVideo.count()) === 3);
    // The newest is on top.
    const second = recorded.nth(1);
    await second.getByRole("button", { name: "全員の音声（ミックス）を再生" }).click();
    await until("the mix to be heard", async () => (await host.hears([1000]))[1000]! > 0.05);
    await second.locator("audio").evaluate((audio: HTMLAudioElement) => audio.pause());

    await second.getByRole("button", { name: "映像（全員）を再生" }).click();
    const player = second.locator("video");
    const position = () => player.evaluate((video: HTMLVideoElement) => video.currentTime);
    await until("the video to play", async () => (await position()) > 1);
    assert.ok((await host.hears([1000]))[1000]! > 0.05, "the video has sound");
    const zero = (await filesOf(1)).manifest.videos[0]!.started_at;
    const length = await player.evaluate((video: HTMLVideoElement) => video.duration);
    for (const target of [length - 1, 3, length / 2]) {
      const { at, late, corners, text } = await host.still(player, target, zero);
      say(`at ${round(target)} s the player shows ${round(at)} s, ${JSON.stringify(late)} ms late, and reads: ${text.join(" ")}`);
      assert.deepEqual(Object.keys(late).toSorted(), ["blue", "red"]);
      assert.ok(Math.abs(at - target) < 0.1 && Object.values(late).every((ms) => Math.abs(ms) < 150), "the right picture");
      assert.equal(corners, 8, "both cameras are shown whole");
      // The desktop client has no camera.
      // Text recognition sometimes finds a comma beside a name.
      const missing = ["司会", "相方", "机上"].filter((name) => !text.some((line) => line.includes(name)));
      assert.deepEqual(missing, [], "names that are not shown");
      await player.evaluate((video: HTMLVideoElement) => video.play());
      await until("the video to go on", async () => (await position()) > Math.min(target + 0.5, length - 0.1));
    }
    assert.equal(await player.evaluate((video: HTMLVideoElement) => video.error), null);
  });

  it("the desktop client is told too when it comes in during a recording", async () => {
    await host.record("音声のみ");
    await allAreTold([host], notices.audio);
    const latecomer = new DesktopPerson(stack, "廊下", links.guest, true);
    await until("the desktop client to be in the room", () => latecomer.shows("leave"));
    await allAreTold([latecomer], notices.audio);
    await latecomer.quit();
    await host.stopRecording();
    await allAreTold([host], "");
  });
});

describe("who may see the recordings", () => {
  let stranger: WebPerson;
  /** Of a file, taken from the list of the host. */
  let address: string;

  /** What the server answers to somebody who asks for the list, and for the file as a player does. */
  const answers = async (person: WebPerson) => {
    const list = await askServer(stack, person, "GET", "recordings", undefined, host.joined!.room_id);
    const file = await person.page.request.get(address, { headers: { range: "bytes=0-99" } });
    return [list.status, file.status()];
  };
  const change = (person: WebPerson, access: string) =>
    askServer(stack, person, "PUT", "recording-access", { recording_access: access }, host.joined!.room_id);
  const choose = (name: string) => host.page.getByRole("radio", { name }).check();

  before(async () => {
    stranger = await WebPerson.open(stack, "他人", { hertz: 1200, colour: "yellow" });
    const others = await createMeeting(stranger, "他人", "別人");
    await coHost.newTab();
    await Promise.all([coHost.join(links.coHost), late.join(links.guest), stranger.join(others.host)]);
    await host.openRecordings();
    address = (await host.page.getByRole("link", { name: "全員の音声（ミックス）を保存" }).last().getAttribute("href"))!;
  });

  it("only the host and the co-hosts, unless the host says something else", async () => {
    assert.deepEqual([await answers(host), await answers(coHost)], [[200, 206], [200, 206]]);
    assert.deepEqual([await answers(late), await answers(stranger)], [[403, 403], [403, 401]]);
    assert.equal((await fetch(stack.api + address)).status, 401);
    assert.deepEqual([await coHost.mayOpenRecordings(), await late.mayOpenRecordings()], [true, false]);
    // The host of another meeting finds the list of that one, which has nothing in it.
    const list = await stranger.openRecordings();
    await list.getByText("録画はまだありません").waitFor();
    assert.equal(await list.locator("h3").count(), 0);
  });

  it("only the host can change that", async () => {
    for (const person of [coHost, late, stranger]) assert.equal((await change(person, "everyone")).status, 403);
    // The choice is below the list.
    for (const [person, choices] of [[host, 2], [coHost, 0]] as const) {
      await person.openRecordings();
      await person.page.getByText("録画を見たり保存したりできる人").waitFor();
      assert.equal(await person.page.getByRole("radio").count(), choices, person.name);
    }
    assert.deepEqual(await answers(late), [403, 403]);
  });

  it("a change takes effect at once for a guest in the call, in both directions", async () => {
    for (const time of ["the first time", "the second time"]) {
      await choose("参加者全員");
      await until("the guest to have the button", () => late.mayOpenRecordings(), 2);
      assert.deepEqual([await answers(late), await answers(stranger)], [[200, 206], [403, 401]]);
      assert.equal(await coHost.mayOpenRecordings(), true);
      const list = await late.openRecordings();
      await list.getByRole("button", { name: "映像（全員）を再生" }).first().click();
      const player = list.locator("video");
      await until("the video to play", () => player.evaluate((video: HTMLVideoElement) => video.currentTime > 0.5));

      await choose("ホストと共同ホストのみ");
      await until("the guest to have nothing left", async () =>
        (await list.count()) + (await player.count()) === 0 && !(await late.mayOpenRecordings()), 2);
      assert.deepEqual([await answers(late), await answers(coHost)], [[403, 403], [200, 206]], time);
    }
    // The very next request after the answer.
    for (const [access, wanted] of [["everyone", [200, 206]], ["hosts", [403, 403]]] as const) {
      assert.equal((await change(host, access)).status, 200);
      assert.deepEqual(await answers(late), wanted);
    }
  });
});

describe("somebody uses it for the first time", () => {
  let hana: WebPerson;
  let taro: WebPerson;
  let link: string;
  const looks = { 花子: { hertz: 700, colour: "red" }, 太郎: { hertz: 1100, colour: "blue" } } as const;

  before(async () => {
    // Left open, the clients of the meetings before keep this Mac so busy that new cameras stop for up to a second.
    await Promise.all([host, coHost, late].map(({ page }) => page.context().close()));
    await desktop.quit();
    [hana, taro] = await Promise.all([
      WebPerson.open(stack, "花子", looks.花子),
      WebPerson.open(stack, "太郎", looks.太郎),
    ]);
  });

  it("creates a meeting in which everybody may have the recordings, and sends the link", async () => {
    const { page } = hana;
    // Not the clipboard of whoever is using this Mac.
    await page.addInitScript(() => {
      navigator.clipboard.writeText = async (text) => void Object.assign(window, { copied: text });
    });
    await page.goto("/");
    await page.getByLabel("ミーティング名").fill("初回");
    await page.getByLabel("ホストの名前").fill("花子");
    await page.getByRole("radio", { name: "参加者全員" }).check();
    await hana.press("作成してリンクを発行");
    await hana.press("ゲストのリンクをコピー");
    await page.getByText("コピーしました").waitFor();
    link = await page.evaluate(() => (window as unknown as { copied: string }).copied);
    await hana.newTab(() => page.getByRole("link", { name: "ホストとして参加（新しいタブ）" }).click());
    await hana.enter();
    await taro.join(link);
  });

  it("talks, records and leaves", async () => {
    for (const [person, other] of [[hana, taro], [taro, hana]] as const) {
      await until(`${person.name} to hear ${other.name}`, async () => (await person.hears([other.hertz]))[other.hertz]! > 0.05);
      await until(`${person.name} to see ${other.name}`, () => person.sees(other.name));
    }
    await hana.record("映像あり");
    await allAreTold([hana, taro], notices.video);
    await sleep(10_000);
    await hana.stopRecording();
    await allAreTold([hana, taro], "");
    await Promise.all([hana.leave(), taro.leave()]);
    await recordings(stack, hana);
  });

  it("comes back the next day through the link and listens", async () => {
    for (const { page } of [hana, taro]) await page.context().close();
    await stack.nextDay();
    const back = await WebPerson.open(stack, "太郎", looks.太郎);
    await back.page.goto(link);
    await until("the link to work", async () => (await back.warning()) === "現在、録画はしていません。");
    await back.enter();
    const list = await back.openRecordings();
    await list.locator("h3").waitFor();
    assert.match(await list.locator("h3").innerText(), /・ 1\d秒$/);
    await list.getByText("映像あり", { exact: true }).waitFor();
    for (const [label, element] of [["全員の音声（ミックス）", "audio"], ["映像（全員）", "video"]] as const) {
      await list.getByRole("button", { name: `${label}を再生` }).click();
      const player = list.locator(element);
      await until(`${label} to be heard`, async () => {
        const heard = await back.hears([hana.hertz, taro.hertz]);
        return heard[hana.hertz]! > 0.05 && heard[taro.hertz]! > 0.05;
      });
      await player.evaluate((media: HTMLMediaElement) => media.pause());
    }
    const files = await filesOf(0, back);
    for (const person of [hana, taro]) {
      talkIsRight(person.name, files.only(person.name).sound, files.manifest.started_at, person, 0.5, files.mixed.end - 0.5);
    }
    await videoIsRight(files, 0, [{ person: hana }, { person: taro }]);
  });
});

async function filesOf(n: number, person = host): Promise<Files> {
  const recording = (await recordings(stack, person))[n];
  assert.ok(recording, `recording ${n + 1} is listed`);
  assert.deepEqual([recording.video, recording.interrupted], ["complete", false]);
  return new Files(join(stack.recordings, recording.id));
}

/** `after` is how long after somebody left they were last heard, in seconds. */
function endsWith(name: string, after: number) {
  say(`${name} is heard until ${Math.round(after * 1000)} ms after leaving`);
  // Normal is from -30 to 20 ms.
  assert.ok(after > -0.08 && after < 0.3, `the last words of ${name}`);
}

function filesAreRight(title: string, n: number, times?: Times) {
  describe(title, () => {
    let files: Files;
    const present = names.filter((name) => times || name !== "遅刻");
    before(async () => {
      files = await filesOf(n);
    });

    /** The seconds of the audio files in which somebody was there for certain. */
    const during = (name: Name): [number, number] =>
      name === "遅刻" ? [files.at(times!.joined) + 2.5, files.at(times!.left)] : [0.5, files.mixed.end - 0.5];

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
      for (const person of [host, coHost, ...(times ? [late] : [])]) {
        const [from, to] = during(person.name as Name);
        const { sound } = files.only(person.name);
        assert.equal(sound.samples.length, files.mixed.samples.length);
        talkIsRight(person.name, sound, files.manifest.started_at, person, from, to);
        talkIsRight(`${person.name} in the mix`, files.mixed, files.manifest.started_at, person, from, to);
      }
    });

    if (times) {
      it("a sound without a pause has none in the files either", () => {
        const [from, to] = during("机上");
        for (const file of [files.only("机上").sound, files.mixed]) {
          const holes = [...file.loudness(desktopHertz, from, to)].flatMap((value, step) =>
            value < 0.15 ? [round(from * 1000 + step * stepMs)] : [],
          );
          assert.deepEqual(holes, [], "the desktop's tone is gone at these ms");
        }
      });

      it("who comes late and leaves early is heard only in between", () => {
        const { sound, track } = files.only("遅刻");
        const begins = track.offset_samples / files.manifest.sample_rate;
        // WebRTC fades in, which can hide a word that is nearly over.
        const word = late.said.find(({ to }) => files.at(to) > begins + 0.1)!;
        const [begin] = heardBetween(sound, tones.遅刻);
        say(`joined at ${round(files.at(times.joined))} s, the file begins at ${begins} s, the first word at ${begin} s`);
        assert.ok(begins > files.at(times.joined) && begins < files.at(times.joined) + 2.5);
        assert.ok(begin < Math.max(begins, files.at(word.from)) + 0.15, "no word is lost at the beginning");
        const [, end] = heardBetween(sound, chordHertz);
        endsWith("遅刻", end - files.at(times.left));
      });
    }

    it("the MP4 is right from the first second to the last", async () => {
      const pictures = await videoIsRight(files, 0, [
        { person: host },
        { person: coHost },
        ...(times ? [{ person: late, to: files.at(times.left) }] : []),
      ]);
      const { begins } = files.video();
      if (times) {
        const [asked, told] = [times.videoAsked, times.videoTold].map((time) => round(files.at(time) - begins));
        say(`the video was asked for at ${asked} s of itself, and everybody was told that it runs at ${told} s`);
      }
      const later = pictures.filter(({ time }) => times && begins + time > files.at(times.left) + 5);
      assert.equal(later.filter(({ clocks }) => "green" in clocks).length, 0, "who has left is no longer shown");
      const colours = new Set(pictures.flatMap(({ clocks }) => Object.keys(clocks) as Colour[]));
      assert.deepEqual([...colours].toSorted(), times ? ["blue", "green", "red"] : ["blue", "red"]);
    });
  });
}
