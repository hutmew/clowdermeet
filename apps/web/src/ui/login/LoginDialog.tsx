import { useEffect, useRef, useState } from "react";
import { currentAccount, onLoginElsewhere } from "../../account";
import type { Account } from "../../generated/protocol";
import { useLoginForm } from "./LoginForm";
import { LoginDialog as LoginDialogView } from "./LoginView";

type Props = {
  duringCall?: boolean;
  /** Name of the account that is logged in already and has no place in this meeting. Null if nobody is logged in. */
  stranger: string | null;
  /** The dialog stays until whoever shows it takes it away. */
  onLoggedIn: (account: Account) => void;
  onClose: () => void;
};

/** Logging in before a call or during one, without leaving the page. */
export function LoginDialog({ duringCall, stranger, onLoggedIn, onClose }: Props) {
  /** The one that somebody does not want to be. */
  const [notAs, setNotAs] = useState<string | null>(null);
  const form = useLoginForm((account) => {
    setNotAs(null);
    onLoggedIn(account);
  });
  const latest = useRef(onLoggedIn);
  latest.current = onLoggedIn;
  useEffect(() => {
    // The dialog leads to other tabs, for registering and for a forgotten password. Whoever has a login there needs none
    // here. During a call `useCallLogin` hears of it.
    if (duringCall) return;
    return onLoginElsewhere(async () => {
      const account = await currentAccount().catch(() => null);
      if (account) latest.current(account);
    });
  }, [duringCall]);
  const shared = { duringCall, onClose };
  if (stranger !== null && stranger !== notAs) {
    return <LoginDialogView {...shared} stranger={{ name: stranger, onOtherAccount: () => setNotAs(stranger) }} />;
  }
  return <LoginDialogView {...shared} form={form} />;
}
