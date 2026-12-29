// What breaks during a recording: the media server, the network and the pictures of one person, the video recorder
// and our own server. And while the app shares its screen, plays a file and saves one. At the end the mail server is
// away, and the services for transcripts are while one is made. scripts/e2e.sh failure
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import type { Cable } from "./lib/cable.ts";
import { round, say, talkIsRight, videoIsRight } from "./lib/finished.ts";
import { Line } from "./lib/line.ts";
import { allAreTold, Files, gather, heardBetween, logins, notices, recordings } from "./lib/meeting.ts";
import { codeIn } from "./lib/mail.ts";
import { DesktopPerson, newLogin, WebPerson } from "./lib/people.ts";
import { keys } from "./lib/services.ts";
import { chordHertz, fullTime } from "./lib/signal.ts";
import { run, sleep, Stack, until } from "./lib/stack.ts";
import { isMade, linesIn, makeTranscript, makeTranscriptAgain, stateOf, transcriptOf } from "./lib/transcript.ts";
import { shown, watch } from "./lib/video.ts";

const stack = new Stack("failure", 18080);

let host: WebPerson;
let coHost: WebPerson;
let desktop: DesktopPerson;
let link: string;
let cable: Cable;
/** Of somebody who registers after the mail server was away. */
const newcomer = newLogin("newcomer");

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

/** What is said about a recording that went wrong. The list of recordings is only for who may see it. */
async function allHearOf(what: "failedVideo" | "interrupted") {
  await Promise.all([
    allAreTold([host, coHost], notices.failed + notices[what] + notices[`${what}InList`], 90),
    allAreTold([desktop], notices[what], 90),
  ]);
}

async function filesOf(n: number): Promise<Files> {
  const recording = (await recordings(host))[n];
  assert.ok(recording, `recording ${n + 1} is listed`);
  const folder = join(stack.recordings, recording.id);
  for (const name of readdirSync(folder)) say(`on disk: ${name}, ${round(statSync(join(folder, name)).size / 1e6)} MB`);
  say(`listed: ${recording.files.map((file) => file.name).join(", ")}`);
  for (const file of recording.files) assert.ok(existsSync(join(folder, file.name)), file.name);
  return new Files(folder);
}

/** Everything that the people in browsers said between two seconds is there, at its time. */
function isWhole(files: Files, from: number, to: number) {
  for (const person of [host, coHost]) {
    talkIsRight(person.name, files.only(person.name).sound, files.manifest.started_at, person, from, to);
  }
}

