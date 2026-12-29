import { expect, test } from "vitest";
import type { ServiceSettings } from "../generated/protocol";
import { azure, bothSaved, forEverybody, nothingSet, speechFixed, summary } from "../ui/services/sample";
import { servicesText } from "./messages";
import {
  draftOf,
  draftProblem,
  isHalfSet,
  isKey,
  isModel,
  isResource,
  keptKey,
  newSpeech,
  newSummary,
  settingOf,
  triedText,
  type ServiceDraft,
} from "./services";

const key = "sk_0123456789abcdef";
const draft = (more: Partial<ServiceDraft>): ServiceDraft => ({
  service: "elevenlabs",
  resource: "",
  model: "",
  key,
  perDay: "",
  ...more,
});

test("a resource, a key and a model are what the server takes", () => {
  for (const name of ["my-resource", "Speech01", "ab", "a".repeat(64)]) expect(isResource(name), name).toBe(true);
  for (const name of ["", "a", "-ab", "ab-", "name.example", "a b", "a_b", "リソース", "a".repeat(65)]) {
    expect(isResource(name), name).toBe(false);
  }
  expect(isKey("sk_0123456789abc")).toBe(true);
  expect(isKey("a".repeat(512))).toBe(true);
  for (const wrong of ["", "sk_0123456789ab", "sk_0123456 789abc", "sk_0123456789abcキー", "a".repeat(513)]) {
    expect(isKey(wrong), wrong).toBe(false);
  }
  expect(isModel("claude-opus-5-6")).toBe(true);
  for (const wrong of ["", "two words", "モデル", "a".repeat(101)]) expect(isModel(wrong), wrong).toBe(false);
});

test("a page says which service is set, and of its key only the end", () => {
  expect(settingOf(nothingSet, "speech")).toEqual({ fixed: null, saved: null });
  expect(settingOf(forEverybody, "speech").saved).toEqual({
    service: "Microsoft Azure",
    details: ["API キーの末尾 09bc", "リソース meetings-speech", "1日20時間まで"],
    lost: false,
    modelOf: null,
  });
  expect(settingOf(forEverybody, "summary").saved?.details).toEqual([
    "API キーの末尾 Q2w8", "モデル claude-opus-5-6", "1日2,500,000トークンまで",
  ]);
  const other = { fixed: null, saved: summary({ model_of: "openai", ending: null }) };
  expect(settingOf({ ...nothingSet, summary: other }, "summary").saved).toMatchObject({ lost: true, modelOf: "OpenAI" });
  // What is set for everybody has a name and nothing else.
  expect(settingOf(speechFixed, "speech")).toMatchObject({
    fixed: { service: "Microsoft Azure", details: [] },
    saved: { service: "ElevenLabs" },
  });
});

test("a page says so as long as only one of the two is set", () => {
  const onlySpeech = { ...nothingSet, speech: bothSaved.speech };
  for (const settings of [onlySpeech, speechFixed]) expect(isHalfSet(settings)).toBe(true);
  for (const settings of [nothingSet, bothSaved, forEverybody]) expect(isHalfSet(settings)).toBe(false);
  // An operator can leave the summaries out.
  expect(isHalfSet({ ...onlySpeech, ready: true })).toBe(false);
  // Both are set, and one does not open. That stands beside it.
  const lost = { fixed: null, saved: summary({ ending: null }) };
  expect(isHalfSet({ ...onlySpeech, summary: lost })).toBe(false);
});

test("the form begins with what is saved, without the key", () => {
  expect(draftOf(nothingSet, "summary")).toEqual(draft({ service: "anthropic", key: "" }));
  expect(draftOf(forEverybody, "speech")).toEqual(
    draft({ service: "azure", resource: "meetings-speech", key: "", perDay: "20" }),
  );
  // The usual model is the usual one again after another release, so it is not written down.
  expect(draftOf(forEverybody, "summary").model).toBe("");
  const chosen = { fixed: null, saved: summary({ model: "claude-sonnet-5-6", usual_model: false }) };
  expect(draftOf({ ...nothingSet, summary: chosen }, "summary").model).toBe("claude-sonnet-5-6");
});

