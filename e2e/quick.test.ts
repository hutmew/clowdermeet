// The whole system in a few minutes: scripts/e2e.sh quick
import assert from "node:assert/strict";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import type {
  EntryRequestList,
  MeetingList,
  RecordedVideo,
  RecordingSummary,
  Transcript,
} from "../apps/web/src/generated/protocol.ts";
import type { Cable } from "./lib/cable.ts";
import { round, say, talkIsRight, videoIsRight } from "./lib/finished.ts";
import {
  allAreTold,
  allSee,
  askServer,
  createMeeting,
  Files,
  gather,
  heardBetween,
  inviteOf,
  isRecording,
  logins,
  loudest,
  notices,
  recordings,
  tones,
} from "./lib/meeting.ts";
import { DesktopPerson, desktopHertz, newLogin, WebPerson } from "./lib/people.ts";
import { roleNames, showsName } from "./lib/reading.ts";
import { chordHertz, type Colour } from "./lib/signal.ts";
import { stepMs, type Sound } from "./lib/sound.ts";
import { sleep, Stack, until } from "./lib/stack.ts";
import { hasWords, isMade, linesIn, linesShown, makeTranscript, talkOf, toldOf, transcriptOf } from "./lib/transcript.ts";

const stack = new Stack("quick", 17880);
after(() => stack.stop());

const roles = { 司会: roleNames.host, 相方: roleNames.co_host, 机上: roleNames.guest };
type Name = keyof typeof tones;
const names = Object.keys(tones) as Name[];

/** The same for everybody. */
let link: string;
/** With this one somebody who is invited registers. */
let invitation: string;
let host: WebPerson;
let coHost: WebPerson;
let late: WebPerson;
/** Is on the list of the meeting, and comes later. */
let invited: WebPerson;
/** Has an account, and nothing to do with the meeting. */
let stranger: WebPerson;
let desktop: DesktopPerson;
let cable: Cable;

/** All that has gone to the services for transcripts when the only one was made. */
let allSent: string[];
/** When the desktop was muted in the second recording, in ms of the clock. */
const hushed = { from: 0, to: 0 };

/** When things happened in a recording, in ms of the clock. */
type Times = { joined: number; videoAsked: number; videoTold: number; left: number };

