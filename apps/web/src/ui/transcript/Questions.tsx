import type { RecordingTexts, TextServices } from "../../generated/protocol";
import { summaryText, transcriptText } from "../../logic/messages";
import { summaryUse } from "../../logic/transcript";
import { Question } from "../parts/Question";
import { Untold } from "./SummaryView";

type Props = {
  busy: boolean;
  problem: string | null;
  onConfirm: () => void;
  onCancel: () => void;
  onLostFocus?: () => void;
};

/** Before a transcript is deleted, with its summary and with whatever is being made. */
export function DeleteQuestion({ canMakeAgain, ...question }: Props & { canMakeAgain: boolean }) {
  const { question: title, text, canMakeAgain: again, confirm } = transcriptText.delete;
  return (
    <Question title={title} confirm={confirm} {...question}>
      <p>{canMakeAgain ? text + again : text}</p>
    </Question>
  );
}

type AgainProps = Props & { texts: Pick<RecordingTexts, "told_speech" | "told_summary">; services: TextServices };

/** Before another summary takes the place of the one that is there. */
export function SummaryAgainQuestion({ texts, services, ...question }: AgainProps) {
  const { question: title, replaces } = summaryText.again;
  return (
    <Question title={title} confirm={transcriptText.makeAgainIt} {...question}>
      <p>{summaryUse(services) + replaces}</p>
      <Untold {...{ texts, services }} />
    </Question>
  );
}

export function SummaryDeleteQuestion(question: Props) {
  const { question: title, text } = summaryText.delete;
  return (
    <Question title={title} confirm={transcriptText.delete.confirm} {...question}>
      <p>{text}</p>
    </Question>
  );
}
