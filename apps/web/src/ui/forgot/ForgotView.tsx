import type { FormEvent } from "react";
import { codeText, forgotText, passwordText } from "../../logic/messages";
import { useFormFocus } from "../hooks";
import { SubmitButton } from "../parts/Button";
import { EmailField, refuseBlank } from "../parts/Field";
import { Notice } from "../parts/Notice";
import { PasswordField } from "../parts/PasswordField";
import { NoWayView, ProofPage, type Visitor } from "../register/ProofView";

/** Why the first step did not work, and whether it is about the address. */
export type AddressProblem = { text: string; atEmail?: boolean };

type AddressProps = Visitor & {
  email: string;
  onEmail: (email: string) => void;
  busy: boolean;
  problem: AddressProblem | null;
  onSend: () => void;
};

/** The first step to a new password for whoever has forgotten theirs. */
export function ForgotView({ email, onEmail, busy, problem, onSend, ...visitor }: AddressProps) {
  const form = useFormFocus(problem);
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!busy && !refuseBlank(event.currentTarget)) onSend();
  }
  return (
    <ProofPage {...visitor} icon="settings" title={forgotText.title} text={forgotText.about}>
      <form ref={form} className="fields" onSubmit={submit} noValidate>
        <EmailField
          label="メールアドレス"
          value={email}
          onChange={(e) => onEmail(e.target.value)}
          aria-invalid={problem?.atEmail || undefined}
          required
        />
        {problem && <Notice problem>{problem.text}</Notice>}
        <SubmitButton busy={busy && codeText.sending}>{codeText.send}</SubmitButton>
      </form>
    </ProofPage>
  );
}

type PasswordProps = Visitor & {
  email: string;
  password: string;
  onPassword: (password: string) => void;
  busy: boolean;
  problem: string | null;
  onSet: () => void;
};

/** The last step. */
export function ForgotPasswordView({ email, password, onPassword, busy, problem, onSet, ...visitor }: PasswordProps) {
  const form = useFormFocus(problem);
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!busy && !refuseBlank(event.currentTarget)) onSet();
  }
  return (
    <ProofPage {...visitor} icon="settings" title={forgotText.passwordTitle} text={email}>
      <form ref={form} className="fields" onSubmit={submit} noValidate>
        {/* Tells a password manager whose password this is. */}
        <input type="text" autoComplete="username" value={email} readOnly hidden />
        <PasswordField
          label="新しいパスワード"
          value={password}
          onChange={onPassword}
          autoComplete="new-password"
          hints={[passwordText.hint, passwordText.endsOthers]}
        />
        {problem && <Notice problem>{problem}</Notice>}
        <SubmitButton busy={busy && passwordText.setting}>{passwordText.set}</SubmitButton>
      </form>
    </ProofPage>
  );
}

/** On a server that sends no mail. */
export function ForgotNoMailView({ contact, ...visitor }: Visitor & { contact: string | null }) {
  return <NoWayView {...visitor} icon="settings" {...forgotText.noMail} contact={contact} />;
}
