import type { FormEvent } from "react";
import type { RecordingTexts, TextServices } from "../../generated/protocol";
import { transcriptText } from "../../logic/messages";
import { linesUntold, maxTermsLetters, speechUntold, speechUse, summaryUse } from "../../logic/transcript";
import { useFormFocus } from "../hooks";
import { Button } from "../parts/Button";
import { Dialog } from "../parts/Dialog";
import { TextArea } from "../parts/Field";
import { Notice } from "../parts/Notice";
import { Tick } from "../parts/Tick";

type Props = {
  /** Those that it names. */
  services: TextServices;
  texts: Pick<RecordingTexts, "told_speech" | "told_summary">;
  /** In place of a transcript that is there. */
  replaces: boolean;
  /** One in each line. Null until it is known what the meeting has kept, which would be lost otherwise. */
  terms: string | null;
  onTerms: (terms: string) => void;
  /** What is wrong with them. */
  wrong: string | null;
  /** Another object for each time that somebody has tried, which brings the focus back to the field. */
  tried: object | null;
  /** Whether a summary follows. */
  summary: boolean;
  onSummary: (summary: boolean) => void;
  /** On its way. */
  busy: boolean;
  /** Why it did not work. */
  problem: string | null;
  onSubmit: () => void;
  onClose: () => void;
  onLostFocus?: () => void;
};

/** The dialog before a transcript is made: what goes where, names and special words, and whether a summary follows. */
export function AskView(props: Props) {
  const { services, texts, replaces, terms, onTerms, wrong, tried, summary, onSummary, busy, problem } = props;
  const { onSubmit, onClose, onLostFocus } = props;
  const { ask, makeIt, makeAgainIt, cancel, goesOn } = transcriptText;
  const form = useFormFocus(wrong && tried);
  const untold = speechUntold(texts, services);
  const linesToo = summary && !untold ? linesUntold(texts, services) : null;
  const use = summaryUse(services);
  function submit(event: FormEvent) {
    event.preventDefault();
    if (!busy) onSubmit();
  }
  return (
    <Dialog
      title={replaces ? transcriptText.makeAgain : transcriptText.make}
      onClose={onClose}
      onLostFocus={onLostFocus}
      staysOpen
    >
      <form ref={form} className="parts" onSubmit={submit} noValidate>
        <div className="said">
          <p>{ask.about + speechUse(services)}</p>
          {untold && <Notice>{untold}</Notice>}
          {replaces && <Notice>{ask.replaces}</Notice>}
        </div>
        <TextArea
          label={ask.terms}
          hint={ask.termsHint}
          problem={wrong}
          value={terms ?? ""}
          disabled={terms === null}
          maxLength={maxTermsLetters}
          onChange={(event) => onTerms(event.target.value)}
        />
        {use && (
          <div className="summary-too">
            <Tick checked={summary} onChange={onSummary} hint={use}>
              {ask.summaryToo}
            </Tick>
            {linesToo && <Notice>{linesToo}</Notice>}
          </div>
        )}
        <p className="helper">{goesOn}</p>
        {problem && <Notice problem>{problem}</Notice>}
        {/* Not always in sight: in a low window whoever comes to them has passed what is sent, and to whom. */}
        <div className="flex">
          <Button type="submit" className="btn primary wide" aria-disabled={busy || undefined}>
            {replaces ? makeAgainIt : makeIt}
          </Button>
          <Button className="btn wide" onClick={onClose}>
            {cancel}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
