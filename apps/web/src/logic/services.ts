import type { KeyTestResult, ServiceSettings, SpeechService, SummaryService } from "../generated/protocol";
import type { ServiceKind } from "../api";
import { servicesText } from "./messages";

// The services that make the texts of recordings. The rules are those of crates/protocol/src/services.rs, which the
// server goes by. They are here too, so that whoever types something reads at once which field is wrong.

export const speechNames: Record<SpeechService, string> = { elevenlabs: "ElevenLabs", azure: "Microsoft Azure" };
export const summaryNames: Record<SummaryService, string> = { anthropic: "Anthropic", openai: "OpenAI", google: "Google" };

const names: Record<string, string> = { ...speechNames, ...summaryNames };

const maxHours = 1_000;
const [minTokens, maxTokens] = [1_000_000, 1_000_000_000];

/** The name of a resource of Azure. */
export const isResource = (name: string) => /^[a-z0-9][a-z0-9-]{0,62}[a-z0-9]$/i.test(name);

export const isKey = (key: string) => /^[\x21-\x7e]{16,512}$/.test(key);

export const isModel = (model: string) => /^[\x21-\x7e]{1,100}$/.test(model);

/** One part of a setting, whichever of the two it is: what there is to read about it. */
export type Shown = {
  service: string;
  /** What else is known of it, such as the end of the key. */
  details: string[];
};

/** Something saved, with what there is to do about it. */
export type SavedOne = Shown & {
  /** The key does not open any more. */
  lost: boolean;
  /** The model is called like those of this other service. */
  modelOf: string | null;
};

export type KindSetting = {
  /** What counts in place of `saved`, which is not used then. */
  fixed: Shown | null;
  saved: SavedOne | null;
};

const withCommas = (count: number) => count.toLocaleString("ja-JP");

const isThere = <T>(value: T | null | false): value is T => value !== null && value !== false;

/** Of any of the four. What does not belong to one is not there. */
type Known = {
  ending?: string | null;
  resource?: string | null;
  model?: string | null;
  hours_per_day?: number | null;
  tokens_per_day?: number | null;
};

const detailsOf = (one: Known) =>
  [
    one.ending != null && servicesText.ending(one.ending),
    one.resource != null && servicesText.resourceName(one.resource),
    one.model != null && servicesText.modelName(one.model),
    one.hours_per_day != null && servicesText.hoursPerDay(withCommas(one.hours_per_day)),
    one.tokens_per_day != null && servicesText.tokensPerDay(withCommas(one.tokens_per_day)),
  ].filter(isThere);

/** What a page says about one of the two. */
export function settingOf(settings: ServiceSettings, kind: ServiceKind): KindSetting {
  const { fixed, saved }: ServiceSettings["speech"] | ServiceSettings["summary"] = settings[kind];
  const modelOf = saved && "model_of" in saved ? saved.model_of : null;
  return {
    fixed: fixed && { service: names[fixed.service]!, details: detailsOf(fixed) },
    saved: saved && {
      service: names[saved.service]!,
      details: detailsOf(saved),
      lost: saved.ending === null,
      modelOf: modelOf && names[modelOf]!,
    },
  };
}

/** Whether something is still missing, and which of the two shows it. A key that does not open says so itself. */
export function isHalfSet({ ready, speech, summary }: ServiceSettings): boolean {
  const isSet = ({ fixed, saved }: { fixed: unknown; saved: unknown }) => fixed !== null || saved !== null;
  return !ready && isSet(speech) !== isSet(summary);
}

/** What stands in the form for one of the two services. */
export type ServiceDraft = {
  service: SpeechService | SummaryService;
  resource: string;
  model: string;
  key: string;
  /** Hours or tokens. */
  perDay: string;
};

export type ServiceField = "resource" | "model" | "key" | "perDay" | "password";
export type ServiceProblem = { text: string; at?: ServiceField };

