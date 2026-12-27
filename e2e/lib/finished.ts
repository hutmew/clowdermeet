// What a finished recording has to be like, whatever happened during it.
import assert from "node:assert/strict";
import type { Files } from "./meeting.ts";
import { WebPerson, type DesktopPerson } from "./people.ts";
import { lateness, median, sameness, Sound, type Voice } from "./sound.ts";
import { readTracks, shown, watch, type Picture } from "./video.ts";

export const say = (text: string) => console.log(`    ${text}`);
export const round = (value: number) => Math.round(value * 10) / 10;

/**
 * How late somebody's words are in a file, for every four seconds in which enough is said. After connecting,
 * WebRTC stretches and squeezes the sound for a second or two, so it is not very like the original then.
 */
function delays(sound: Sound, zeroMs: number, voice: Voice, from: number, to: number) {
  const found: { at: number; ms: number; likeness: number }[] = [];
  for (let at = from; at + 4 <= to; at += 2) {
    const [begin, end] = [zeroMs + at * 1000, zeroMs + (at + 4) * 1000];
    if (voice.said.filter((word) => word.from > begin && word.to < end).length < 5) continue;
    found.push({ at, ...lateness(sound, zeroMs, voice, at, at + 4) });
  }
  return found.filter(({ likeness }) => likeness > 0.5);
}

/** The piece whose middle is nearest to a second. */
function nearest(pieces: ReturnType<typeof delays>, second: number) {
  return pieces.reduce((a, b) => (Math.abs(b.at + 2 - second) < Math.abs(a.at + 2 - second) ? b : a));
}

/** Checks that every word between two seconds is there, near the time at which it was said. */
export function talkIsRight(what: string, sound: Sound, zeroMs: number, voice: Voice, from: number, to: number) {
  const pieces = delays(sound, zeroMs, voice, from, to);
  assert.ok(pieces.length > 0, `${what}: nothing is like what was said`);
  const late = pieces.map(({ ms }) => ms).toSorted((a, b) => a - b);
  const words = voice.said.filter((word) => word.from > zeroMs + from * 1000 && word.to < zeroMs + to * 1000);
  const missing = words.filter((word) => {
    const near = nearest(pieces, (word.from - zeroMs) / 1000);
    const [first, last] = [word.from - 50, word.to + 50].map((ms) => (ms - zeroMs + near.ms) / 1000);
    return Math.max(...sound.loudness(voice.hertz, Math.max(0, first!), last!)) < word.gain / 2;
  });
  say(
    `${what} from ${round(from)} to ${round(to)} s: ${missing.length} of ${words.length} words missing, ${round(median(late))} ms ` +
      `late (${round(late[0]!)} to ${round(late.at(-1)!)}), likeness at least ` +
      `${Math.min(...pieces.map(({ likeness }) => likeness)).toFixed(2)}, below 0.9 in ` +
      `${pieces.filter(({ likeness }) => likeness < 0.9).length} of ${pieces.length} pieces`,
  );
  const at = missing.map((word) => Math.round(word.from - zeroMs) / 1000);
  assert.deepEqual(at, [], `${what}: words at these seconds are missing`);
  assert.ok(late[0]! > -150 && late.at(-1)! < 150, `${what} is not where it was said`);
}

/**
 * How much later than the sound of the own file the pictures of somebody are, for each second in which that person
 * was there. The words go on when somebody has left, and what the file does not have can be like a wrong place in it.
 */
export function apart(
  { name, look, drawn, hertz, said }: Pick<WebPerson, "name" | "look" | "drawn" | "hertz" | "said">,
  { sound, zeroMs }: { sound: Sound; zeroMs: number },
  { pictures, begins }: { pictures: Picture[]; begins: number },
  from: number,
  to: number,
): number[] {
  const heard = delays(sound, zeroMs, { hertz, said }, from, Math.min(to, sound.end));
  assert.ok(heard.length > 0, `${name}: nothing is like what was said`);
  const found: number[] = [];
  for (let at = from; at < to - 0.2; at++) {
    const [first, last] = [at - begins, Math.min(to, at + 1) - begins];
    const { lateMs } = shown(pictures, look.colour, zeroMs + begins * 1000, first, last, drawn);
    found.push(lateMs - nearest(heard, at + 0.5).ms);
  }
  return found;
}

