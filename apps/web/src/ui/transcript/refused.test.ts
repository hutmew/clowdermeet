import { describe, expect, test } from "vitest";
import { ApiRequestError } from "../../api";
import type { MakingState, RecordingTexts, TextServices, Transcript } from "../../generated/protocol";
import { textFailureMessage, tooOftenNoMail, transcriptText } from "../../logic/messages";
import { areSame, whatHasChanged, whyRefused } from "./refused";

const services: TextServices = {
  speech: { name: "ElevenLabs", outside: true },
  summary: { name: "Anthropic", outside: true },
};
const others: TextServices = { ...services, speech: { name: "Microsoft Azure", outside: true } };
const { ask } = transcriptText;

const complete = (making: { whole: boolean; state: MakingState } | null = null) =>
  ({ status: "complete", lines: 3, has_holes: false, may_fill: false, making }) as const;

const now = (texts: Partial<RecordingTexts>, text_services: TextServices | null = services) =>
  ({
    recording: { texts: { transcript: { status: "none" }, summary: { status: "none" }, ...texts } },
    text_services,
  }) as Transcript;

describe("what a refusal means", () => {
  test("somebody else has begun the same", () => {
    const working = { status: "working", percent: 4 } as const;
    const begun = { text: ask.others, isBegun: true };
    expect(whatHasChanged(now({ transcript: { status: "waiting" } }), services, "first")).toMatchObject(begun);
    // The first one of somebody else is there already.
    expect(whatHasChanged(now({ transcript: complete() }), services, "first")).toMatchObject(begun);
    const again = now({ transcript: complete({ whole: false, state: working }) });
    expect(whatHasChanged(again, services, "again")).toMatchObject(begun);
    expect(whatHasChanged(now({ transcript: working }), services, "again")).toMatchObject(begun);
    const summary = now({ transcript: complete(), summary: { status: "working" } });
    expect(whatHasChanged(summary, services, "summary")).toMatchObject(begun);
  });

  test("missing parts are no reason against a summary, and a whole new transcript is one", () => {
    const making = (whole: boolean) => now({ transcript: complete({ whole, state: { status: "waiting" } }) }, others);
    expect(whatHasChanged(making(false), services, "summary").text).toBe(ask.otherServices);
    expect(whatHasChanged(making(true), services, "summary").text).toBe(ask.others);
  });

  test("the services are others, or there are none any more", () => {
    const there = { transcript: complete() };
    expect(whatHasChanged(now(there, others), services, "again").text).toBe(ask.otherServices);
    expect(whatHasChanged(now(there, null), services, "again").text).toBe(textFailureMessage.no_speech_service);
    const onlySpeech = { ...services, summary: null };
    expect(whatHasChanged(now(there, onlySpeech), services, "summary").text).toBe(textFailureMessage.no_summary_service);
    expect(whatHasChanged(now(there, onlySpeech), services, "again").text).toBe(ask.otherServices);
    // Nothing of what the client knows of has changed.
    expect(whatHasChanged(now(there), services, "again").text).toMatch(/^今はこの操作ができません。/);
  });

  test("the server is only asked if it can say more", async () => {
    let asked = 0;
    const why = (failure: ApiRequestError["failure"]) =>
      whyRefused(new ApiRequestError(failure), services, "again", async () => {
        asked++;
        return now({ transcript: complete() }, others);
      });
    const hour = await why({ kind: "api", code: "too_often", waitSeconds: 1800 });
    expect(hour.text).toBe(tooOftenNoMail.hour);
    expect((await why({ kind: "unreachable" })).text).toMatch(/^サーバーに接続できません。/);
    expect(asked).toBe(0);
    expect((await why({ kind: "api", code: "conflict" })).text).toBe(ask.otherServices);
    expect(asked).toBe(1);
  });

  test("the services are the same only with the same names, and if the same leaves this server", () => {
    expect(areSame(services, structuredClone(services))).toBe(true);
    expect(areSame(services, { ...services, speech: { ...services.speech, outside: false } })).toBe(false);
    expect(areSame(services, { ...services, summary: null })).toBe(false);
    expect(areSame(services, null)).toBe(false);
  });
});
