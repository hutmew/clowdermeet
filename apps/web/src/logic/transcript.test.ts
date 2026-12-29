import { describe, expect, test } from "vitest";
import type {
  MakingState,
  RecordingTexts,
  RoomMetadata,
  SummaryState,
  TextFailure,
  TextServices,
  TranscriptState,
} from "../generated/protocol";
import { summaryText, transcriptText } from "./messages";
import {
  beginsTurn,
  holesText,
  linesUntold,
  matches,
  reasonText,
  replaced,
  replacements,
  rowButtons,
  rowText,
  speechUntold,
  speechUse,
  summaryUse,
  termsIn,
  termsProblem,
  textServices,
  toldSentence,
  utcOffset,
  wayOn,
} from "./transcript";

const at = (year: number, month: number, day: number, hours: number, minutes: number) =>
  new Date(year, month - 1, day, hours, minutes).getTime();

const speech = { name: "ElevenLabs", outside: true };
const summary = { name: "Anthropic", outside: true };
const both: TextServices = { speech, summary };
const here = (service: { name: string }) => ({ ...service, outside: false });

// The cases of crates/protocol/tests/terms.rs.
describe("names and special words", () => {
  const { tooMany, tooLong, tooManyWords, wrongSign } = transcriptText.terms;
  const terms = (count: number) => Array.from({ length: count }, (_, n) => `用語${n}`);

  test.each([
    ["", []],
    ["\n  \n　\n\t", []],
    [" 参加者A \n　図鑑　", ["参加者A", "図鑑"]],
    // In the order in which they were typed. Letters of another size are another term.
    ["b\na\n b\nB", ["b", "a", "B"]],
    // Whatever stands between two words.
    ["a  b\na\tb\na　b\na\r\nc", ["a b", "a", "c"]],
  ])("%j is trimmed, and each is there once", (typed, expected) => {
    expect(termsIn(typed)).toEqual(expected);
    expect(termsProblem(typed)).toBeNull();
  });

  test.each([
    ["田\u{200b}んぼ\n田んぼ", ["田んぼ"]],
    ["\u{202e}gnp.exe\n\u{feff}図\u{ad}鑑", ["gnp.exe", "図鑑"]],
    ["A\u{e0041}\u{e0042}", ["A"]],
    ["\u{200b}\u{200d}\n\u{3164}\n\u{fe0f}", []],
    ["図鑑\u{2028}\na\u{2029}b", ["図鑑", "a b"]],
    // These belong to the letters before them.
    ["葛\u{e0100}飾\n👩\u{200d}👧", ["葛\u{e0100}飾", "👩\u{200d}👧"]],
    // Nor do they count.
    ["あ".repeat(50) + "\u{200b}", ["あ".repeat(50)]],
  ])("what nobody can see is no part of a term: %j", (typed, expected) => {
    expect(termsIn(typed)).toEqual(expected);
    expect(termsProblem(typed)).toBeNull();
  });

  test("up to 80 terms, without those that are left out", () => {
    expect(termsProblem(terms(80).join("\n"))).toBeNull();
    expect(termsProblem(terms(81).join("\n"))).toBe(tooMany);
    expect(termsProblem([...terms(80), ...terms(80), " "].join("\n"))).toBeNull();
  });

  test.each(["a", "あ", "𠮷", "🐸"])("a term has up to 50 letters: %s", (letter) => {
    expect(termsProblem(letter.repeat(50))).toBeNull();
    expect(termsProblem(` ${letter.repeat(50)} `)).toBeNull();
    expect(termsProblem(`a\n${letter.repeat(51)}`)).toBe(tooLong);
  });

  test("a term has up to five words", () => {
    expect(termsProblem("a b c d e")).toBeNull();
    expect(termsProblem("a b c d e f")).toBe(tooManyWords);
    expect(termsProblem("あ　い　う　え　お　か")).toBe(tooManyWords);
  });

  test.each(["<", ">", "{", "}", "[", "]", "\\", "\0", "\x1b", "\x7f"])("%j cannot be in a term", (sign) => {
    expect(termsProblem(`a\n${sign}`)).toBe(wrongSign);
    expect(termsProblem(`a\na${sign}b`)).toBe(wrongSign);
  });

  test("other signs can", () => {
    const others = ["C++", "a&b", "(仮)", "「題名」", "＜全角＞", "a/b", '"a"', "#1"];
    expect(termsIn(others.join("\n"))).toEqual(others);
    expect(termsProblem(others.join("\n"))).toBeNull();
  });

  test("the first problem counts", () => {
    const some = Array.from({ length: 80 }, (_, n) => String(n));
    const long = "a ".repeat(60) + "<";
    expect(termsProblem([...some, long].join("\n"))).toBe(tooMany);
    expect(termsProblem([...some.slice(1), long].join("\n"))).toBe(tooLong);
    expect(termsProblem("a b c d e <")).toBe(tooManyWords);
  });
});

