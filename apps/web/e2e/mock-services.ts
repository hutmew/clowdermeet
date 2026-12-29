// Which services make the texts of recordings at the mock server: what an administrator has saved for everybody, and what
// each account has saved for its own meetings. The rules are those of crates/server/src/transcripts/choosing.rs. No
// service is asked for anything, and the texts themselves only know the two of `MockServer.useServices`.
import type {
  KeyTest,
  KeyTestResult,
  NewSpeech,
  NewSummary,
  SavedSpeech,
  SavedSummary,
  ServiceSettings,
  SpeechChange,
  SpeechService,
  SummaryChange,
  SummaryService,
  TextServices,
} from "../src/generated/protocol";
import { isKey, isModel, isResource, speechNames, summaryNames } from "../src/logic/services";
import { Refusal, type StoredAccount } from "./mock-accounts";

type Saved = { speech: SavedSpeech | null; summary: SavedSummary | null };
type Kind = keyof Saved;

const usualModels: Record<SummaryService, string> = {
  anthropic: "claude-opus-5-6",
  openai: "gpt-6.2-sol",
  google: "gemini-helium",
};

const idOf = <T extends string>(names: Record<T, string>, name?: string) =>
  (Object.entries(names) as [T, string][]).find(([, one]) => one === name)?.[0];

/** By which a key or a model shows whose it is, if it does. */
const ownerOf = (word: string): SummaryService | null => {
  if (/^(sk-ant-|claude-)/.test(word)) return "anthropic";
  if (/^(sk-|gpt-)/.test(word)) return "openai";
  return /^(AIza|gemini-)/.test(word) ? "google" : null;
};

export class MockServices {
  private readonly saved = new Map<StoredAccount | null, Saved>();
  /** What the service says to the next keys that are tried. */
  answer: KeyTestResult = "works";
  /** The file with the secret is something else, so no key can be kept. */
  secretUnreadable = false;
  /** Every key that has come here, by the last one for each kind. Only a test sees them. */
  readonly keys: Partial<Record<Kind, string>> = {};

  /** `env` is what `.env` sets, if it sets anything. */
  constructor(private readonly env: () => TextServices | null) {}

  /** The owner is null for the whole server. */
  private of(owner: StoredAccount | null): Saved {
    const saved = this.saved.get(owner) ?? { speech: null, summary: null };
    this.saved.set(owner, saved);
    return saved;
  }

  settings(owner: StoredAccount | null): ServiceSettings {
    const { speech, summary } = this.of(owner);
    const env = this.env();
    const all = this.of(null);
    const inEnv = { speech: idOf(speechNames, env?.speech.name), summary: idOf(summaryNames, env?.summary?.name) };
    const speechForAll: SpeechService | undefined = inEnv.speech ?? (owner ? all.speech?.service : undefined);
    const summaryForAll: SummaryService | undefined = inEnv.summary ?? (owner ? all.summary?.service : undefined);
    return {
      speech: {
        fixed: speechForAll ? { service: speechForAll, hours_per_day: owner ? null : 20 } : null,
        saved: speech,
      },
      summary: {
        fixed: summaryForAll
          ? {
              service: summaryForAll,
              model: owner ? null : usualModels[summaryForAll],
              tokens_per_day: owner ? null : 2_500_000,
            }
          : null,
        saved: summary,
      },
      ready: [speechForAll ?? speech?.ending, summaryForAll ?? summary?.ending].every(Boolean),
    };
  }

  /** `checkPassword` comes after everything that can be wrong with the setting itself. */
  change(
    owner: StoredAccount | null,
    kind: Kind,
    { setting }: SpeechChange | SummaryChange,
    checkPassword: () => void,
  ): ServiceSettings {
    const saved = this.of(owner);
    const next: Partial<Saved> =
      kind === "speech"
        ? { speech: setting && this.speech(owner, setting as NewSpeech) }
        : { summary: setting && this.summary(owner, setting as NewSummary) };
    if (setting && this.settings(owner)[kind].fixed) throw new Refusal("conflict");
    checkPassword();
    Object.assign(saved, next);
    return this.settings(owner);
  }

  private speech(owner: StoredAccount | null, { service, resource, key, hours_per_day }: NewSpeech): SavedSpeech {
    if ((service === "azure") !== (resource !== null)) throw new Refusal("invalid_request");
    if (resource !== null && !isResource(resource)) throw new Refusal("invalid_request");
    const before = this.of(owner).speech;
    const place = resource?.toLowerCase() ?? null;
    const isSame = before?.service === service && before.resource === place;
    const ending = this.ending("speech", service, key, isSame ? before.ending : null);
    return { service, resource: place, ending, hours_per_day: owner ? null : (hours_per_day ?? 20) };
  }

  private summary(owner: StoredAccount | null, { service, model, key, tokens_per_day }: NewSummary): SavedSummary {
    if (model !== null && !isModel(model)) throw new Refusal("invalid_request");
    const before = this.of(owner).summary;
    const ending = this.ending("summary", service, key, before?.service === service ? before.ending : null);
    const other = model === null ? null : ownerOf(model);
    return {
      service,
      model: model ?? usualModels[service],
      usual_model: model === null,
      model_of: other === service ? null : other,
      ending,
      tokens_per_day: owner ? null : (tokens_per_day ?? 2_500_000),
    };
  }

  private ending(kind: Kind, service: string, key: string | null, kept: string | null): string {
    if (key === null) {
      if (kept === null) throw new Refusal("invalid_request");
      return kept;
    }
    if (!isKey(key)) throw new Refusal("invalid_request");
    const other = ownerOf(key);
    if (other && other !== service) throw new Refusal("key_of_another");
    if (this.secretUnreadable) throw new Refusal("secret_unreadable");
    this.keys[kind] = key;
    return key.slice(-4);
  }

  /** The file with the secret is another one, so no key opens any more. */
  loseSecret() {
    for (const { speech, summary } of this.saved.values()) {
      if (speech) speech.ending = null;
      if (summary) summary.ending = null;
    }
  }

  try(owner: StoredAccount | null, kind: string | undefined): KeyTest {
    const saved = kind === "speech" || kind === "summary" ? this.of(owner)[kind] : null;
    if (!saved?.ending) throw new Refusal("not_found");
    return { result: this.answer };
  }

  /** With an account that is stopped its keys are gone. */
  forget(account: StoredAccount) {
    this.saved.delete(account);
  }
}
