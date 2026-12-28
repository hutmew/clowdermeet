import { useRef, type ComponentProps } from "react";
import type { AccountId, ManagedAccount } from "../../generated/protocol";
import { accountsText, registeringText } from "../../logic/messages";
import { useFocusOnMount } from "../hooks";
import { AccountButton, type AccountMenu } from "../parts/AccountButton";
import { Avatar } from "../parts/Avatar";
import { IconButton } from "../parts/Button";
import { HomeLink } from "../parts/HomeLink";
import { Menu, type MenuItem } from "../parts/Menu";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";
import { Question } from "../parts/Question";
import { LinksCard } from "./LinksCard";
import { RegisteringCard } from "./RegisteringCard";

/** What is asked before it is done to somebody. */
export type Step = "make-admin" | "remove-admin" | "stop";

export type AccountsQuestion = {
  /** On its way. */
  busy: boolean;
  problem: string | null;
  onConfirm: () => void;
  onCancel: () => void;
} & (
  | { step: Step; about: ManagedAccount; password: ComponentProps<typeof Question>["password"] }
  /** Whether everybody may register. */
  | { step: "anybody" }
);

type Props = {
  account: AccountMenu;
  /** Nobody can stop their own account, or take the role of an administrator from themselves. */
  ownId: AccountId;
  registering: ComponentProps<typeof RegisteringCard>;
  links: ComponentProps<typeof LinksCard>;
  accounts: ManagedAccount[];
  /** What was done in the list and did not work. */
  problem: string | null;
  /** The account whose actions are open. */
  menu: AccountId | null;
  onMenu: (id: AccountId | null) => void;
  /** Asks first, by `question`. */
  onStep: (step: Step, account: ManagedAccount) => void;
  onResume: (account: ManagedAccount) => void;
  question: AccountsQuestion | null;
};

/** Where administrators say who may register, and see who has. */
export function AccountsView(props: Props) {
  const { account, registering, links, accounts, problem, question } = props;
  const heading = useFocusOnMount<HTMLHeadingElement>();
  const { mail } = registering;
  return (
    <Outside beside={<AccountButton {...account} />}>
      <main className="archive">
        <div className="spread heading">
          <h1 ref={heading} tabIndex={-1}>
            アカウント管理
          </h1>
          <HomeLink />
        </div>
        <RegisteringCard {...registering} />
        <LinksCard {...links} />
        <section className="files" aria-labelledby="accounts">
          <h2 id="accounts">アカウント</h2>
          {problem && <Notice problem>{problem}</Notice>}
          <ul>
            {accounts.map((managed) => (
              <Row key={managed.id} managed={managed} {...props} />
            ))}
          </ul>
          <div className="helper">
            <p>{accountsText.own}</p>
            {mail && accounts.some(({ email_proven }) => !email_proven) && <p>{accountsText.unprovenHint}</p>}
            {!mail && <p>{accountsText.noMail}</p>}
          </div>
        </section>
      </main>
      {question && <AccountsDialog {...question} />}
    </Outside>
  );
}

function AccountsDialog(question: AccountsQuestion) {
  if (question.step === "anybody") {
    return (
      <Question title={registeringText.title} confirm={registeringText.anybodyConfirm} {...question}>
        <p>{registeringText.anybody}</p>
      </Question>
    );
  }
  const { step, about, password, ...rest } = question;
  const { display_name: name, email, is_admin } = about;
  switch (step) {
    // The only one that takes the present password of whoever does it.
    case "make-admin":
      return (
        <Question title={accountsText.makeAdmin} confirm={accountsText.makeAdmin} password={password} {...rest}>
          <p>{accountsText.makeAdminQuestion(name, email)}</p>
        </Question>
      );
    case "remove-admin":
      return (
        <Question title={accountsText.removeAdmin} confirm={accountsText.removeAdminConfirm} {...rest}>
          <p>{accountsText.removeAdminQuestion(name, email)}</p>
        </Question>
      );
    case "stop":
      return (
        <Question title="アカウントを停止" confirm="停止する" {...rest}>
          <p>{(is_admin ? accountsText.stopAdmin : accountsText.stop)(name, email)}</p>
        </Question>
      );
  }
}

type RowProps = { managed: ManagedAccount } & Pick<Props, "ownId" | "menu" | "onMenu" | "onStep" | "onResume">;

function Row({ managed, ownId, menu, onMenu, onStep, onResume }: RowProps) {
  const { id, display_name: name, email, email_proven, is_admin, has_password, disabled } = managed;
  const button = useRef<HTMLButtonElement>(null);
  const open = menu === id;
  // Two people can have the same name, so the address is in it too.
  const label = accountsText.actions(name, email);
  const items: MenuItem[] = [
    is_admin
      ? { icon: "users", label: accountsText.removeAdmin, onSelect: () => onStep("remove-admin", managed) }
      : { icon: "users", label: accountsText.makeAdmin, onSelect: () => onStep("make-admin", managed) },
    disabled
      ? { icon: "check", label: "再開する", onSelect: () => onResume(managed) }
      : { icon: "close", label: "停止する", onSelect: () => onStep("stop", managed) },
  ];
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
          {!email_proven && <span className="tag">{accountsText.unproven}</span>}
          {disabled && <span className="tag">停止中</span>}
        </div>
        <small className="address">{email}</small>
      </div>
      {id !== ownId && (
        <IconButton
          ref={button}
          icon="more"
          label={label}
          className="ico sm"
          aria-haspopup="menu"
          aria-expanded={open}
          onClick={() => onMenu(open ? null : id)}
        />
      )}
      {open && <Menu anchor={button} label={label} items={items} onClose={() => onMenu(null)} />}
    </li>
  );
}
