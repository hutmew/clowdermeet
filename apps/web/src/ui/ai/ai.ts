import type { VideoHandle } from "../../media";

/** What the design calls it. */
export const aiName = "ナギ";

/** It has raised its hand, speaks, listens, or somebody has stopped it. */
export type AiState = "hand" | "talk" | "listen" | "stopped";

/** The AI as somebody in the call. */
export type AiParticipant = {
  state: AiState;
  /** What it would like to talk about, or what it is saying. */
  text?: string;
};

type Somebody = { name: string; video?: VideoHandle | null };

export type AiNotes = {
  /** When it was written, in words. */
  updated: string;
  summary: string;
  decisions: string[];
  tasks: { id: string; text: string; who: Somebody; done: boolean }[];
};

/** Something that was said. */
export type Line = {
  id: string;
  who: "ai" | Somebody;
  time: string;
  text: string;
  /** The part of the text that has become a decision. */
  mark?: string;
  /** The person is still speaking. */
  live?: boolean;
  /** The AI was stopped before the end. */
  stopped?: boolean;
};

export type CaptionText = { who: "ai" | { name: string }; text: string };

export type Answer = { question: string; text: string };

export type AiActions = {
  allow: () => void;
  dismiss: () => void;
  silence: () => void;
  /** Lets it raise its hand and speak again. */
  release: () => void;
  /** To speak without a question in writing. */
  ask: () => void;
  question: (text: string) => void;
  toggleTask: (id: string) => void;
};

/**
 * All that the AI adds to a call. The app has none of it yet, so in a real call this is absent, and with it every
 * card, tab and button about it. A part that is missing here has no button either.
 */
export type AiRoom = {
  participant?: AiParticipant;
  notes?: AiNotes;
  transcript?: Line[];
  /** Null while there is nothing to read. */
  caption?: CaptionText | null;
  answer?: Answer | null;
  actions: AiActions;
};