describe("something breaks during a recording", () => {
  before(async () => {
    // The other tests have the other providers of models. In the quick one the .env sets the services, and in the one for
    // parity the host does.
    ({ host, coHost, desktop, link, cable } = await gather(stack, { speech: "elevenlabs", summary: "openai" }));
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
    await host.stopRecording();
    await allAreTold([host, coHost, desktop], "", 90);
  });

  it("the files have one hole while the media server was away", async () => {
    const files = await filesOf(0);
    say(`the media server was killed at ${round(files.at(broke))} s`);
    let whole = 0;
    for (const track of files.manifest.participants) {
      const [gap, ...more] = files.gaps(track);
      assert.ok(gap && more.length === 0, `one hole for ${track.display_name}: ${JSON.stringify(files.gaps(track))}`);
      say(`${track.display_name}: nothing from ${round(gap[0])} to ${round(gap[1])} s`);
      assert.ok(Math.abs(gap[0] - files.at(broke)) < 1 && gap[1] - gap[0] < 15, "it is short");
      whole = Math.max(whole, gap[1]);
    }
    isWhole(files, 1, files.at(broke) - 0.5);
    isWhole(files, whole + 1, files.mixed.end - 0.5);

    const { path, begins } = files.video();
    const pictures = await watch(path);
    const zero = files.manifest.started_at + begins * 1000;
    for (const person of [host, coHost]) {
      const end = pictures.at(-1)!.time;
      const [all, late] = [1, end - 8].map((from) =>
        shown(pictures, person.look.colour, zero, from, end, person.drawn),
      );
      say(`the video of ${person.name} stands still for ${round(all!.frozenMs / 1000)} s`);
      assert.ok(all!.frozenMs < 20_000 && late!.frozenMs < 500 && late!.readable > 0.95, "it moves again");
    }
  });

  it("the media server restarts while the app shares its screen: screen and camera come back", async () => {
    await desktop.press("share");
    await until("the host to see the screen", () => host.sees("机上", "画面"));
    await run("docker", ["restart", "--timeout", "0", await stack.container("livekit")]);
    await until("the app to be told", async () => (await desktop.connection()).includes("再接続"), 10);
    await stack.healthy("livekit");
    back = Date.now();
    for (const what of ["画面", "映像"] as const) {
      await until(`the host to see it again: ${what}`, async () => {
        const seen = await host.sees("机上", what);
        return seen?.colour === "yellow" && seen.made > back && seen.ageMs < 2000;
      }, 60);
    }
    say(`both are back ${round((Date.now() - back) / 1000)} s after the media server`);
    await desktop.press("stop-sharing");
    await until("the screen to be gone", async () => (await host.sees("机上", "画面")) === null);
    await everybodyHearsEverybody();
    for (const person of [host, coHost, desktop]) assert.equal(await person.connection(), "");
  });

  it("the co-host is without network for a minute and comes back as the same person", async () => {
    const timesInList = async () => (await host.peopleListed()).filter(({ name }) => name === "相方").length;
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    await sleep(6000);
    broke = Date.now();
    await cable.cut();
    await until("the co-host to be told", async () => (await coHost.connection()).includes("再接続"), 30);
    await until("the others to see that the co-host is gone", async () => (await timesInList()) === 0, 40);
    say(`the others see it after ${round((Date.now() - broke) / 1000)} s`);
    // Longer than LiveKit's client tries, so that our own page has to do it.
    await until("the page to go on trying", async () => (await coHost.connection()).includes("自動でもう一度試します"), 90);
    say(`the page takes over after ${round((Date.now() - broke) / 1000)} s`);
    await cable.mend();
    back = Date.now();
    await until("the co-host to be back", async () => (await timesInList()) === 1);
    await allAreTold([coHost], notices.video);
    say(`back ${round((Date.now() - back) / 1000)} s after the network`);
    await sleep(10_000);
    assert.equal(await timesInList(), 1);
    await host.stopRecording();
    await allAreTold([host, coHost, desktop], "");

    const files = await filesOf(1);
    const { track, sound } = files.only("相方");
    const [gap, ...more] = files.gaps(track);
    assert.ok(gap && more.length === 0, `one gap: ${JSON.stringify(files.gaps(track))}`);
    say(`cut off from ${round(files.at(broke))} to ${round(files.at(back))} s, nothing from ${round(gap[0])} to ${round(gap[1])} s`);
    // WebRTC goes on with the last sound for a moment.
    assert.ok(Math.abs(gap[0] - files.at(broke)) < 0.6);
    assert.ok(gap[1] > files.at(back) && gap[1] < files.at(back) + 6);
    const end = files.mixed.end - 0.5;
    for (const [from, to] of [[0.5, files.at(broke)], [gap[1] + 1, end]] as const) {
      talkIsRight("相方", sound, files.manifest.started_at, coHost, from, to);
    }
    await videoIsRight(files, 0, [
      { person: host },
      { person: coHost, to: files.at(broke) },
      { person: coHost, from: gap[1] + 2 },
    ]);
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
    await allAreTold([host, coHost, desktop], notices.audio + notices.videoLost, 90);
    const known = (Date.now() - broke) / 1000;
    say(`everybody knew after ${round(known)} s`);
    assert.ok(known < 20, "nobody believes for long that video is being recorded");

    await run("docker", ["start", id]);
    await stack.healthy("egress");
    await host.record("映像も録画する");
    await allAreTold([host, coHost, desktop], notices.video + notices.videoLost);
    await sleep(15_000);
    await host.stopRecording();
    await allHearOf("failedVideo");
  });

  it("the audio is whole, and the second video is there", async () => {
    const files = await filesOf(2);
    for (const track of files.manifest.participants) assert.deepEqual(files.gaps(track), []);
    isWhole(files, 0.5, files.mixed.end - 0.5);
    assert.equal(files.manifest.videos.length, 2);
    const [rescued, second] = [files.video(0), files.video(1)];
    const pictures = await watch(second.path);
    say(`the second video begins at ${round(second.begins)} s and has ${pictures.length} pictures`);
    assert.ok(pictures.length > 300);

    // The server has put the first one together from its pieces.
    const recovered = await watch(rescued.path);
    const made = recovered.flatMap(({ clocks: { red }, time }) => {
      const near = files.manifest.started_at + (rescued.begins + time) * 1000;
      return red == null ? [] : [{ time, at: (fullTime(red, near) - files.manifest.started_at) / 1000 }];
    });
    const [first, last] = [made[0]!, made.at(-1)!];
    say(`the first video is back from ${round(first.at)} to ${round(last.at)} s`);
    // The rest was in a piece that was not finished.
    assert.ok(last.at - first.at > 6 && recovered.length / recovered.at(-1)!.time > 29);
    const late = made.map(({ time, at }) => rescued.begins + time - at);
    say(`its pictures are ${Math.round(Math.min(...late) * 1000)} to ${Math.round(Math.max(...late) * 1000)} ms late`);
    assert.ok(late.every((seconds) => Math.abs(seconds) < 0.3));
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
    await host.stopRecording();
    await allAreTold([host, coHost, desktop], "", 90);

    const files = await filesOf(3);
    const { path, begins } = files.video();
    const pictures = await watch(path);
    const zero = files.manifest.started_at + begins * 1000;
    const late = (from: number, to: number) =>
      shown(pictures, host.look.colour, zero, from, to, []).lateMs;
    const end = pictures.at(-1)!.time;
    say(`from ${round(begins)} s, pictures ${round(late(2, 8))} ms late before and ${round(late(end - 5, end))} ms after`);
    assert.ok(Math.abs(late(2, 8)) <= 80 && Math.abs(late(end - 5, end)) <= 80);
  });

  it("our server is killed and started again: everybody is told, and nothing else is lost", async (t) => {
    // Without a pause, so that the last moment can be heard.
    await Promise.all([host.perform("music"), coHost.perform("music")]);
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    await sleep(12_000);
    broke = Date.now();
    t.after(follow(broke));
    await stack.endServer("SIGKILL");
    await sleep(5000);
    await everybodyHearsEverybody();
    await stack.startServer();
    back = Date.now();
    await allHearOf("interrupted");
    say(`everybody is told ${round((Date.now() - back) / 1000)} s after the server is there again`);

    const files = await filesOf(4);
    const [recording] = (await recordings(host)).slice(4);
    assert.deepEqual([recording!.interrupted, recording!.video], [true, "complete"]);
    const listed = recording!.files.map(({ name }) => name);
    assert.deepEqual(readdirSync(files.folder).toSorted(), listed.toSorted(), "nothing is left over");
    for (const person of [host, coHost]) {
      const [, end] = heardBetween(files.only(person.name).sound, chordHertz);
      const lost = files.at(broke) - end;
      say(`${person.name}: the last ${round(lost)} s before the server was killed are missing`);
      // The recorder keeps two seconds in memory, so that sound that comes late finds its place.
      assert.ok(lost < 2.5);
      assert.ok(files.mixed.end - end < 0.1, "the files end there too");
    }
    isWhole(files, 0.5, files.mixed.end - 0.2);
    await videoIsRight(files, 0, [{ person: host }, { person: coHost }]);

    const newest = (await host.openRecordings()).locator("li:has(h3)").first();
    await until("the list to say so", async () => (await newest.innerText()).includes("この録画は途中で中断されました"), 10);
  });

  it("a new recording works after that", async () => {
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    await sleep(8000);
    await host.stopRecording();
    await allAreTold([host, coHost, desktop], "");
    const files = await filesOf(5);
    isWhole(files, 0.5, files.mixed.end - 0.5);
    await videoIsRight(files, 0, [{ person: host }, { person: coHost }]);
  });

  it("some pictures of the host are lost for good: the video goes on soon", async () => {
    await host.record("映像あり");
    await allAreTold([host, coHost, desktop], notices.video);
    await sleep(6000);
    broke = Date.now();
    // Some pictures are needed by none of the others, but never four in a row.
    await host.losePictures(4);
    await sleep(6000);
    await host.stopRecording();
    await allAreTold([host, coHost, desktop], "");

    const files = await filesOf(6);
    const { path, begins } = files.video();
    const zero = files.manifest.started_at + begins * 1000;
    const lost = files.at(broke) - begins;
    const { frozenMs } = shown(await watch(path), host.look.colour, zero, lost - 0.5, lost + 4, []);
    say(`the video of the host stands still for ${round(frozenMs)} ms`);
    // Chrome alone takes 3 s.
    assert.ok(frozenMs > 200 && frozenMs < 600);
  });

  it("our server is killed while the app plays one file and saves another: it says so, and can do both again", async () => {
    const line = await Line.lay(stack);
    const app = new DesktopPerson(stack, "相方", { colour: "green", line });
    await app.logInWith(logins.相方);
    await app.press(`recordings-${host.joined!.room_id}`);
    const { id, files } = (await recordings(host))[1]!;
    const [video, mix] = (["composite_video", "mixed_audio"] as const).map(
      (type) => files.find(({ kind }) => kind.type === type)!.name,
    ) as [string, string];
    const [size, bytes] = [`size-${id}-${video}`, readFileSync(join(stack.recordings, id, video))];

    // The mix needs half of this to go on. The video takes much longer than what comes now.
    line.slowDown(200_000);
    await app.press(`save-${id}-${video}`);
    await until("a part of it to be there", async () => /^保存しています… [1-9]\d?%$/.test((await app.label(size)) ?? ""));
    await app.press(`play-${id}-${mix}`);
    await until("the mix to play", async () => (await app.playsAt()).at >= 2);
    await stack.endServer("SIGKILL");
    await app.waitForWords("not-saved", "ファイルを保存できませんでした。もう一度お試しください。");
    await app.waitForWords("not-played", "ファイルを開けませんでした。もう一度再生してください。", 60);
    assert.deepEqual(readdirSync(app.saved), [], "no part of a file is left");

    await stack.startServer();
    line.slowDown(Infinity);
    assert.ok(readFileSync(await app.save(id, video)).equals(bytes), "now it is whole");
    await app.press(`play-${id}-${mix}`);
    await until("the mix to play again", async () => (await app.playsAt()).at >= 2);
    for (const what of ["not-saved", "not-played"]) assert.equal(await app.shows(what), false, what);
    await app.quit();
  });

  it("our server is killed while somebody waits at the door: they are still in the list and can be let in", async () => {
    const visitor = await WebPerson.open(stack, "訪問", { hertz: 820, colour: "green" });
    const app = new DesktopPerson(stack, "廊下", { link, join: true });
    await visitor.ask(link);
    const bothWait = async () => (await coHost.whoAsks()).toSorted().join() === ["廊下", "訪問"].toSorted().join();
    await until("both to be in the list", bothWait);
    await stack.endServer("SIGKILL");
    const isTold = "サーバーに接続できません。自動でもう一度試します。リクエストは2分ほど残ります。";
    await visitor.page.getByText(isTold).waitFor();
    await until("the desktop client to be told", async () => (await app.label("entry-offline")) === isTold);
    await sleep(5000);
    await stack.startServer();
    await visitor.page.getByText(isTold).waitFor({ state: "hidden" });
    await until("both to be in the list again", bothWait);
    for (const name of ["廊下", "訪問"]) await coHost.letIn(name);
    await visitor.isInside();
    await until("the desktop client to be in the room", () => app.shows("leave"));
    await until("the host to hear the visitor", async () => (await host.hears([820]))[820]! > 0.05);
    assert.equal((await host.peopleListed()).length, 5);
  });

  it("the mail server is away: both clients say so, and it works again without a restart of ours", async () => {
    const isTold =
      "サーバーが今メールを送れません。しばらく待ってから、もう一度お試しください。続くときは、サーバーの管理者に連絡してください。";
    const { mail } = stack;
    await host.leave();
    const registrationLink = await host.makeRegistrationLink();
    const { page } = await WebPerson.open(stack, "参加者E", { hertz: 1200, colour: "yellow" });
    const [address, code, alert] = [
      page.getByLabel("メールアドレス"),
      page.getByLabel("確認コード", { exact: true }),
      page.getByRole("alert"),
    ];
    const send = () => page.getByRole("button", { name: "確認コードを送る", exact: true }).click();
    await mail.stop();

    // Our server notices it when it cannot pass this mail on. The mail waits, and nobody is told whether there is one.
    await page.goto("/forgot");
    await address.fill(logins.相方.email);
    const waiting = mail.to(logins.相方.email).length + 1;
    await send();
    await code.waitFor();

    const forgetful = await page.context().newPage();
    const isRefused = async (email: string) => {
      const refusal = forgetful.getByRole("alert").getByText(isTold);
      await forgetful.goto("/forgot");
      await forgetful.getByLabel("メールアドレス").fill(email);
      await forgetful.getByRole("button", { name: "確認コードを送る", exact: true }).click();
      await refusal.or(forgetful.getByLabel("確認コード", { exact: true })).waitFor();
      return refusal.isVisible();
    };
    // Until it has noticed, it takes what people ask for, from each address once a minute.
    let asked = 0;
    await until("our server to notice", () => isRefused(newLogin(`nobody-${++asked}`).email));
    // It is the same for an address that has an account, and here no mail waits.
    const mailsBefore = mail.to(logins.司会.email).length;
    assert.equal(await isRefused(logins.司会.email), true);
    const app = new DesktopPerson(stack, "参加者F");
    await app.startRegistering(registrationLink, newcomer.email);
    await app.waitForWords("register-problem", isTold);

    await mail.start();
    broke = Date.now();
    // Our server looks for it at most every ten seconds, and only if somebody wants a mail.
    await until("the app to go on", async () => {
      await app.press("register-send");
      await until("an answer", async () => (await app.shows("code")) || (await app.shows("register-problem")));
      return app.shows("code");
    }, 30);
    say(`a mail goes out again ${round((Date.now() - broke) / 1000)} s after the mail server is back`);
    await app.fill("code", codeIn(await mail.wait(newcomer.email, 1)));
    await app.press("code-next");
    await app.finishRegistering("参加者F", newcomer);
    await app.waitFor("home-page");
    await app.quit();

    // The one that has waited comes too, and is still good.
    await code.fill(codeIn(await mail.wait(logins.相方.email, waiting, 60)));
    say(`the mail that has waited is there ${round((Date.now() - broke) / 1000)} s after the mail server is back`);
    await page.getByRole("button", { name: "次へ", exact: true }).click();
    await page.getByRole("heading", { name: "新しいパスワードを決める" }).waitFor();
    assert.equal(await alert.count(), 0);
    assert.equal(mail.to(logins.司会.email).length, mailsBefore, "nothing was kept of what was refused");
  });

  it("our server is killed while a transcript is made, and the services are away: every word is there once", async () => {
    const { services } = stack;
    const { page } = host;
    const recording = (await recordings(host))[0]!;
    await page.goto(`/meetings/${host.joined!.room_id}/recordings`);
    const row = page.getByRole("main").locator("li:has(h3)").last();
    // One of three people is written down, and the service has the sound of the other two.
    services.misbehave("transcript", null, "silence", "silence");
    await makeTranscript(row, ["ElevenLabs", "OpenAI"]);
    await until("one of them to be written down", async () => /^作っています… [1-9]\d?%$/.test(await stateOf(row)));
    await until("the others to be on their way", () => services.of("transcript").length === 3);
    await stack.endServer("SIGKILL");
    await services.stop();
    await stack.startServer();
    broke = Date.now();
    await sleep(4000);
    assert.match(await stateOf(row), /^作っています… [1-9]\d?%$/, "it is not over, and what was written is still there");

    services.misbehave("summary", { status: 503 });
    await services.start();
    await isMade(row, 60);
    say(`the transcript is there ${round((Date.now() - broke) / 1000)} s after our server was`);
    assert.deepEqual(
      services.of("transcript").map(({ status }) => status),
      [200, null, null, 200, 200],
      "who was written down before that is not sent again",
    );
    assert.deepEqual(services.of("summary").map(({ status }) => status), [503, 200]);

    // Nothing disturbs this one.
    const after = await transcriptOf(host, recording);
    await row.getByRole("button", { name: "発言録を開く" }).click();
    await makeTranscriptAgain(page, ["ElevenLabs", "OpenAI"]);
    const again = await until("another one to be there", async () => {
      const now = await transcriptOf(host, recording);
      const { transcript, summary } = now.recording.texts;
      const isComplete = transcript.status === "complete" && !transcript.making && summary.status === "complete";
      return isComplete && now.summary!.made_at > after.summary!.made_at && now;
    }, 30);
    say(`${again.lines.length} lines`);
    assert.equal(new Set(linesIn(after).map(({ name }) => name)).size, 3);
    assert.deepEqual(
      after.lines.map(({ participant_id, start_ms, end_ms, text }) => [participant_id, start_ms, end_ms, text]),
      again.lines.map(({ participant_id, start_ms, end_ms, text }) => [participant_id, start_ms, end_ms, text]),
    );
    await until("the speech service to have nothing left", () => services.kept.size === 0);
    const { sent } = services;
    assert.deepEqual(new Set(services.asked.map(({ service }) => service)), new Set(["elevenlabs", "openai"]));
    // Whatever our server could still have in mind, after all that went wrong.
    await sleep(10_000);
    assert.deepEqual(services.sent, sent);
    assert.deepEqual(services.complaints, []);
  });

  it("the keys that somebody has typed on a page are nowhere to be read", async () => {
    const secret = join(stack.folder, "keys.secret");
    assert.equal(statSync(secret).mode & 0o777, 0o600, "nobody else reads the file that opens them");
    const container = await stack.container("postgres");
    const dump = ["pg_dump", "--username", "clowdermeet", "--inserts", "clowdermeet"];
    const { stdout: database } = await run("docker", ["exec", container, ...dump], { maxBuffer: 1e9 });
    const log = readFileSync(join(stack.folder, "server.log"), "utf8");
    for (const [what, text] of [["the database", database], ["the log", log]] as const) {
      assert.ok(text.includes("elevenlabs"), `${what} knows the service`);
      for (const key of [keys.elevenlabs, keys.openai]) {
        // Bytes stand in hexadecimal digits there.
        for (const written of [key, Buffer.from(key).toString("hex")]) assert.ok(!text.includes(written), what);
      }
    }
  });

  it("everybody got the mails that they should have, and no other", () => {
    assert.deepEqual(stack.mail.subjects(), {
      [logins.司会.email]: ["【clowdermeet】パスワードが変更されました"],
      [logins.相方.email]: ["【clowdermeet】登録の確認コード", "【clowdermeet】パスワード再設定の確認コード"],
      [newcomer.email]: ["【clowdermeet】登録の確認コード"],
    });
  });
});