/** The text with what was found in brackets. */
function marked(text: string, wanted: string): string {
  let [result, end] = ["", 0];
  for (const { from, to } of matches(text, wanted)) {
    result += `${text.slice(end, from)}[${text.slice(from, to)}]`;
    end = to;
  }
  return result + text.slice(end);
}

describe("searching", () => {
  test.each([
    ["田んぼのカエルの声", "カエル", "田んぼの[カエル]の声"],
    ["カエルとカエル", "カエル", "[カエル]と[カエル]"],
    ["田んぼの声", "カエル", "田んぼの声"],
    // The width and capital letters make no difference, on either side.
    ["ｶｴﾙの声", "カエル", "[ｶｴﾙ]の声"],
    ["カエルの声", "ｶｴﾙ", "[カエル]の声"],
    ["ＡＢＣとabc", "Abc", "[ＡＢＣ]と[abc]"],
    ["１２月", "12", "[１２]月"],
    // A letter and its marks are one, however they are written.
    ["ﾌﾟﾛﾀﾞｸﾄの話", "プロダクト", "[ﾌﾟﾛﾀﾞｸﾄ]の話"],
    ["か\u{3099}っこう", "がっ", "[か\u{3099}っ]こう"],
    ["ﾊﾟﾝ", "ハ", "ﾊﾟﾝ"],
    // Nor do spaces, within what was found and within what is looked for.
    ["参加者 A です", "参加者A", "[参加者 A] です"],
    ["参加者Aです", " 参加者　A ", "[参加者A]です"],
    // Kana of the other kind are other letters.
    ["かえる", "カエル", "かえる"],
    // One sign that stands for several letters is found and marked as a whole.
    ["㍻の年", "成", "[㍻]の年"],
    ["㍿㍿", "会", "[㍿][㍿]"],
    // Never over each other.
    ["ああああ", "ああ", "[ああ][ああ]"],
    ["あああ", "ああ", "[ああ]あ"],
    // Signs of a pattern are only signs.
    ["(a.b) a+b", "a+b", "(a.b) [a+b]"],
    ["🐸と🐸", "🐸", "[🐸]と[🐸]"],
    ["𠮷田さん", "田", "𠮷[田]さん"],
    // Nothing to look for finds nothing.
    ["声", "", "声"],
    ["a b", " 　", "a b"],
    ["", "声", ""],
  ])("%s: %j", (text, wanted, expected) => expect(marked(text, wanted)).toBe(expected));
});

describe("replacing", () => {
  test.each([
    ["ｶｴﾙとカエル。", "カエル", "蛙", "蛙と蛙。"],
    ["参加者 A です", "参加者A", "参加者B", "参加者B です"],
    ["あああ", "ああ", "い", "いあ"],
    ["声", "カエル", "蛙", "声"],
    // What stands there goes in as it is.
    ["カエル", "カエル", "$&$1", "$&$1"],
    ["カエルの声", "カエル", "カエルカエル", "カエルカエルの声"],
  ])("%s: %s by %s", (text, wanted, by, expected) => expect(replaced(text, wanted, by)).toBe(expected));

  test("the lines that have it, with what stood there", () => {
    const lines = [
      { id: 1, text: "カエルの声" },
      { id: 2, text: "本の話" },
      { id: 3, text: "ｶｴﾙとカエル" },
      // Right already.
      { id: 4, text: "蛙" },
    ];
    expect(replacements(lines, "カエル", "蛙")).toEqual({
      parts: [
        [
          { id: 1, was: "カエルの声", text: "蛙の声" },
          { id: 3, was: "ｶｴﾙとカエル", text: "蛙と蛙" },
        ],
      ],
      tooLong: 0,
    });
    expect(replacements(lines, "蛙", "蛙")).toEqual({ parts: [], tooLong: 0 });
    expect(replacements(lines, "鳥", "蛙")).toEqual({ parts: [], tooLong: 0 });
  });

  test("a line stays within 500 letters", () => {
    const line = (id: number, length: number) => ({ id, text: "🐸" + "あ".repeat(length - 1) });
    const { parts, tooLong } = replacements([line(1, 499), line(2, 500)], "🐸", "🐸🐸");
    expect(parts.flat().map(({ id }) => id)).toEqual([1]);
    expect(tooLong).toBe(1);
  });

  test("the server gets up to 200 at a time", () => {
    const lines = Array.from({ length: 401 }, (_, id) => ({ id, text: "カエル" }));
    const { parts } = replacements(lines, "カエル", "蛙");
    expect(parts.map(({ length }) => length)).toEqual([200, 200, 1]);
    expect(parts.flat().map(({ id }) => id)).toEqual(lines.map(({ id }) => id));
  });
});

