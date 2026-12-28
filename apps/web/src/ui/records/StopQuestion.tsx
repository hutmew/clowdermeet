import type { RecordingTexts } from "../../generated/protocol";
import { transcriptText } from "../../logic/messages";
import { Question } from "../parts/Question";

/** What is lost if the transcript that is being made is stopped: the first one, or a new one beside it. */
export type Loss = "first" | "again";

/** Null if nothing is being made, and for missing parts: there everything that is written stays. */
export function lossByStopping({ transcript }: Pick<RecordingTexts, "transcript">): Loss | null {
  if (transcript.status === "waiting" || transcript.status === "working") return "first";
  if (transcript.status !== "complete") return null;
  const { making } = transcript;
  return making?.whole && making.state.status !== "failed" ? "again" : null;
}

type Props = {
  loss: Loss;
  busy: boolean;
  problem: string | null;
  onConfirm: () => void;
  onCancel: () => void;
};

/** Asks before a transcript that is being made is stopped. */
export function StopQuestion({ loss, ...question }: Props) {
  const { stopFirst, stopAgain, cancel } = transcriptText;
  const { question: title, confirm } = loss === "first" ? stopFirst : stopAgain;
  return (
    <Question title={title} confirm={confirm} cancel={cancel} {...question}>
      <p className="stopping">{loss === "first" ? stopFirst.text : stopFirst.text + stopAgain.text}</p>
    </Question>
  );
}
