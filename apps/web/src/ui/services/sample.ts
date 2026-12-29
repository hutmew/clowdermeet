import type { SavedSpeech, SavedSummary, ServiceSettings } from "../../generated/protocol";

// For the gallery and the tests only: what can be set for the texts of recordings.

export const speech = (more: Partial<SavedSpeech> = {}): SavedSpeech => ({
  service: "elevenlabs",
  resource: null,
  ending: "7f3a",
  hours_per_day: null,
  ...more,
});

export const summary = (more: Partial<SavedSummary> = {}): SavedSummary => ({
  service: "anthropic",
  model: "claude-opus-5-6",
  usual_model: true,
  model_of: null,
  ending: "Q2w8",
  tokens_per_day: null,
  ...more,
});

export const azure = speech({ service: "azure", resource: "meetings-speech", ending: "09bc" });

export const nothingSet: ServiceSettings = {
  speech: { fixed: null, saved: null },
  summary: { fixed: null, saved: null },
  ready: false,
};

export const bothSaved: ServiceSettings = {
  speech: { fixed: null, saved: speech() },
  summary: { fixed: null, saved: summary() },
  ready: true,
};

/** As administrators see them, with the limits of a day. */
export const forEverybody: ServiceSettings = {
  speech: { fixed: null, saved: { ...azure, hours_per_day: 20 } },
  summary: { fixed: null, saved: summary({ tokens_per_day: 2_500_000 }) },
  ready: true,
};

/** Speech is in `.env`, and summaries were saved on the page. */
export const speechInEnv: ServiceSettings = {
  speech: { fixed: { service: "elevenlabs", hours_per_day: 20 }, saved: { ...azure, hours_per_day: 5 } },
  summary: forEverybody.summary,
  ready: true,
};

/** An account whose server has speech for everybody. What it had saved before stays. */
export const speechFixed: ServiceSettings = {
  speech: { fixed: { service: "azure", hours_per_day: null }, saved: speech() },
  summary: { fixed: null, saved: null },
  ready: false,
};