describe("a meeting with the real clients", () => {
  before(async () => {
    ({ host, coHost, desktop, link, cable, invitation } = await gather(stack));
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
    for (const [person, other, colour] of [
      [host, "相方", "blue"],
      [host, "机上", "yellow"],
      [coHost, "司会", "red"],
      [coHost, "机上", "yellow"],
      [desktop, "司会", "red"],
      [desktop, "相方", "blue"],
    ] as const) {
      const first = await until(`${person.name} to see ${other}`, () => person.sees(other));
      await sleep(1000);
      const second = await until(`${person.name} to go on seeing ${other}`, () => person.sees(other));
      assert.deepEqual([first.colour, second.colour], [colour, colour]);
      say(`${person.name} sees ${other} ${second.ageMs} ms late`);
      assert.ok(second.ageMs < 1000, "the video moves on");
    }
    // Decoded pictures of each video in 5 s.
    const mark = desktop.mark();
    const reports = await until("the desktop to report on both videos", () => {
      const lines = desktop.lines(/ pictures/, mark);
      return new Set(lines.map((line) => /track=(\S+)/.exec(line)?.[1])).size === 2 && lines;
    });
    for (const line of reports) assert.ok(Number(/decoded: (\d+)/.exec(line)?.[1]) > 50, line);
  });

  it("everybody sees the right roles, though all have come through the same link", async () => {
    for (const person of [host, coHost, desktop]) assert.deepEqual(await person.people(), roles);
    assert.deepEqual(await desktop.peopleShown(), roles);
  });

  it("the address bar does not show the link, with which strangers could come in or ask to", () => {
    for (const { page } of [host, coHost]) assert.equal(page.url(), `${stack.origin}/join`);
  });

  it("the host opens the meeting to everybody with the link, and who is at the door sees it at once", async () => {
    await late.page.goto(link);
    const words = late.page.locator("form.fields");
    await words.getByRole("button", { name: "参加をリクエスト" }).waitFor();
    assert.match(await words.innerText(), /参加にはホストの許可が必要です。/);
    assert.doesNotMatch(await words.innerText(), /録画/, "a stranger is not told about recordings");
    await host.chooseGuestEntry("許可");
    await until("the page to offer to join", async () => (await late.warning()) === "現在、録画はしていません。");
  });

  const first = {} as Times;

  it("the co-host records audio, and everybody is told, also who has not joined yet", async () => {
    const outside = new DesktopPerson(stack, "廊下", { link });
    await until("the desktop client to know the link", async () => {
      const text = (await outside.text()).join(" ");
      return text.includes("通し確認") && text.includes("ゲスト");
    });
    assert.equal(await outside.shows("recording-warning"), false);
    await allAreTold([host, coHost, desktop], "");

    await coHost.record("音声のみ");
    await allAreTold([host, coHost, desktop], notices.audio);
    for (const person of [host, coHost, desktop]) {
      await until(`${person.name} to see it`, async () => /録音中/.test(await person.seesOfRecording()));
      await until(`${person.name} to be told who gets it`, async () => (await person.noticeOfTexts()) === toldOf("ElevenLabs"));
    }
    const warning = `この会議は録画中です。参加すると、あなたの音声と映像も記録されます。${toldOf("ElevenLabs")}`;
    await until("a warning for who has not joined yet", async () => (await late.warning()) === warning);
    await outside.waitForWords("recording-warning", warning);
    await outside.quit();
    const elapsed = async () => Number((await host.recordingMark.getByRole("timer").innerText()).replace("0:", ""));
    const before = await elapsed();
    await sleep(3000);
    assert.ok((await elapsed()) >= before + 2, "the time runs");
    first.joined = Date.now();
    await late.enter();
    await allAreTold([late], notices.audio);
    // Once more in the call, because nobody has to read the page before it to come in.
    await until("the latecomer to be told who gets it", async () => (await late.noticeOfTexts()) === toldOf("ElevenLabs"));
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

  it("the server refuses a guest who asks all the same, and whoever has nothing but the link", async () => {
    for (const [method, body] of [["PUT", { mode: "video" }], ["PUT", { mode: "audio" }], ["DELETE"]] as const) {
      const answer = await askServer(late, method, "recording", body);
      assert.equal(answer.status(), 403, method);
      assert.equal((await answer.json()).code, "forbidden");
    }
    const address = `${stack.api}/api/rooms/${late.joined!.room_id}/recording`;
    for (const authorization of ["", `Bearer ${inviteOf(link)}`]) {
      assert.equal((await fetch(address, { method: "DELETE", headers: { authorization } })).status, 401);
    }
    await sleep(1000);
    await allAreTold([host, coHost, late, desktop], notices.audio, 1);
  });

  it("the co-host adds video and stops", async () => {
    first.videoAsked = Date.now();
    await coHost.record("映像も録画する");
    await allAreTold([host, coHost, late, desktop], notices.video);
    first.videoTold = Date.now();
    for (const person of [host, late, desktop]) {
      await until(`${person.name} to see it`, async () => /録画中/.test(await person.seesOfRecording()));
    }
    await sleep(9000);
    // Without a pause, so that the last moment can be heard.
    await late.perform("music");
    await sleep(1000);
    first.left = await late.leave();
    await sleep(8000);
    await coHost.stopRecording();
    await allAreTold([host, coHost, desktop], "");
    assert.equal((await recordings(host)).length, 1);
  });

  filesAreRight("audio, then video, with somebody who comes late and leaves early", 0, first);

  it("the host records with video: talk, music without a pause, silence and talk", async () => {
    const everybody = [host, coHost];
    await host.record("映像あり");
    await allAreTold([...everybody, desktop], notices.video);
    await sleep(6000);
    await host.perform("music");
    await sleep(8000);
    const [muted] = await Promise.all([desktop.press("mute"), ...everybody.map((person) => person.perform("silence"))]);
    await sleep(6000);
    const [unmuted] = await Promise.all([desktop.press("unmute"), ...everybody.map((person) => person.perform("talk"))]);
    Object.assign(hushed, { from: muted, to: unmuted });
    await sleep(6000);
    await host.stopRecording();
    await allAreTold([...everybody, desktop], "");
    assert.equal((await recordings(host)).length, 2);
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
    await coHost.isInside();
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
    assert.equal(await isRecording(host, link), true);
    times.hostLeft = await host.leave();
    await until("the recording to end", async () => !(await isRecording(host, link)), 60);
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
      { person: desktop, to: files.at(times.desktopLeft) },
    ]);
  });

  it("the recordings are listed and play for the host, who comes back through the link", async () => {
    await host.join(link);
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
      const { at, late, corners, read } = await host.still(player, target, zero);
      const text = read.words.map(({ text }) => text).join(" ");
      say(`at ${round(target)} s the player shows ${round(at)} s, ${JSON.stringify(late)} ms late, and reads: ${text}`);
      assert.deepEqual(Object.keys(late).toSorted(), ["blue", "red", "yellow"]);
      assert.ok(Math.abs(at - target) < 0.1 && Object.values(late).every((ms) => Math.abs(ms) < 150), "the right picture");
      assert.equal(corners, 12, "all three cameras are shown whole");
      const before = async function* () {
        for (const earlier of [0.5, 1, 1.5]) yield (await host.still(player, target - earlier, zero)).read;
      };
      for (const name of ["司会", "相方", "机上"]) {
        assert.ok(await showsName(name, read, before), `${name} is not shown at ${round(target)} s: ${text}`);
      }
      await player.evaluate((video: HTMLVideoElement) => video.play());
      await until("the video to go on", async () => (await position()) > Math.min(target + 0.5, length - 0.1));
    }
    assert.equal(await player.evaluate((video: HTMLVideoElement) => video.error), null);
  });

  it("the desktop client is told too when it comes in during a recording", async () => {
    await host.record("音声のみ");
    await allAreTold([host], notices.audio);
    const latecomer = new DesktopPerson(stack, "廊下", { link, join: true });
    await until("the desktop client to be in the room", () => latecomer.shows("leave"));
    await allAreTold([latecomer], notices.audio);
    await latecomer.quit();
    await host.stopRecording();
    await allAreTold([host], "");
  });
});

