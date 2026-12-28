import { codeOf, toApiFailure } from "../../api";
import type { TextServices, Transcript } from "../../generated/protocol";
import { apiMessage, textFailureMessage, tooOftenNoMail, transcriptText } from "../../logic/messages";
import { waitOf } from "../../logic/proof";

/** What somebody wants to have made: a transcript where there is none, more of one or another one, or a summary. */
export type Wanted = "first" | "again" | "summary";

export type Refusal = {
  text: string;
  /** As it is by now, if the server was asked. */
  now?: Transcript;
  /** Somebody else has begun it. */
  isBegun?: boolean;
};

/** Whether both name the same receivers, and say the same about what leaves this server. */
export const areSame = (one: TextServices | null, other: TextServices | null) =>
  JSON.stringify([one?.speech, one?.summary].map(plain)) === JSON.stringify([other?.speech, other?.summary].map(plain));

const plain = (service: TextServices["summary"] | undefined) => (service ? [service.name, service.outside] : null);

/** Whether somebody else was quicker with the same, or with something that this would come between. */
function isBegun({ recording: { texts } }: Transcript, wanted: Wanted): boolean {
  const { transcript, summary } = texts;
  if (wanted === "first") return transcript.status !== "none";
  if (transcript.status === "waiting" || transcript.status === "working") return true;
  const making = transcript.status === "complete" ? transcript.making : null;
  const goesOn = making !== null && making.state.status !== "failed";
  return wanted === "summary" ? summary.status === "working" || (goesOn && making.whole) : goesOn;
}

/** What the server means with a 409, which it does not say. `shown` are the services that somebody has read. */
export function whatHasChanged(now: Transcript, shown: TextServices, wanted: Wanted): Refusal {
  const { others, otherServices } = transcriptText.ask;
  const services = now.text_services;
  if (isBegun(now, wanted)) return { text: others, now, isBegun: true };
  if (!services) return { text: textFailureMessage.no_speech_service, now };
  if (wanted === "summary" && !services.summary) return { text: textFailureMessage.no_summary_service, now };
  if (!areSame(services, shown)) return { text: otherServices, now };
  return { text: apiMessage({ kind: "api", code: "conflict" }), now };
}

/** Why nothing is being made after somebody has asked for it. `read` gets how it stands by now. */
export async function whyRefused(
  error: unknown,
  shown: TextServices,
  wanted: Wanted,
  read: () => Promise<Transcript>,
): Promise<Refusal> {
  const failure = toApiFailure(error);
  if (failure.kind === "api" && failure.code === "too_often") return { text: tooOftenNoMail[waitOf(failure.waitSeconds)] };
  if (codeOf(failure) !== "conflict") return { text: apiMessage(failure) };
  try {
    return whatHasChanged(await read(), shown, wanted);
  } catch (e) {
    return { text: apiMessage(toApiFailure(e)) };
  }
}