test("a key stays only with the same service and the same resource", () => {
  expect(keptKey(nothingSet, "speech", draft({}))).toBeNull();
  expect(keptKey(bothSaved, "speech", draft({}))).toBe("7f3a");
  expect(keptKey(bothSaved, "speech", draft({ service: "azure", resource: "meetings-speech" }))).toBeNull();
  expect(keptKey(forEverybody, "speech", draft({ service: "azure", resource: " Meetings-Speech " }))).toBe("09bc");
  expect(keptKey(forEverybody, "speech", draft({ service: "azure", resource: "another" }))).toBeNull();
  expect(keptKey(bothSaved, "summary", draft({ service: "openai" }))).toBeNull();
  const lost: ServiceSettings = { ...nothingSet, speech: { fixed: null, saved: { ...azure, ending: null } } };
  expect(keptKey(lost, "speech", draft({ service: "azure", resource: "meetings-speech" }))).toBeNull();
});

test("the first field that is wrong is named, and never what stands in it", () => {
  expect(draftProblem(draft({ key: ` ${key} ` }), false)).toBeNull();
  expect(draftProblem(draft({ key: "" }), false)).toBeNull();
  expect(draftProblem(draft({ service: "azure", resource: "name.example", key: "short" }), false)).toEqual({
    at: "resource",
    text: servicesText.wrongResource,
  });
  // Whatever stood there before another service was chosen does not matter.
  expect(draftProblem(draft({ resource: "name.example" }), false)).toBeNull();
  expect(draftProblem(draft({ key: "short" }), false)?.at).toBe("key");
  expect(draftProblem(draft({ service: "openai", model: "two words" }), false)?.at).toBe("model");
  for (const perDay of ["", "1", "1000", "1,000", " 20 "]) {
    expect(draftProblem(draft({ perDay }), true), perDay).toBeNull();
  }
  for (const perDay of ["0", "1001", "2.5", "-1", "20時間", "1,0"]) {
    expect(draftProblem(draft({ perDay }), true)?.text, perDay).toBe(servicesText.wrongHours);
  }
  for (const perDay of ["999999", "1000000001"]) {
    expect(draftProblem(draft({ service: "google", perDay }), true)?.text, perDay).toBe(servicesText.wrongTokens);
  }
  // An account has no such field.
  expect(draftProblem(draft({ perDay: "0" }), false)).toBeNull();
});

test("what is not typed goes to the server as nothing", () => {
  expect(newSpeech(draft({ key: ` ${key}`, resource: "left" }), true)).toEqual({
    service: "elevenlabs",
    resource: null,
    key,
    hours_per_day: null,
  });
  expect(newSpeech(draft({ service: "azure", resource: " meetings ", key: "", perDay: "1,000" }), true)).toEqual({
    service: "azure",
    resource: "meetings",
    key: null,
    hours_per_day: 1000,
  });
  expect(newSpeech(draft({ perDay: "5" }), false).hours_per_day).toBeNull();
  expect(newSummary(draft({ service: "google", model: " gemini-helium " }), false)).toEqual({
    service: "google",
    model: "gemini-helium",
    key,
    tokens_per_day: null,
  });
});

test("only a key that works is no problem", () => {
  expect(triedText("works", "speech", "ElevenLabs").problem).toBeFalsy();
  for (const result of ["refused", "used_up", "unanswered"] as const) {
    expect(triedText(result, "summary", "OpenAI"), result).toMatchObject({ problem: true });
  }
  expect(triedText("refused", "speech", "ElevenLabs").text).not.toContain("モデル");
  expect(triedText("unanswered", "speech", "Microsoft Azure").text).toContain("リソースの名前");
  expect(triedText("unanswered", "speech", "ElevenLabs").text).not.toContain("リソース");
});