test("the name stands where another person begins, and again after a minute", () => {
  const line = (participant_id: string, seconds: number) => ({ participant_id, start_ms: seconds * 1000 });
  const lines = [line("a", 3), line("a", 5), line("b", 6), line("a", 7), line("a", 66), line("a", 67), line("a", 126), line("a", 127)];
  // The minute counts from where the name stood last, and not from the line before.
  expect(beginsTurn(lines)).toEqual([true, false, true, true, false, true, false, true]);
  expect(beginsTurn([])).toEqual([]);
});

test("what is missing is named with its person and its time", () => {
  const speakers = [
    { participant_id: "a", display_name: "参加者A" },
    { participant_id: "b", display_name: "参加者B" },
  ];
  const minutes = (m: number, s: number) => (m * 60 + s) * 1000;
  const first = { participant_id: "a", start_ms: minutes(12, 30), end_ms: minutes(17, 5) };
  const second = { participant_id: "b", start_ms: minutes(40, 10), end_ms: minutes(64, 58) };
  expect(holesText([], speakers)).toBeNull();
  expect(holesText([first], speakers)).toBe("次の部分は文章にできませんでした：参加者A 12:30〜17:05");
  expect(holesText([first, second], speakers)).toBe(
    "次の部分は文章にできませんでした：参加者A 12:30〜17:05、参加者B 40:10〜1:04:58",
  );
});

describe("the row in the list", () => {
  const host = { controls: true, hasService: true };
  const guest = { controls: false, hasService: true };
  const withoutService = { controls: true, hasService: false };
  const none: SummaryState = { status: "none" };
  const row = (transcript: TranscriptState, summary: SummaryState, reader: typeof host) => ({
    text: rowText({ transcript, summary }, reader),
    buttons: rowButtons({ transcript }, reader),
  });
  const failed = { status: "failed", reason: "internal", again_at: null } as const;
  const there = (more: Partial<TranscriptState & { status: "complete" }> = {}): TranscriptState => ({
    status: "complete",
    lines: 132,
    has_holes: false,
    may_fill: false,
    making: null,
    ...more,
  });
  const making = (whole: boolean, state: MakingState) => there({ making: { whole, state } });
  const waiting = { status: "waiting" } as const;
  const working = { status: "working", percent: 40 } as const;
  const nothing = { text: null, buttons: [] };

  test.each<[string, TranscriptState, string, string[], ReturnType<typeof row>]>([
    ["none", none, "まだ作っていません", ["make"], nothing],
    ["waiting", waiting, "順番を待っています", ["stop"], { text: "順番を待っています", buttons: [] }],
    ["being made", working, "作っています… 40%", ["stop"], { text: "作っています… 40%", buttons: [] }],
    ["failed", failed, "作れませんでした", ["open"], nothing],
  ])("%s", (_, state, text, buttons, others) => {
    expect(row(state, none, host)).toEqual({ text, buttons });
    expect(row(state, none, guest)).toEqual(others);
  });

  test.each<[string, TranscriptState, string, string[]]>([
    ["there", there(), "132件の発言", ["open", "save"]],
    ["nobody has spoken", there({ lines: 0 }), "話している声が見つかりませんでした", ["open"]],
    ["nothing was written", there({ lines: 0, has_holes: true }), "一部を文章にできませんでした", ["open"]],
    ["something is missing", there({ has_holes: true }), "132件の発言", ["open", "save"]],
  ])("%s: the same for everybody", (_, state, text, buttons) => {
    for (const reader of [host, guest, withoutService]) expect(row(state, none, reader)).toEqual({ text, buttons });
  });

  test.each<[string, TranscriptState, string, string[]]>([
    ["a new one waits", making(true, waiting), "作り直す順番を待っています", ["open", "stop", "save"]],
    ["a new one is made", making(true, working), "作り直しています… 40%", ["open", "stop", "save"]],
    ["the new one failed", making(true, failed), "作り直せませんでした", ["open", "save"]],
    ["missing parts wait", making(false, waiting), "順番を待っています", ["open", "stop", "save"]],
    ["missing parts are made", making(false, working), "抜けている部分を作っています… 40%", ["open", "stop", "save"]],
    ["missing parts failed", making(false, failed), "132件の発言", ["open", "save"]],
  ])("%s: nobody else hears of it", (_, state, text, buttons) => {
    expect(row(state, none, host)).toEqual({ text, buttons });
    expect(row(state, none, guest)).toEqual({ text: "132件の発言", buttons: ["open", "save"] });
  });

  test("there is nothing to save without a line, also while missing parts are made", () => {
    const silent = (state: MakingState) => there({ lines: 0, has_holes: true, making: { whole: false, state } });
    expect(row(silent(working), none, host).buttons).toEqual(["open", "stop"]);
    expect(row(silent(failed), none, host).buttons).toEqual(["open"]);
    expect(row(silent(working), none, guest).buttons).toEqual(["open"]);
  });

  test("a summary is named if there is one to read", () => {
    const text = (summary: SummaryState) => row(there(), summary, host).text;
    expect(text({ status: "complete" })).toBe("要約と132件の発言");
    expect(text({ status: "working" })).toBe("132件の発言");
    expect(text(failed)).toBe("132件の発言");
  });

  test("without a service nothing can be made, and what there is can be opened", () => {
    expect(row({ status: "none" }, none, withoutService)).toEqual(nothing);
    expect(row(there(), none, withoutService).buttons).toEqual(["open", "save"]);
  });
});

