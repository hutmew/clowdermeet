import { useId, useRef, type FormEvent } from "react";
import type { AccountId, ManagedAccount } from "../../generated/protocol";
import { accountsText, settingsText } from "../../logic/messages";
import { useFocusOnMount } from "../hooks";
import { AccountButton, type AccountMenu } from "../parts/AccountButton";
import { Avatar } from "../parts/Avatar";
import { Button, IconButton, SubmitButton } from "../parts/Button";
import { Dialog } from "../parts/Dialog";
import { Field, refuseBlank } from "../parts/Field";
import { HomeLink } from "../parts/HomeLink";
import { LinkField } from "../parts/LinkField";
import { Menu, type MenuItem } from "../parts/Menu";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";
import { Question } from "../parts/Question";

/** Address and name of an account that is made or changed. */
export type AccountForm = {
  email: string;
  onEmail: (email: string) => void;
  name: string;
  onName: (name: string) => void;
  /** On its way. */
  busy: boolean;
  /** `accountsText.taken`, or from `apiMessage`. */
  problem: string | null;
  onSend: () => void;
};

const questions = {
  stop: { title: "アカウントを停止", confirm: "停止する", text: accountsText.stop },
  link: { title: "パスワード設定用リンクを発行", confirm: "発行する", text: accountsText.newLink },
};

/** What takes the login away from somebody, and is only done after a question. */
export type Loss = keyof typeof questions;

type Props = {
  account: AccountMenu;
  /** Nobody can stop their own account, or make a password link for it. */
  ownId: AccountId;
  create: AccountForm;
  /** The password link that was just made. Nobody can ask for it again. */
  link: { name: string; url: string; onCopy: () => void } | null;
  accounts: ManagedAccount[];
  /** What was done in the list and did not work. */
  problem: string | null;
  /** The account whose actions are open. */
  menu: AccountId | null;
  onMenu: (id: AccountId | null) => void;
  /** Asks first, by `question`, if there is a password to lose. */
  onPasswordLink: (account: ManagedAccount) => void;
  /** Opens `edit`. */
  onEdit: (account: ManagedAccount) => void;
  /** Asks first, by `question`. */
  onStop: (account: ManagedAccount) => void;
  onResume: (account: ManagedAccount) => void;
  /** The dialog for changing an account. */
  edit: (AccountForm & { onCancel: () => void }) | null;
  question: {
    about: Loss;
    name: string;
    busy: boolean;
    problem: string | null;
    onConfirm: () => void;
    onCancel: () => void;
  } | null;
};

/** Where an administrator makes accounts, and helps those who cannot get in. */
export function AccountsView(props: Props) {
  const { account, create, link, accounts, problem, edit, question } = props;
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <Outside beside={<AccountButton {...account} />}>
      <main className="archive">
        <div className="spread heading">
          <h1 ref={heading} tabIndex={-1}>
            アカウント管理
          </h1>
          <HomeLink />
        </div>
        <form className="fields" onSubmit={send(create)}>
          <h2>アカウントを作成</h2>
          <Fields {...create} />
          <SubmitButton busy={create.busy && "作成しています…"}>作成してリンクを発行</SubmitButton>
        </form>
        {link && (
          <div className="fields">
            <div className="extra">
              {/* Another link is a new field, which takes the focus again. */}
              <LinkField
                key={link.url}
                label={accountsText.passwordLinkOf(link.name)}
                url={link.url}
                onCopy={link.onCopy}
                autoFocus
              />
              <p className="helper">{accountsText.passwordLinkOnce}</p>
            </div>
          </div>
        )}
        <section className="files" aria-labelledby="accounts">
          <h2 id="accounts">アカウント</h2>
          {problem && <Notice problem>{problem}</Notice>}
          <ul>
            {accounts.map((managed) => (
              <Row key={managed.id} managed={managed} {...props} />
            ))}
          </ul>
        </section>
      </main>
      {edit && <EditDialog {...edit} />}
      {question && <AccountQuestion {...question} />}
    </Outside>
  );
}

const send =
  ({ busy, onSend }: AccountForm) =>
  (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!busy && !refuseBlank(event.currentTarget)) onSend();
  };

function Fields({ email, onEmail, name, onName, problem }: AccountForm) {
  const hint = useId();
  return (
    <>
      <Field
        label="メールアドレス"
        type="email"
        value={email}
        onChange={(e) => onEmail(e.target.value)}
        maxLength={254}
        required
      />
      <div className="extra">
        <Field label="名前" value={name} onChange={(e) => onName(e.target.value)} aria-describedby={hint} required />
        <p className="helper" id={hint}>
          {settingsText.nameIsSeen}
        </p>
      </div>
      {problem && <Notice problem>{problem}</Notice>}
    </>
  );
}

function EditDialog({ onCancel, ...form }: NonNullable<Props["edit"]>) {
  return (
    <Dialog title="アカウントを変更" onClose={onCancel}>
      <form className="parts" onSubmit={send(form)}>
        <Fields {...form} />
        <div className="flex">
          <Button type="submit" className="btn primary wide" aria-disabled={form.busy || undefined}>
            変更
          </Button>
          <Button className="btn wide" onClick={onCancel}>
            やめる
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function AccountQuestion({ about, name, ...question }: NonNullable<Props["question"]>) {
  const { text, ...words } = questions[about];
  return (
    <Question {...words} {...question}>
      <p>{text(name)}</p>
    </Question>
  );
}

type RowProps = { managed: ManagedAccount } & Pick<
  Props,
  "ownId" | "menu" | "onMenu" | "onPasswordLink" | "onEdit" | "onStop" | "onResume"
>;

function Row({ managed, ownId, menu, onMenu, ...on }: RowProps) {
  const { id, display_name: name, email, is_admin, has_password, disabled } = managed;
  const button = useRef<HTMLButtonElement>(null);
  const open = menu === id;
  const label = `${name}さんの操作`;
  const isOwn = id === ownId;
  const items: MenuItem[] = [];
  // Nobody could use a link to a stopped account, and one to the own account would end this login.
  if (!disabled && !isOwn) {
    items.push({ icon: "link", label: questions.link.title, onSelect: () => on.onPasswordLink(managed) });
  }
  items.push({ icon: "settings", label: "変更", onSelect: () => on.onEdit(managed) });
  if (disabled) items.push({ icon: "check", label: "再開する", onSelect: () => on.onResume(managed) });
  else if (!isOwn) items.push({ icon: "close", label: "停止する", onSelect: () => on.onStop(managed) });
  return (
    <li className="file">
      <Avatar name={name} />
      <div className="grow">
        <div className="row about">
          <span className="ellipsis title" title={name}>
            {name}
          </span>
          {is_admin && <span className="tag">管理者</span>}
          {!has_password && <span className="tag">パスワード未設定</span>}
          {disabled && <span className="tag">停止中</span>}
        </div>
        <small className="address">{email}</small>
      </div>
      <IconButton
        ref={button}
        icon="more"
        label={label}
        className="ico sm"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => onMenu(open ? null : id)}
      />
      {open && <Menu anchor={button} label={label} items={items} onClose={() => onMenu(null)} />}
    </li>
  );
}
