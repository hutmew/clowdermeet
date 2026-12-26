import type { FormEvent } from "react";
import { passwordText } from "../../logic/messages";
import { SubmitButton } from "../parts/Button";
import { Landing } from "../parts/Landing";
import { Message } from "../parts/Message";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";
import { PasswordField } from "../parts/PasswordField";
import { Sentences } from "../parts/Sentences";

type Props = {
  /** Whose password it is. */
  name: string;
  email: string;
  password: string;
  onPassword: (password: string) => void;
  busy: boolean;
  /** `passwordText.tooShort`, or from `apiMessage`. */
  problem: string | null;
  onSet: () => void;
};

/** Where a password link leads. */
export function PasswordView({ name, email, password, onPassword, busy, problem, onSet }: Props) {
  function submit(event: FormEvent) {
    event.preventDefault();
    if (!busy) onSet();
  }
  return (
    <Outside>
      <Landing icon="settings" eyebrow="アカウント" title="パスワードの設定" text={`${name}さん（${email}）`}>
        <form className="fields" onSubmit={submit}>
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
          <SubmitButton busy={busy && "設定しています…"}>設定してログイン</SubmitButton>
        </form>
      </Landing>
    </Outside>
  );
}

/** For a link that was used, that another one has replaced, or that is too old. */
export function UsedLinkView() {
  const { title, text } = passwordText.linkUnusable;
  return <Message icon="link" title={title} text={<Sentences>{text}</Sentences>} role="alert" />;
}