describe("why something has failed", () => {
  const ofServer = { speech_by_host: false, summary_by_host: false };
  const why = (reason: TextFailure, about: "transcript" | "summary" = "transcript") =>
    reasonText({ reason, again_at: null }, about, both, ofServer);

  test.each<[TextFailure, string, "again" | "anew" | null]>([
    [
      "service_refused",
      "ElevenLabsが、このサーバーの設定を受け付けませんでした。サーバーの管理者に連絡してください。",
      "again",
    ],
    ["service_limit", "ElevenLabsの残高か利用枠が足りません。サーバーの管理者に連絡してください。", "again"],
    [
      "service_unavailable",
      "ElevenLabsを利用できませんでした。しばらく待ってから、もう一度お試しください。",
      "again",
    ],
    [
      "service_changed",
      "このサーバーが使うサービスが変わったため、続きを作れません。新しく作ることはできます。",
      "anew",
    ],
    ["no_service", "このミーティングでは、今は発言録を作れません。", null],
    ["files_missing", "この録画の音声ファイルが見つかりません。", null],
    ["internal", "サーバーで問題が起きました。もう一度お試しください。", "again"],
  ])("%s", (reason, text, button) => {
    expect(why(reason)).toBe(text);
    expect(wayOn[reason]).toBe(button);
  });

  test("a summary has reasons of its own, and the name of its own service", () => {
    expect(why("service_limit", "summary")).toMatch(/^Anthropicの残高か/);
    expect(why("no_service", "summary")).toBe("このミーティングでは、今は要約を作れません。");
    expect(why("too_long", "summary")).toBe("発言録が長すぎるため、要約を作れません。");
    expect(why("declined", "summary")).toBe("Anthropicが、この内容の要約を断りました。");
    expect([wayOn.too_long, wayOn.declined]).toEqual([null, "again"]);
  });

  test("without a service there is none to name", () => {
    const failed = { reason: "service_limit", again_at: null } as const;
    expect(reasonText(failed, "transcript", null, ofServer)).toBe(why("no_service"));
    expect(reasonText(failed, "summary", { speech, summary: null }, ofServer)).toBe(why("no_service", "summary"));
  });

  test("with a key of the host only the host can do something about it", () => {
    const own = (reason: TextFailure, about: "transcript" | "summary" = "transcript") =>
      reasonText({ reason, again_at: null }, about, both, {
        speech_by_host: about === "transcript",
        summary_by_host: about === "summary",
      });
    expect(own("service_refused")).toBe(
      "ElevenLabsが、ホストの保存した API キーを受け付けませんでした。ホストが「設定」で確認してください。",
    );
    expect(own("service_limit", "summary")).toBe(
      "Anthropicの残高か利用枠が足りません。API キーを保存したホストが、Anthropicで確認してください。",
    );
    expect(own("service_changed")).toBe(
      "ホストが使うサービスが変わったため、続きを作れません。新しく作ることはできます。",
    );
    for (const reason of ["service_unavailable", "no_service", "internal"] as const) {
      expect(own(reason)).toBe(why(reason));
    }
    // The one says nothing about the other.
    const onlySpeech = { speech_by_host: true, summary_by_host: false };
    const refused = { reason: "service_refused", again_at: null } as const;
    expect(reasonText(refused, "summary", both, onlySpeech)).toBe(why("service_refused", "summary"));
  });

  test("a day's limit says until when, as long as that is to come", () => {
    const now = at(2026, 12, 28, 21, 5);
    const limit = (again_at: number | null) => reasonText({ reason: "daily_limit", again_at }, "transcript", both, ofServer, now);
    const until = (when: string) =>
      `このサーバーで1日に作れる量に達しました。${when}を過ぎてから、もう一度お試しください。`;
    const over = "このサーバーで1日に作れる量に達したため、途中で止まりました。もう一度お試しください。";
    expect(limit(at(2026, 12, 28, 23, 0))).toBe(until("12月28日　23:00"));
    expect(limit(at(2026, 12, 29, 9, 0))).toBe(until("12月29日　9:00"));
    expect(limit(at(2027, 1, 1, 9, 0))).toBe(until("2027年1月1日　9:00"));
    for (const past of [now, at(2026, 12, 28, 9, 0), null]) expect(limit(past)).toBe(over);
    expect(wayOn.daily_limit).toBe("again");
  });
});

