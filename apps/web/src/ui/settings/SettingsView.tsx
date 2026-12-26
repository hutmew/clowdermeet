import { useId, useRef, type FormEvent } from "react";
import type { LoginEntry, LoginId } from "../../generated/protocol";
import { passwordText, settingsText } from "../../logic/messages";
import { dateAndTime } from "../../logic/when";
import { useFocusOnMount, useLostRow } from "../hooks";
import { AccountButton, type AccountMenu } from "../parts/AccountButton";
import { Button, PassingButton } from "../parts/Button";
import { Field, refuseBlank } from "../parts/Field";
import { HomeLink } from "../parts/HomeLink";
import { Icon } from "../parts/Icon";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";
import { PasswordField } from "../parts/PasswordField";
import { Question } from "../parts/Question";

type Props = {
  account: AccountMenu;
  name: {
    /** What stands in the field. */
    value: string;
    onChange: (name: string) => void;
    saving: boolean;
    /** `settingsText.nameTaken`, or from `apiMessage`. */
    problem: string | null;
    onSave: () => void;
  };
  email: string;
  password: {
    current: string;
    onCurrent: (password: string) => void;
    next: string;
    onNext: (password: string) => void;
    saving: boolean;
    /** `passwordText.wrongCurrent` or `tooShort`, or from `apiMessage`. */
    problem: string | null;
    /** It was changed on this page. Stays there, because it also says that the others are logged out. */
    changed: boolean;
    onSave: () => void;
  };
  logins: {
    /** The present one among them. */
    list: LoginEntry[];
    problem: string | null;
    onEnd: (id: LoginId) => void;
    /** Asks first, by `question`. */
    onEndOthers: () => void;
    question: { busy: boolean; problem: string | null; onConfirm: () => void; onCancel: () => void } | null;
  };
};

/** What somebody can change about their own account. */
export function SettingsView({ account, name, email, password, logins }: Props) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <Outside beside={<AccountButton {...account} />}>
      <main className="archive">
        <div className="spread heading">
          <h1 ref={heading} tabIndex={-1}>
            設定
          </h1>
          <HomeLink />
        </div>
        <Profile {...name} email={email} />
        <Password {...password} email={email} />
        <Logins {...logins} />
      </main>
      {logins.question && (
        <Question title="ほかの端末をすべてログアウト" confirm="ログアウトさせる" {...logins.question}>
          <p>{settingsText.endOthers}</p>
        </Question>
      )}
    </Outside>
  );
}

/** Sends a form that is ready and not already on its way. */
const send = (saving: boolean, onSave: () => void) => (event: FormEvent<HTMLFormElement>) => {
  event.preventDefault();
  if (!saving && !refuseBlank(event.currentTarget)) onSave();
};

function Profile({ value, onChange, saving, problem, onSave, email }: Props["name"] & { email: string }) {
  const hint = useId();
  return (
    <div className="fields">
      <form className="extra" onSubmit={send(saving, onSave)}>
        <Field
          label="名前"
          value={value}
          onChange={(e) => onChange(e.target.value)}
          autoComplete="nickname"
          aria-describedby={hint}
          required
        />
        <p className="helper" id={hint}>
          {settingsText.nameIsSeen}
        </p>
        {problem && <Notice problem>{problem}</Notice>}
        <Button type="submit" className="btn fit" aria-disabled={saving || undefined}>
          保存する
        </Button>
      </form>
      <div className="extra">
        <span className="heading-line">メールアドレス</span>
        <span className="address">{email}</span>
        <p className="helper">{settingsText.changingEmail}</p>
      </div>
    </div>
  );
}

function Password({ email, ...password }: Props["password"] & { email: string }) {
  const { current, onCurrent, next, onNext, saving, problem, changed, onSave } = password;
  return (
    <form className="fields" onSubmit={send(saving, onSave)}>
      <h2>パスワードを変更</h2>
      {/* Tells a password manager whose password this is. */}
      <input type="text" autoComplete="username" value={email} readOnly hidden />
      {changed && <Notice>{passwordText.changed}</Notice>}
      <PasswordField
        label="現在のパスワード"
        value={current}
        onChange={onCurrent}
        autoComplete="current-password"
      />
      <PasswordField
        label="新しいパスワード"
        value={next}
        onChange={onNext}
        autoComplete="new-password"
        hints={[passwordText.hint, passwordText.endsOthers]}
      />
      {problem && <Notice problem>{problem}</Notice>}
      <Button type="submit" className="btn fit" aria-disabled={saving || undefined}>
        パスワードを変更する
      </Button>
    </form>
  );
}

function Logins({ list, problem, onEnd, onEndOthers }: Props["logins"]) {
  const title = useRef<HTMLHeadingElement>(null);
  const goOn = () => title.current?.focus();
  return (
    <section className="files" aria-labelledby="logins">
      <h2 ref={title} tabIndex={-1} id="logins">
        ログイン中の端末
      </h2>
      {problem && <Notice problem>{problem}</Notice>}
      <ul>
        {list.map((login) => (
          <LoginRow key={login.id} login={login} onEnd={onEnd} onLostFocus={goOn} />
        ))}
      </ul>
      {list.some(({ current }) => !current) && (
        <PassingButton className="btn wide" onClick={onEndOthers} onLostFocus={goOn}>
          ほかの端末をすべてログアウト
        </PassingButton>
      )}
    </section>
  );
}

type LoginRowProps = { login: LoginEntry; onEnd: (id: LoginId) => void; onLostFocus: () => void };

function LoginRow({ login, onEnd, onLostFocus }: LoginRowProps) {
  const { id, kind, label, created_at, last_used_at, current } = login;
  const row = useRef<HTMLLIElement>(null);
  useLostRow(row, onLostFocus);
  return (
    <li ref={row} className="file">
      <div className="type">
        <Icon name={kind === "app" ? "stage" : "grid"} />
      </div>
      <div className="grow">
        <div className="ellipsis title">{label}</div>
        <small>{settingsText.loginDates(dateAndTime(last_used_at), dateAndTime(created_at))}</small>
      </div>
      {current ? (
        <span className="tag">この端末</span>
      ) : (
        <div className="row actions">
          <Button className="btn sm" aria-label={`${label}をログアウトさせる`} onClick={() => onEnd(id)}>
            ログアウトさせる
          </Button>
        </div>
      )}
    </li>
  );
}