describe("who may see the recordings", () => {
  /** Of a file, taken from the list of the host. */
  let address: string;

  /** What the server answers to somebody who asks for the list, and for the file as a player does. */
  const answers = async (person: WebPerson) => {
    const list = await askServer(person, "GET", "recordings", undefined, host.joined!.room_id);
    const file = await person.page.request.get(address, { headers: { range: "bytes=0-99" } });
    return [list.status(), file.status()];
  };
  const change = async (person: WebPerson, access: string) =>
    (await askServer(person, "PUT", "recording-access", { recording_access: access }, host.joined!.room_id)).status();
  const choose = (name: string) => host.page.getByRole("radio", { name }).check();

  before(async () => {
    stranger = await WebPerson.open(stack, "他人", { hertz: 1200, colour: "yellow" });
    // An administrator, which is worth nothing in the meetings of others.
    const login = newLogin("stranger");
    await stranger.setPassword(await stack.command("admin-link", login.email), login);
    const others = await createMeeting(stranger, { title: "別の集まり" });
    await coHost.newTab();
    await Promise.all([coHost.join(link), late.join(link), stranger.join(others)]);
    await host.openRecordings();
    address = (await host.page.getByRole("link", { name: "全員の音声（ミックス）を保存" }).last().getAttribute("href"))!;
  });

  it("only the host and the co-hosts, unless the host says something else", async () => {
    assert.deepEqual([await answers(host), await answers(coHost)], [[200, 206], [200, 206]]);
    assert.deepEqual([await answers(late), await answers(stranger)], [[403, 403], [403, 403]]);
    assert.equal((await fetch(stack.api + address)).status, 401);
    assert.deepEqual([await coHost.mayOpenRecordings(), await late.mayOpenRecordings()], [true, false]);
    // The host of another meeting finds the list of that one, which has nothing in it.
    const list = await stranger.openRecordings();
    await list.getByText("録画はまだありません").waitFor();
    assert.equal(await list.locator("h3").count(), 0);
  });

  it("only the host can change that", async () => {
    for (const person of [coHost, stranger]) assert.equal(await change(person, "everyone"), 403);
    assert.equal(await change(late, "everyone"), 401, "for this it takes a login");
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
      assert.deepEqual([await answers(late), await answers(stranger)], [[200, 206], [403, 403]]);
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
      assert.equal(await change(host, access), 200);
      assert.deepEqual(await answers(late), wanted);
    }
  });
});