describe("what goes to a service", () => {
  test("everybody is told of those that are not this server's own", () => {
    expect(toldSentence(both)).toBe(
      "録画した音声、発言の文章、参加者の名前、ミーティングの名前は、発言録と要約を作るために、外部のサービス（ElevenLabs、Anthropic）へ送られることがあります。",
    );
    const onlySpeech =
      "録画した音声、参加者の名前、ミーティングの名前は、発言録を作るために、外部のサービス（ElevenLabs）へ送られることがあります。";
    expect(toldSentence({ speech, summary: null })).toBe(onlySpeech);
    expect(toldSentence({ speech, summary: here(summary) })).toBe(onlySpeech);
    expect(toldSentence({ speech: here(speech), summary })).toBe(
      "発言の文章、参加者の名前、ミーティングの名前は、要約を作るために、外部のサービス（Anthropic）へ送られることがあります。",
    );
    for (const nothing of [null, { speech: here(speech), summary: null }, { speech: here(speech), summary: here(summary) }]) {
      expect(toldSentence(nothing)).toBeNull();
    }
  });

  test("the metadata of the room names them", () => {
    const metadata: RoomMetadata = {
      recording: { status: "idle" },
      recording_access: "hosts",
      guest_entry: "ask",
      text_services: both,
    };
    expect(textServices(JSON.stringify(metadata))).toEqual(both);
    expect(textServices(JSON.stringify({ ...metadata, text_services: null }))).toBeNull();
    for (const old of ["", "{", "null", "{}", '{"text_services":{}}']) expect(textServices(old)).toBeNull();
  });

  test("whoever makes a transcript reads where the audio and the lines go", () => {
    expect(speechUse(both)).toBe(
      "話している部分の音声と、参加者の名前、ミーティングの名前、下の欄に書いた名前や用語を、ElevenLabsへ送ります。",
    );
    expect(speechUse({ speech: here(speech), summary })).toBe("このサーバーの中で文章にします。");
    expect(summaryUse(both)).toBe(
      "発言の文章と、参加者の名前、ミーティングの名前、名前や用語を、Anthropicへ送ります。",
    );
    expect(summaryUse({ speech, summary: here(summary) })).toBe("このサーバーの中で作ります。");
    expect(summaryUse({ speech, summary: null })).toBeNull();
  });

  test("and that not everybody was told, of each service by itself", () => {
    const told = (told_speech: boolean, told_summary: boolean): Pick<RecordingTexts, "told_speech" | "told_summary"> => ({
      told_speech,
      told_summary,
    });
    expect(speechUntold(told(false, true), both)).toBe(transcriptText.ask.untold);
    expect(speechUntold(told(true, false), both)).toBeNull();
    expect(linesUntold(told(true, false), both)).toBe(summaryText.untold);
    expect(linesUntold(told(false, true), both)).toBeNull();
    // Nothing leaves this server, so there is nothing to tell.
    const own = { speech: here(speech), summary: here(summary) };
    expect([speechUntold(told(false, false), own), linesUntold(told(false, false), own)]).toEqual([null, null]);
    expect(linesUntold(told(false, false), { speech, summary: null })).toBeNull();
  });
});

test("the file has the times of the clock here", () => {
  const moment = at(2026, 12, 28, 21, 5);
  const utc = Date.UTC(2026, 11, 28, 21, 5);
  expect(utcOffset(moment)).toBe((utc - moment) / 60_000);
});
