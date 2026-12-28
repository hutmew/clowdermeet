import type { FormEvent, ReactNode } from "react";
import { loginText, registerText } from "../../logic/messages";
import { linkWith, pages } from "../../logic/pages";
import { thisPage } from "../../logic/proof";
import { Button, SubmitButton } from "../parts/Button";
import { Dialog } from "../parts/Dialog";
import { Field, refuseBlank } from "../parts/Field";
import { Icon } from "../parts/Icon";
import { Landing } from "../parts/Landing";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";
import { PasswordField } from "../parts/PasswordField";

export type LoginFormProps = {
  email: string;
  onEmail: (email: string) => void;
  password: string;
  onPassword: (password: string) => void;
  /** The answer is on its way. */
  busy: boolean;
  /** Why it did not work, from `apiMessage`. */
  problem: string | null;
  /** Nobody can register on this server. Absent as long as it has not said so. */
  closed?: boolean;
  onLogin: () => void;
};

type FormProps = LoginFormProps & {
  className: string;
  /** The page below has to stay as it is. */
  inDialog?: boolean;
  children: ReactNode;
};

function LoginForm({ className, inDialog, children, ...form }: FormProps) {
  const way = { inDialog, email: form.email };
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!form.busy && !refuseBlank(event.currentTarget)) form.onLogin();
  }
  return (
    <form className={className} onSubmit={submit}>
      <Field
        label="メールアドレス"
        type="email"
        value={form.email}
        onChange={(e) => form.onEmail(e.target.value)}
        maxLength={254}
        autoComplete="username"
        required
      />
      <PasswordField
        label="パスワード"
        value={form.password}
        onChange={form.onPassword}
        autoComplete="current-password"
      />
      {form.problem && <Notice problem>{form.problem}</Notice>}
      <SubmitButton busy={form.busy && "確認しています…"}>ログイン</SubmitButton>
      <div className="extra">
        <Way to={pages.forgot} {...way}>
          {loginText.forgotten}
        </Way>
        {form.closed ? (
          <p className="helper">{loginText.closed}</p>
        ) : (
          <Way to={pages.register} {...way}>
            {registerText.title}
          </Way>
        )}
      </div>
      {children}
    </form>
  );
}

type WayProps = { to: string; email: string; inDialog?: boolean; children: ReactNode };

/**
 * For whoever cannot log in. From a page it takes along what they wanted and have typed. From a dialog it leads to a
 * new tab, which could only get that in its address.
 */
function Way({ to, email, inDialog, children }: WayProps) {
  const link = inDialog
    ? { href: to, target: "_blank", rel: "noopener noreferrer" }
    : linkWith(to, { next: thisPage(), email });
  return (
    <a className="btn add sm fit" {...link}>
      {inDialog && <Icon name="link" />}
      {children}
    </a>
  );
}

/** Stands at `/` and in place of every other page that needs a login, at the same address. */
export function LoginView(form: LoginFormProps) {
  return (
    <Outside
      beside={
        <a href={pages.link} className="row sm">
          <Icon name="link" />
          リンクで参加
        </a>
      }
    >
      <Landing icon="users" eyebrow="アカウント" title="ログイン">
        <LoginForm className="fields" {...form}>
          <div className="helper">
            <p>{loginText.notNeeded}</p>
          </div>
        </LoginForm>
      </Landing>
    </Outside>
  );
}

type DialogProps = {
  /** Whoever opens it from the call reads that the call goes on. */
  duringCall?: boolean;
  onClose: () => void;
} & (
  | { form: LoginFormProps; stranger?: undefined }
  /** Logged in, but this account is not invited to the meeting. */
  | { form?: undefined; stranger: { name: string; onOtherAccount: () => void } }
);

/** The same over the page before a call, and over the call. */
export function LoginDialog({ duringCall, onClose, form, stranger }: DialogProps) {
  const connected = duringCall && <p>{loginText.duringCall}</p>;
  if (stranger) {
    return (
      <Dialog
        // Each is a dialog of its own, so that the focus goes into the one that has come.
        key="stranger"
        title="ログイン"
        onClose={onClose}
        foot={
          <div className="flex">
            <Button className="btn wide" onClick={stranger.onOtherAccount}>
              別のアカウントでログイン
            </Button>
            <Button className="btn wide" onClick={onClose}>
              閉じる
            </Button>
          </div>
        }
      >
        <div className="said">
          <p>{loginText.notInvited(stranger.name)}</p>
          {connected}
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog key="form" title="ログイン" onClose={onClose}>
      <LoginForm className="parts" inDialog {...form}>
        {connected && <div className="helper">{connected}</div>}
      </LoginForm>
    </Dialog>
  );
}