describe("who comes in, and who may do what, during a recording", () => {
  const { host: isHost, co_host: isCoHost, invited: isInvited, guest: isGuest } = roleNames;
  const times = { removed: 0, back: 0, invitedIn: 0, reloaded: 0 };

  before(async () => {
    await stranger.leave();
    desktop = new DesktopPerson(stack, "机上", { link, join: true });
    await desktop.waitFor("leave");
    await desktop.showCamera();
    await host.record("音声のみ");
    await allAreTold([host, coHost, late, desktop], notices.audio);
    await sleep(4000);
  });

  it("the co-host takes the desktop out: it stays outside, and has to ask to come back", async () => {
    // The question also offers that guests have to ask from now on, and that is ticked.
    times.removed = await coHost.takeOut("机上");
    await until("the desktop to be told", () => desktop.shows("ended-page"), 5);
    assert.equal(await desktop.label("title"), "会議から退出させられました");
    assert.match((await desktop.label("page-text"))!, /^ホストか共同ホストの操作によるか/);
    await until("the others to see it", async () => !("机上" in (await host.people())), 5);
    await sleep(3000);
    assert.equal(await desktop.shows("ended-page"), true, "it does not come back by itself");
    await desktop.press("join-again");
    await until("the desktop to know that it has to ask", () => desktop.shows("ask"));
    assert.deepEqual([await desktop.shows("leave"), await desktop.shows("join")], [false, false]);

    await desktop.press("ask");
    await coHost.letIn("机上");
    // Whoever has asked did not know that it is recorded.
    await until("the desktop to be warned", () => desktop.shows("recording-warning"));
    assert.equal("机上" in (await host.people()), false);
    await desktop.press("join");
    await until("the desktop client to be in the room", () => desktop.shows("leave"));
    times.back = Date.now();
    await allAreTold([desktop], notices.audio);
  });

  it("the desktop logs in through the browser during the call, and gets the role and its buttons", async () => {
    await allSee({ 司会: isHost, 相方: isCoHost, 机上: isGuest, 遅刻: isGuest }, [host, desktop]);
    assert.equal(await desktop.shows("recording"), false);
    // The co-host is there twice from now on.
    await desktop.logIn(coHost);
    await until("the buttons to appear", () => desktop.shows("recording"));
    assert.equal(await desktop.label("own-role"), isCoHost);
    await allSee({ 司会: isHost, 相方: isCoHost, 机上: isCoHost, 遅刻: isGuest }, [host, coHost, late, desktop]);
  });

  it("the host takes the mark from the co-host, whose stop is refused, and the recording goes on", async () => {
    await host.markAsCoHost("相方", false);
    await allSee({ 司会: isHost, 相方: isInvited, 机上: isInvited, 遅刻: isGuest }, [host, coHost, late, desktop]);
    assert.equal(await desktop.shows("recording"), false);
    const gone = /録画|録音|停止|ミーティングの設定|招待リンク|退出させる/;
    assert.deepEqual((await coHost.controls()).filter((name) => gone.test(name)), []);
    const answer = await askServer(coHost, "DELETE");
    assert.deepEqual([answer.status(), (await answer.json()).code], [403, "forbidden"]);
    await sleep(1000);
    await allAreTold([host, coHost, late, desktop], notices.audio, 1);
    await host.markAsCoHost("相方", true);
    await until("the buttons to come back", () => desktop.shows("recording"));
  });

  it("the host shuts the door: strangers stay outside, and whoever is in or invited is not disturbed", async () => {
    await host.chooseGuestEntry("拒否");
    await stranger.page.goto(link);
    await stranger.page.getByRole("heading", { name: "招待された人だけが参加できます" }).waitFor();
    for (const [path, more] of [["join", { request: null }], ["requests", {}]] as const) {
      const data = { display_name: "他人", ...more };
      const answer = await stranger.page.request.post(`/api/invites/${inviteOf(link)}/${path}`, { data });
      assert.deepEqual([answer.status(), (await answer.json()).code], [403, "entry_closed"], path);
    }

    invited = await WebPerson.open(stack, "招待", { hertz: 1200, colour: "yellow" });
    await invited.register(invitation, logins.招待);
    await invited.page.getByRole("link", { name: "通し確認に参加する" }).click();
    await invited.enter();
    times.invitedIn = Date.now();

    times.reloaded = Date.now();
    await late.page.reload();
    await late.isInside();
    await allSee({ 司会: isHost, 相方: isCoHost, 机上: isCoHost, 遅刻: isGuest, 招待: isInvited }, [host, late, desktop]);
    assert.equal((await host.peopleListed()).length, 5);
    const others = [tones.相方, desktopHertz, tones.遅刻, invited.hertz];
    await until("the host to hear all of them", async () => {
      const loudness = await host.hears(others);
      return others.every((hertz) => loudness[hertz]! > 0.05);
    });
    await allAreTold([host, coHost, late, desktop, invited], notices.audio, 1);
    await sleep(6000);
    await host.stopRecording();
    await allAreTold([host, coHost, late, desktop, invited], "");
  });

  it("the files have everybody for as long as they were there, and nothing else is missing", async () => {
    const files = await filesOf(4, "none");
    const zero = files.manifest.started_at;
    const end = files.mixed.end - 0.5;
    assert.equal(files.manifest.participants.length, 6);
    for (const person of [host, coHost]) {
      const { track, sound } = files.only(person.name);
      assert.deepEqual(files.gaps(track), [], person.name);
      talkIsRight(person.name, sound, zero, person, 0.5, end);
    }

    // Whoever was taken out comes back as somebody new.
    const [first, second, ...more] = files.of("机上").toSorted((a, b) => a.track.offset_samples - b.track.offset_samples);
    assert.ok(first && second && more.length === 0, "two files of the desktop");
    const [removed, back] = [files.at(times.removed), files.at(times.back)];
    const [, silent] = heardBetween(first.sound, desktopHertz);
    say(`the desktop was taken out at ${round(removed)} s and is heard until ${round(silent)} s`);
    assert.ok(silent >= removed && silent < removed + 1, "heard until then, and not after it");
    isSteady("before that", first.sound, 0.5, removed);
    const begins = second.track.offset_samples / files.manifest.sample_rate;
    say(`it was back at ${round(back)} s, and its second file begins at ${round(begins)} s`);
    assert.ok(begins > removed + 3 && begins < back + 2.5);
    // It has logged in since then, and its role has changed three times.
    isSteady("after coming back", second.sound, back + 2.5, end);

    const { track, sound } = files.only("遅刻");
    const [gap, ...others] = files.gaps(track);
    assert.ok(gap && others.length === 0, `one gap: ${JSON.stringify(files.gaps(track))}`);
    assert.ok(Math.abs(gap[0] - files.at(times.reloaded)) < 0.6, "the reload");
    talkIsRight("遅刻", sound, zero, late, 0.5, files.at(times.reloaded));
    talkIsRight("遅刻", sound, zero, late, gap[1] + 1, end);
    talkIsRight("招待", files.only("招待").sound, zero, invited, files.at(times.invitedIn) + 2.5, end);
  });

  it("the co-host forgets the password: the desktop is logged out, and a guest until it logs in again", async () => {
    const others = { 司会: isHost, 相方: isCoHost, 遅刻: isGuest, 招待: isInvited };
    await allSee({ ...others, 机上: isCoHost }, [host, coHost, desktop]);
    Object.assign(logins.相方, { password: newLogin("co-host").password });
    await coHost.resetPassword(logins.相方);
    // The browser has the new login, and its call goes on with that.
    await allSee({ ...others, 机上: isGuest }, [host, coHost, desktop]);
    assert.equal(await desktop.shows("recording"), false);
    await desktop.logIn(coHost);
    await allSee({ ...others, 机上: isCoHost }, [host, coHost, desktop]);
  });
});

