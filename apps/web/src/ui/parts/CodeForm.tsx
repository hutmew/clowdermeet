import type { FormEvent, ReactNode } from "react";
import { codeText } from "../../logic/messages";
import { useFormFocus } from "../hooks";
import { Button, SubmitButton } from "./Button";
import { Field, refuseBlank } from "./Field";
import { Notice } from "./Notice";

/** What `useCode` makes. */
export type CodeState = {
  code: string;
  onCode: (code: string) => void;
  /** It is being looked at. */
  busy: boolean;
  /** Why it did not work. Made anew for each try, so the focus comes back also when the same thing is wrong once more. */
  problem: { text: string } | null;
  /** Another one has just been sent. */
  sentAgain: boolean;
  /** Not in the first minute after a mail, nor while one is on its way. */
  mayAgain: boolean;
  onAgain: () => void;
  onSend: () => void;
};

type Props = CodeState & {
  /** On a page, or in a dialog. */
  className: "fields" | "parts";
  /** The word for going on with the code. */
  confirm: string;
  /** The way back. */
  other: { label: string; onSelect: () => void };
  /** Above the field in a dialog. A page has its text in the `Landing`. */
  children?: ReactNode;
};

/** The code from the mail: the second step of registering, of a forgotten password, and of another address. */
export function CodeForm({ className, confirm, other, children, ...state }: Props) {
  const { code, onCode, busy, problem, sentAgain, mayAgain, onAgain, onSend } = state;
  // The field is where to go on with a new code too.
  const form = useFormFocus(problem ?? (sentAgain ? codeText.sentAgain : null));

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!busy && !refuseBlank(event.currentTarget)) onSend();
  }

  return (
    <form ref={form} className={className} onSubmit={submit} noValidate>
      {children}
      <Field
        label={codeText.field}
        value={code}
        onChange={(e) => onCode(e.target.value)}
        inputMode="numeric"
        autoComplete="one-time-code"
        aria-invalid={problem ? true : undefined}
        required
      />
      {problem && <Notice problem>{problem.text}</Notice>}
      {sentAgain && <Notice>{codeText.sentAgain}</Notice>}
      <SubmitButton busy={busy && codeText.checking}>{confirm}</SubmitButton>
      <p className="helper">{codeText.notThere}</p>
      <div className="flex choices">
        <Button className="plain" aria-disabled={!mayAgain || undefined} onClick={() => mayAgain && onAgain()}>
          {codeText.sendAgain}
        </Button>
        <Button className="plain" onClick={other.onSelect}>
          {other.label}
        </Button>
      </div>
    </form>
  );
}