/** The form for what is saved, or for the first service. The key never comes back, so its field is empty. */
export function draftOf(settings: ServiceSettings, kind: ServiceKind): ServiceDraft {
  const empty = { resource: "", model: "", key: "", perDay: "" };
  if (kind === "speech") {
    const { saved } = settings.speech;
    const perDay = `${saved?.hours_per_day ?? ""}`;
    return { ...empty, service: saved?.service ?? "elevenlabs", resource: saved?.resource ?? "", perDay };
  }
  const { saved } = settings.summary;
  const model = saved && !saved.usual_model ? saved.model : "";
  return { ...empty, service: saved?.service ?? "anthropic", model, perDay: `${saved?.tokens_per_day ?? ""}` };
}

/**
 * The end of the key that stays if none is typed. Null if there is none that could: a key goes with one service, and
 * with one resource of Azure.
 */
export function keptKey(settings: ServiceSettings, kind: ServiceKind, draft: ServiceDraft): string | null {
  const { saved } = settings[kind];
  if (!saved || saved.service !== draft.service) return null;
  const resource = "resource" in saved ? saved.resource : null;
  const typed = draft.service === "azure" ? draft.resource.trim().toLowerCase() : null;
  return resource === typed ? saved.ending : null;
}

/**
 * Null if the server can take it. A key can only be blank here if another one is kept. `shared` is for the whole server,
 * which alone has a limit of a day.
 */
export function draftProblem(draft: ServiceDraft, shared: boolean): ServiceProblem | null {
  const { service, resource, model, key, perDay } = withoutSpaces(draft);
  if (service === "azure" && !isResource(resource)) return { at: "resource", text: servicesText.wrongResource };
  if (model && !isModel(model)) return { at: "model", text: servicesText.wrongModel };
  if (key && !isKey(key)) return { at: "key", text: servicesText.wrongKey };
  if (!shared || !perDay) return null;
  const isSpeech = service in speechNames;
  const [least, most] = isSpeech ? [1, maxHours] : [minTokens, maxTokens];
  const count = countOf(perDay);
  if (count !== null && count >= least && count <= most) return null;
  return { at: "perDay", text: isSpeech ? servicesText.wrongHours : servicesText.wrongTokens };
}

/** People write commas in long numbers. */
const countOf = (typed: string) => (/^\d{1,3}(,?\d{3})*$|^\d+$/.test(typed) ? Number(typed.replaceAll(",", "")) : null);

const withoutSpaces = ({ service, ...typed }: ServiceDraft): ServiceDraft => ({
  service,
  resource: typed.resource.trim(),
  model: typed.model.trim(),
  key: typed.key.trim(),
  perDay: typed.perDay.trim(),
});

/** What goes to the server, once `draftProblem` has nothing to say. Nothing typed means the usual one. */
export function newSpeech(draft: ServiceDraft, shared: boolean) {
  const { service, resource, key, perDay } = withoutSpaces(draft);
  return {
    service: service as SpeechService,
    resource: service === "azure" ? resource : null,
    key: key || null,
    hours_per_day: shared && perDay ? countOf(perDay) : null,
  };
}

export function newSummary(draft: ServiceDraft, shared: boolean) {
  const { service, model, key, perDay } = withoutSpaces(draft);
  return {
    service: service as SummaryService,
    model: model || null,
    key: key || null,
    tokens_per_day: shared && perDay ? countOf(perDay) : null,
  };
}

export type Tried = { text: string; problem?: boolean };

/** What a page says after a key was tried. */
export function triedText(result: KeyTestResult, kind: ServiceKind, service: string): Tried {
  switch (result) {
    case "works":
      return { text: servicesText.works(service) };
    case "refused":
      return { text: servicesText[kind === "speech" ? "refusedSpeech" : "refusedSummary"](service), problem: true };
    case "used_up":
      return { text: servicesText.usedUp(service), problem: true };
    case "unanswered": {
      // A resource that is not there does not answer.
      const hasResource = service === speechNames.azure;
      return { text: servicesText[hasResource ? "unansweredResource" : "unanswered"](service), problem: true };
    }
  }
}