describe("what was said in a recording, after the call", () => {
  const { services } = stack;
  let files: Files;
  let recording: RecordingSummary;
  let transcript: Transcript;
  /** Of the second recording, on the page after the call. The newest is on top. */
  const rowOf = ({ page }: WebPerson) =>
    page.getByRole("region", { name: "録画一覧" }).locator("li:has(h3)").nth(-2);

  before(async () => {
    await invited.page.context().close();
    await Promise.all([host, coHost, late].map((person) => person.leave()));
    await desktop.press("leave");
    // The page after the call.
    await desktop.press("home");
    files = await filesOf(1);
    recording = (await recordings(host))[1]!;
  });

  it("nothing has gone to a service so far, and the host has a transcript and a summary made", async () => {
    assert.deepEqual(services.asked, []);
    await makeTranscript(rowOf(host), ["ElevenLabs", "Anthropic"], "通し稽古");
    await isMade(rowOf(host));
    assert.deepEqual(services.complaints, []);
    await until("the speech service to have nothing left", () => services.kept.size === 0);
  });

  it("the services get the sound of everybody without the silence, and the names and terms", () => {
    const sent = services.of("transcript");
    assert.equal(sent.length, 3, "one request for each person");
    for (const { audioMs, terms } of sent) {
      say(`${audioMs! / 1000} s of ${files.mixed.end} s went to the speech service`);
      assert.ok(audioMs! / 1000 < files.mixed.end - 4, "six seconds were silent");
      assert.deepEqual(terms!.toSorted(), ["司会", "相方", "机上", "通し確認", "通し稽古"].toSorted());
    }
    assert.equal(services.of("summary").length, 1);
    assert.deepEqual(new Set(services.asked.map(({ service }) => service)), new Set(["elevenlabs", "anthropic"]));
    allSent = services.sent;
  });

  it("every word stands below the name of whoever has said it, at its time, also where all talk at once", async () => {
    transcript = await transcriptOf(host, recording);
    for (const person of [host, coHost]) hasWords(transcript, talkOf(person, files));
    const [from, to] = [files.at(hushed.from), files.at(hushed.to)];
    // It never pauses by itself.
    hasWords(transcript, { name: "机上", hertz: desktopHertz, stretches: [[0, from], [to, files.mixed.end]], within: 0.5 });
  });

  it("both pages for the services name them, and leave nobody anything to change", async () => {
    const page = await host.page.context().newPage();
    for (const [path, why] of [
      ["/server", "サーバーの .env で設定されているため、ここでは変更できません。"],
      ["/settings", "このサーバー全体で設定されているため、変更できません。"],
    ] as const) {
      await page.goto(path);
      for (const [kind, service] of [["音声を文章にするサービス", "ElevenLabs"], ["要約を作るサービス", "Anthropic"]] as const) {
        const part = page.getByRole("group", { name: kind, exact: true });
        const text = await part.innerText();
        assert.ok(text.includes(service) && text.includes(why), text);
        assert.equal(await part.getByRole("button").count(), 0);
      }
    }
    await page.close();
  });

  it("the host reads it, with the summary above it", async () => {
    await rowOf(host).getByRole("button", { name: "発言録を開く" }).click();
    const { page } = host;
    await page.getByRole("heading", { name: "発言録", exact: true }).waitFor();
    await page.locator("[data-line]").first().waitFor();
    assert.deepEqual(await linesShown(page), linesIn(transcript));
    const summary = page.locator(".summary");
    const text = await summary.innerText();
    assert.ok(text.includes(`3人が${transcript.lines.length}行を話しました。`), text);
    for (const name of ["司会", "相方", "机上"]) assert.ok(text.includes(`${name}の話`), text);
    assert.deepEqual(
      services.of("summary")[0]!.lines,
      linesIn(transcript).map(({ name, text }) => ({ name, text })),
    );
  });

  it("a guest reads it as soon as the host lets them, and not before", async () => {
    const room = host.joined!.room_id;
    const answers = async () => {
      const text = await late.page.request.get(`/api/recordings/${recording.id}/transcript.txt?utc_offset=540`);
      const lines = await askServer(late, "GET", `recordings/${recording.id}/transcript`, undefined, room);
      return [lines.status(), text.status()];
    };
    assert.deepEqual(await answers(), [403, 403]);
    assert.equal(await late.page.getByRole("region", { name: "録画一覧" }).count(), 0);
    const settings = await host.page.context().newPage();
    await settings.goto(`/meetings/${room}`);
    await settings.getByRole("radio", { name: "参加者全員" }).check();
    await rowOf(late).waitFor({ timeout: 30_000 });
    assert.deepEqual(await answers(), [200, 200]);
    // Reading is all that they can do with it.
    assert.equal(await late.page.getByRole("button", { name: "発言録を作る" }).count(), 0);
    await rowOf(late).getByRole("button", { name: "発言録を開く" }).click();
    await late.page.locator("[data-line]").first().waitFor();
    assert.deepEqual(await linesShown(late.page), linesIn(transcript));
    assert.equal(await late.page.getByRole("button", { name: "この発言を直す" }).count(), 0);
    await settings.close();
  });
});

