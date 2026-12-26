import { Fragment, useEffect, useState, type ReactNode } from "react";
import { currentAccount, logOut, onLoginElsewhere } from "../../account";
import { toApiFailure, type ApiFailure } from "../../api";
import type { Account, AccountId } from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";
import type { AccountMenu } from "../parts/AccountButton";
import { PageState } from "../parts/PageState";
import { useSay } from "../parts/Toast";
import { useLoaded } from "../useLoaded";
import { LoginForm } from "./LoginForm";
import { OtherAccountView } from "./OtherAccountView";

/** What a page knows about whoever is logged in. */
export type Login = {
  account: Account;
  /** For the button in the bar. */
  menu: AccountMenu;
  /** The account is no longer as it was, for instance has another name. */
  onChange: (account: Account) => void;
  /** Shows the login form in place of the page, for another account or because this login has ended. */
  onLogInAgain: () => void;
  /** Like `toApiFailure`. If the login has ended, the login form comes in place of the page. */
  toFailure: (error: unknown) => ApiFailure;
};

type Props = {
  /** The account of the app that has opened this page. */
  expected?: AccountId;
  children: (login: Login) => ReactNode;
};

/** Stands around every page that needs a login, and shows the login form at the same address until there is one. */
export function LoginGate({ expected, children }: Props) {
  const say = useSay();
  const { state, refresh, change } = useLoaded(currentAccount);
  const [menuOpen, setMenuOpen] = useState(false);
  const [anyway, setAnyway] = useState(false);
  useEffect(() => onLoginElsewhere(() => void refresh()), [refresh]);

  if (state.kind !== "loaded") return <PageState {...state} />;
  const account = state.value;
  const onChange = (next: Account) => change(() => next);
  if (!account) return <LoginForm onLoggedIn={onChange} />;

  const onLogInAgain = () => change(() => null);
  if (expected && expected !== account.id && !anyway) {
    return (
      <OtherAccountView
        name={account.display_name}
        onOtherAccount={onLogInAgain}
        onShowAnyway={() => {
          // Not asked again after a reload.
          window.history.replaceState({ ...window.history.state, account: undefined }, "");
          setAnyway(true);
        }}
      />
    );
  }

  async function leave() {
    try {
      await logOut();
      onLogInAgain();
    } catch (error) {
      say(apiMessage(toApiFailure(error)));
    }
  }

  const login: Login = {
    account,
    menu: {
      name: account.display_name,
      isAdmin: account.is_admin,
      open: menuOpen,
      onOpen: setMenuOpen,
      onLogout: () => void leave(),
    },
    onChange,
    onLogInAgain,
    toFailure: (error) => {
      const failure = toApiFailure(error);
      if (failure.kind === "api" && failure.code === "login_required") onLogInAgain();
      return failure;
    },
  };
  // Another account begins with a new page.
  return <Fragment key={account.id}>{children(login)}</Fragment>;
}