/** Somebody with a camera, and the seconds of the audio files in which they were in the room for certain. */
export type Seen = { person: WebPerson | DesktopPerson; from?: number; to?: number };

/**
 * Checks the last video of a recording as somebody finds it who simply plays it: from the first second to the last its sound is
 * that of the audio files, and every picture belongs to what is said.
 */
export async function videoIsRight(files: Files, n: number, people: Seen[]) {
  const { path, begins } = files.video(n);
  const { video, audio } = readTracks(path);
  const sound = await Sound.readMp4(path);
  const same = sameness(sound, files.mixed, begins);
  say(
    `the video goes from ${round(begins)} to ${round(begins + video.seconds)} s, sound ${round(audio.seconds)} s, ` +
      `which is that of the audio files to at least ${Math.min(...same).toFixed(3)} in each second`,
  );
  assert.ok(Math.abs(video.seconds - audio.seconds) < 0.2, "sound and pictures are equally long");
  assert.ok(Math.abs(begins + video.seconds - files.mixed.end) < 0.3, "the video goes on to the end of the recording");
  const wrong = same.flatMap((likeness, second) => (likeness < 0.95 ? [second] : []));
  assert.deepEqual(wrong, [], "seconds with another sound than the audio files");

  const pictures = await watch(path);
  assert.equal(pictures.length, video.samples.length, "every picture can be decoded");
  assert.ok(Math.abs(pictures.length / video.seconds - 30) < 0.5, `${pictures.length} pictures`);
  const zero = files.manifest.started_at + begins * 1000;
  for (const { person, from: since = begins, to = begins + video.seconds } of people) {
    const from = Math.max(since, begins);
    if (!(person instanceof WebPerson)) {
      // Its tone never changes, so it does not tell which picture belongs to it. The clock does.
      const { lateMs, frozenMs, readable } = shown(pictures, person.look.colour, zero, from - begins, to - begins, []);
      say(
        `${person.name} is in ${round(readable * 100)} % of the pictures and still for at most ${round(frozenMs)} ms. ` +
          `Pictures are ${round(lateMs)} ms late`,
      );
      assert.ok(readable > 0.97, `${person.name} is shown`);
      assert.ok(frozenMs < 500, `${person.name} moves`);
      assert.ok(Math.abs(lateMs) < 120, `the pictures of ${person.name} are in their place`);
      continue;
    }
    const own = { sound: files.only(person.name).sound, zeroMs: files.manifest.started_at };
    const late = apart(person, own, { pictures, begins }, from, to);
    const whole = shown(pictures, person.look.colour, zero, from - begins, to - begins, person.drawn);
    const most = late.reduce((a, b) => (Math.abs(b) > Math.abs(a) ? b : a), 0);
    say(
      `${person.name} is in ${round(whole.readable * 100)} % of the pictures and still for at most ` +
        `${round(whole.frozenMs)} ms, ${round(whole.lost * 100)} % of the camera's pictures are lost. Pictures are ` +
        `later than the sound by ${round(median(late))} ms, in the first second by ${round(late[0]!)}, in the last by ` +
        `${round(late.at(-1)!)}, at most by ${round(most)}`,
    );
    assert.ok(whole.readable > 0.97, `${person.name} is shown`);
    // The media server sometimes cuts a picture off. The recorded page usually gets over it in 350 to 450 ms, see
    // `Picture` in apps/web/src/egress/page.ts.
    assert.ok(whole.frozenMs < 500, `${person.name} moves`);
    // Up to a third is lost while a picture grows to its full size, which only says something about long videos.
    if (to - from > 60) assert.ok(whole.lost < 0.35, `${person.name} moves smoothly`);
    // Sound that never gets quiet can stay 40 ms early, because the recorder corrects its place in pauses.
    assert.ok(Math.abs(median(late)) < 80 && Math.abs(most) < 120, "the pictures belong to the sound");
  }
  return pictures;
}