describe("a meeting that somebody makes in the app", () => {
  let ownLink: string;
  let ownRoom: string;

  it("the app shows the dashboard, makes the meeting and copies its link", async () => {
    // They have logged in during the call.
    await until("the dashboard", () => desktop.shows("home-page"));
    await desktop.press("new-meeting");
    await until("the page for creating", () => desktop.shows("meeting-title"));
    await desktop.type("アプリから");
    await desktop.press("create");
    await until("the page of the meeting", () => desktop.shows("meeting-page"));
    ownLink = await desktop.copy("copy-link");
    // The browser of the same person has it in the list too.
    const list = (await (await coHost.page.request.get("/api/rooms")).json()) as MeetingList;
    const [newest] = list.meetings;
    assert.deepEqual([newest!.title, newest!.url, newest!.role], ["アプリから", ownLink, "host"]);
    ownRoom = newest!.room_id;
    await desktop.press(`join-${ownRoom}`);
    await desktop.press("join");
    await until("the desktop client to be in the room", () => desktop.shows("leave"));
    assert.equal(await desktop.label("own-role"), roleNames.host);
  });

  it("a guest in the browser asks, and the app lets them in", async () => {
    await late.ask(ownLink);
    await until("the app to say so", () => desktop.shows("requests-notice"));
    const answer = await askServer(coHost, "GET", "requests", undefined, ownRoom);
    const { requests } = (await answer.json()) as EntryRequestList;
    assert.deepEqual(requests.map(({ display_name, account_name }) => [display_name, account_name]), [["遅刻", null]]);
    await desktop.press("show-requests");
    await desktop.press(`let-in-${requests[0]!.id}`);
    await late.isInside();
    // The app has filled in the name of the account.
    await allSee({ 相方: roleNames.host, 遅刻: roleNames.guest }, [late, desktop]);
    const mark = desktop.mark();
    await until("the app to hear the guest", () => desktop.heard(mark).遅刻?.length);
    await until("the guest to hear the app", async () => (await late.hears([desktopHertz]))[desktopHertz]! > 0.05);
    assert.equal(await desktop.shows("requests-notice"), false);

    await late.leave();
    await desktop.press("leave");
    await desktop.press("home");
    await until("the dashboard", () => desktop.shows("home-page"));
  });
});

