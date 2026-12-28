import type { FormEvent } from "react";
import { codeText, passwordText, registerText, settingsText } from "../../logic/messages";
import { useFormFocus } from "../hooks";
import { SubmitButton } from "../parts/Button";
import { EmailField, Field, refuseBlank } from "../parts/Field";
import { Message } from "../parts/Message";
import { Notice } from "../parts/Notice";
import { PasswordField } from "../parts/PasswordField";
import { Sentences } from "../parts/Sentences";
import { NoWayView, ProofPage, type Visitor } from "./ProofView";

/** Why the first step did not work, and which field it is about. */
export type AddressProblem = { text: string; at?: "email" | "link" };
/** The same for the last one. */
export type NameProblem = { text: string; atPassword?: boolean };

type AddressProps = Visitor & {
  email: string;
  onEmail: (email: string) => void;
  /** The field for a link, only where one is needed and none has come along. */
  link: {
    value: string;
    onChange: (link: string) => void;
    /** It may also stay empty: another address could do without a link. */
    optional: boolean;
  } | null;
  /** Whether this server sends mail. Without it there is no code. */
  mail: boolean;
  busy: boolean;
  problem: AddressProblem | null;
  onSend: () => void;
};

/** The first step of making an account. */
export function RegisterView(props: AddressProps) {
  const { email, onEmail, link, mail, busy, problem, onSend, ...visitor } = props;
  const form = useFormFocus(problem);
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!busy && !refuseBlank(event.currentTarget)) onSend();
  }
  return (
    <ProofPage {...visitor} icon="users" title={registerText.title} text={registerText.about}>
      <form ref={form} className="fields" onSubmit={submit} noValidate>
        {link && (
          <Field
            label={registerText.link}
            hint={registerText.linkHint}
            value={link.value}
            onChange={(e) => link.onChange(e.target.value)}
            maxLength={500}
            autoCapitalize="none"
            spellCheck={false}
            aria-invalid={problem?.at === "link" || undefined}
            required={!link.optional}
          />
        )}
        <EmailField
          label="メールアドレス"
          hint={mail ? registerText.emailHint : registerText.emailHintNoMail}
          value={email}
          onChange={(e) => onEmail(e.target.value)}
          aria-invalid={problem?.at === "email" || undefined}
          required
        />
        {problem && <Notice problem>{problem.text}</Notice>}
        <SubmitButton busy={busy && (mail ? codeText.sending : codeText.checking)}>
          {mail ? codeText.send : codeText.next}
        </SubmitButton>
      </form>
    </ProofPage>
  );
}

type NameProps = Visitor & {
  email: string;
  name: string;
  onName: (name: string) => void;
  password: string;
  onPassword: (password: string) => void;
  busy: boolean;
  problem: NameProblem | null;
  onFinish: () => void;
};

/** The last step. */
export function RegisterNameView(props: NameProps) {
  const { email, name, onName, password, onPassword, busy, problem, onFinish, ...visitor } = props;
  const form = useFormFocus(problem);
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!busy && !refuseBlank(event.currentTarget)) onFinish();
  }
  return (
    <ProofPage {...visitor} icon="users" title={registerText.nameTitle} text={email}>
      <form ref={form} className="fields" onSubmit={submit} noValidate>
        {/* Tells a password manager whose password this is. */}
        <input type="text" autoComplete="username" value={email} readOnly hidden />
        <Field
          label="名前"
          hint={settingsText.nameIsSeen}
          value={name}
          onChange={(e) => onName(e.target.value)}
          autoComplete="nickname"
          required
        />
        <PasswordField
          label="パスワード"
          value={password}
          onChange={onPassword}
          autoComplete="new-password"
          hints={[passwordText.hint]}
          invalid={problem?.atPassword}
        />
        {problem && <Notice problem>{problem.text}</Notice>}
        <SubmitButton busy={busy && registerText.finishing}>{registerText.finish}</SubmitButton>
      </form>
    </ProofPage>
  );
}

/** On a server that takes nobody. */
export function RegisterClosedView({ contact, ...visitor }: Visitor & { contact: string | null }) {
  return <NoWayView {...visitor} icon="users" {...registerText.closed} contact={contact} />;
}

/** For the link in the address, if it is too old, used up or taken back. */
export function RegisterLinkUnusableView() {
  const { title, text } = registerText.linkUnusable;
  return <Message icon="link" title={title} text={<Sentences>{text}</Sentences>} role="alert" />;
}
