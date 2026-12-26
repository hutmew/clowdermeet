import { useEffect, useState, type ReactNode } from "react";
import type { AccountId } from "./generated/protocol";
import { readAppLogin } from "./logic/appLogin";
import { pages } from "./logic/pages";
import { AccountsPage } from "./ui/accounts/AccountsPage";
import { AppLoginPage } from "./ui/appLogin/AppLoginPage";
import { AppLoginView } from "./ui/appLogin/AppLoginView";
import { CreatePage } from "./ui/create/CreatePage";
import { HomePage } from "./ui/home/HomePage";
import { JoinPage } from "./ui/JoinPage";
import { LinkPage } from "./ui/link/LinkPage";
import { LoginGate, type Login } from "./ui/login/LoginGate";
import { MeetingPage } from "./ui/meeting/MeetingPage";
import { RecordingsPage } from "./ui/meeting/RecordingsPage";
import { MissingView } from "./ui/missing/MissingView";
import { ToastProvider } from "./ui/parts/Toast";
import { PasswordPage } from "./ui/password/PasswordPage";
import { SettingsPage } from "./ui/settings/SettingsPage";

/** What was in the address and is for this tab only. */
type Kept = {
  invite?: string;
  /** Of a password link. */
  token?: string;
  /** Of the desktop app that has opened this page. */
  account?: AccountId;
  /** The meeting on this page has just been made. */
  created?: true;
};

/**
 * Takes out of the address what is not for others. Whoever sees an invite or the token of a password link can use it,
 * and the address bar is in every shared screen. The browser keeps the history state for this tab, also when it is
 * reloaded.
 */
function takeFromAddress(): Kept {
  const { pathname, hash } = window.location;
  const keep = (kept: Kept, address = pathname) => window.history.replaceState(kept, "", address);
  const invite = /^\/join\/([^/]+)\/?$/.exec(pathname)?.[1];
  const account = /^#account=(.+)$/.exec(hash)?.[1];
  if (invite) keep({ invite: decode(invite) }, "/join");
  else if (pathname === pages.password && hash) keep({ token: hash.slice(1) });
  else if (account) keep({ account: decode(account) });
  else if (hash === "#created") keep({ created: true });
  return (window.history.state ?? {}) as Kept;
}

/** A link damaged on the way must end in "this link does not work", not in a blank page. */
function decode(part: string): string {
  try {
    return decodeURIComponent(part);
  } catch {
    return part;
  }
}

export function App() {
  const [kept] = useState(takeFromAddress);
  useEffect(() => {
    // Somebody has opened another link of the same page here, such as a second password link. The browser alone would
    // go on with the page that is there.
    const openAnew = () => window.location.reload();
    window.addEventListener("hashchange", openAnew);
    return () => window.removeEventListener("hashchange", openAnew);
  }, []);
  return <ToastProvider>{page(kept)}</ToastProvider>;
}

/** The server knows the same addresses, see crates/server/src/web.rs. */
function page({ invite, token, account, created }: Kept): ReactNode {
  const { pathname, search, hash } = window.location;
  const withLogin = (show: (login: Login) => ReactNode) => <LoginGate expected={account}>{show}</LoginGate>;

  switch (pathname) {
    case pages.home:
      return search === "?link" ? <LinkPage /> : withLogin((login) => <HomePage login={login} />);
    case pages.create:
      return withLogin((login) => <CreatePage login={login} />);
    case pages.settings:
      return withLogin((login) => <SettingsPage login={login} />);
    case pages.accounts:
      return withLogin((login) => <AccountsPage login={login} />);
    case pages.password:
      return <PasswordPage token={token ?? null} />;
    case pages.appLogin: {
      const request = readAppLogin(hash);
      if (!request) return <AppLoginView kind="broken" />;
      return withLogin((login) => <AppLoginPage login={login} request={request} />);
    }
    case "/join":
      return invite ? <JoinPage invite={invite} /> : <MissingView />;
  }

  const [, id, recordings] = /^\/meetings\/([^/]+)(\/recordings)?$/.exec(pathname) ?? [];
  if (!id) return <MissingView />;
  const room = decode(id);
  if (recordings) return withLogin((login) => <RecordingsPage login={login} room={room} />);
  return withLogin((login) => <MeetingPage login={login} room={room} created={created === true} />);
}