describe("somebody uses it for the first time", () => {
  let first: WebPerson;
  let second: WebPerson;
  let room: string;
  const login = newLogin("sanka-a");
  const looks = { 参加者A: { hertz: 700, colour: "red" }, 参加者B: { hertz: 1100, colour: "blue" } } as const;

  before(async () => {
    // Left open, the clients of the meetings before keep this Mac so busy that new cameras stop for up to a second.
    await Promise.all([host, coHost, late, stranger].map(({ page }) => page.context().close()));
    await desktop.quit();
    [first, second] = await Promise.all([
      WebPerson.open(stack, "参加者A", looks.参加者A),
      WebPerson.open(stack, "参加者B", looks.参加者B),
    ]);
  });

  it("sets a password, creates a meeting for everybody with the link, and sends that", async () => {
    const { page } = first;
    // Not the clipboard of whoever is using this Mac.
    await page.addInitScript(() => {
      navigator.clipboard.writeText = async (text) => void Object.assign(window, { copied: text });
    });
    await first.setPassword(await stack.command("admin-link", login.email), login);
    await page.getByText("まだミーティングはありません。").waitFor();
    await createMeeting(first, { title: "初回", guestEntry: "許可", access: "参加者全員" });
    await first.press("招待リンクをコピー");
    await page.getByText("リンクをコピーしました").waitFor();
    const copied = await page.evaluate(() => (window as unknown as { copied: string }).copied);
    await page.getByRole("link", { name: "参加する" }).click();
    await first.enter();
    await second.join(copied);
    assert.deepEqual(await first.people(), { 参加者A: roleNames.host, 参加者B: roleNames.guest });
  });

  it("talks, records and leaves", async () => {
    for (const [person, other] of [[first, second], [second, first]] as const) {
      await until(`${person.name} to hear ${other.name}`, async () => (await person.hears([other.hertz]))[other.hertz]! > 0.05);
      await until(`${person.name} to see ${other.name}`, () => person.sees(other.name));
    }
    await first.record("映像あり");
    await allAreTold([first, second], notices.video);
    await sleep(10_000);
    await first.stopRecording();
    await allAreTold([first, second], "");
    room = first.joined!.room_id;
    await Promise.all([first.leave(), second.leave()]);
    await recordings(first);
  });

  it("logs in the next day in a new browser window, finds the recording on the dashboard and listens", async () => {
    for (const { page } of [first, second]) await page.context().close();
    await stack.nextDay();
    const back = await WebPerson.open(stack, "参加者A", looks.参加者A);
    await back.logIn(login);
    await back.page.getByRole("link", { name: "初回の録画一覧" }).click();
    const list = back.page.getByRole("main");
    await list.locator("h3").waitFor();
    assert.match(await list.locator("h3").innerText(), /・ 1\d秒$/);
    await list.getByText("映像あり", { exact: true }).waitFor();
    for (const [label, element] of [["全員の音声（ミックス）", "audio"], ["映像（全員）", "video"]] as const) {
      await list.getByRole("button", { name: `${label}を再生` }).click();
      const player = list.locator(element);
      await until(`${label} to be heard`, async () => {
        const heard = await back.hears([first.hertz, second.hertz]);
        return heard[first.hertz]! > 0.05 && heard[second.hertz]! > 0.05;
      });
      await player.evaluate((media: HTMLMediaElement) => media.pause());
    }
    const [recording, ...more] = await recordings(back, room);
    assert.deepEqual([more.length, recording!.video], [0, "complete"]);
    const files = new Files(join(stack.recordings, recording!.id));
    for (const person of [first, second]) {
      talkIsRight(person.name, files.only(person.name).sound, files.manifest.started_at, person, 0.5, files.mixed.end - 0.5);
    }
    await videoIsRight(files, 0, [{ person: first }, { person: second }]);
  });

  it("all this time nothing more has gone to the services for transcripts", () => {
    assert.deepEqual(stack.services.sent, allSent);
  });
});

