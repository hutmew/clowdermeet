import type { FormEvent } from "react";
import { codeText, emailText, passwordText } from "../../logic/messages";
import { useFormFocus } from "../hooks";
import { SubmitButton } from "../parts/Button";
import { CodeForm, type CodeState } from "../parts/CodeForm";
import { EmailField, refuseBlank } from "../parts/Field";
import { Notice } from "../parts/Notice";
import { PasswordField } from "../parts/PasswordField";
import { ForgottenLink } from "./ForgottenLink";

export type EmailProblem = {
  text: string;
  /** The field that it is about, if it is one. */
  at?: "email" | "password";
};

type NewEmailProps = {
  /** The one that the account has. */
  ownEmail: string;
  /** Whether this server sends mail. Without it the new address counts at once. */
  mail: boolean;
  email: string;
  onEmail: (email: string) => void;
  password: string;
  onPassword: (password: string) => void;
  busy: boolean;
  problem: EmailProblem | null;
  onSend: () => void;
};

/** The first step to another address, in its dialog. */
export function NewEmailForm({ ownEmail, mail, email, onEmail, password, onPassword, ...state }: NewEmailProps) {
  const { busy, problem, onSend } = state;
  const form = useFormFocus(problem);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!busy && !refuseBlank(event.currentTarget)) onSend();
  }

  return (
    <form ref={form} className="parts" onSubmit={submit} noValidate>
      <EmailField
        label={emailText.field}
        hint={mail ? undefined : emailText.noMailHint}
        value={email}
        onChange={(e) => onEmail(e.target.value)}
        aria-invalid={problem?.at === "email" || undefined}
        required
      />
      {/* Tells a password manager whose password this is. */}
      <input type="text" autoComplete="username" value={ownEmail} readOnly hidden />
      <div className="field">
        <PasswordField
          label={passwordText.current}
          value={password}
          onChange={onPassword}
          autoComplete="current-password"
          invalid={problem?.at === "password"}
        />
        <ForgottenLink email={ownEmail} />
      </div>
      {problem && <Notice problem>{problem.text}</Notice>}
      <SubmitButton busy={busy && (mail ? codeText.sending : emailText.save)}>
        {mail ? codeText.send : emailText.save}
      </SubmitButton>
    </form>
  );
}

type EmailCodeProps = {
  /** Where the mail went. */
  email: string;
  /** The account has this address already, and only proves it. */
  own: boolean;
  code: CodeState;
  onCancel: () => void;
};

/** The second step, and the only one for the address that is there. */
export function EmailCodeForm({ email, own, code, onCancel }: EmailCodeProps) {
  return (
    <CodeForm
      {...code}
      className="parts"
      confirm={own ? emailText.confirm : emailText.save}
      other={{ label: "やめる", onSelect: onCancel }}
    >
      <div className="said">
        <p>{own ? codeText.sent(email) : emailText.sent(email)}</p>
      </div>
    </CodeForm>
  );
}