async function filesOf(n: number, video: RecordedVideo = "complete"): Promise<Files> {
  const recording = (await recordings(host))[n];
  assert.ok(recording, `recording ${n + 1} is listed`);
  assert.deepEqual([recording.video, recording.interrupted], [video, false]);
  return new Files(join(stack.recordings, recording.id));
}

/** `after` is how long after somebody left they were last heard, in seconds. */
function endsWith(name: string, after: number) {
  say(`${name} is heard until ${Math.round(after * 1000)} ms after leaving`);
  // Normal is from -30 to 20 ms.
  assert.ok(after > -0.08 && after < 0.3, `the last words of ${name}`);
}

/** The tone of the desktop never stops by itself. */
function isSteady(what: string, sound: Sound, from: number, to: number) {
  const holes = [...sound.loudness(desktopHertz, from, to)].flatMap((value, step) =>
    value < 0.15 ? [round(from * 1000 + step * stepMs)] : [],
  );
  assert.deepEqual(holes, [], `${what}: the desktop's tone is gone at these ms`);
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
        isSteady("own file", files.only("机上").sound, from, to);
        isSteady("mix", files.mixed, from, to);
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
        { person: desktop },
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
      assert.deepEqual([...colours].toSorted(), times ? ["blue", "green", "red", "yellow"] : ["blue", "red", "yellow"]);
    });
  });
}
