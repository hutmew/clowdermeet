import { useEffect, useState, type ReactNode } from "react";
import { readAppLogin } from "./logic/appLogin";
import { pages } from "./logic/pages";
import { readProof } from "./logic/proof";
import { AccountsPage } from "./ui/accounts/AccountsPage";
import { AppLoginPage } from "./ui/appLogin/AppLoginPage";
import { AppLoginView } from "./ui/appLogin/AppLoginView";
import { CreatePage } from "./ui/create/CreatePage";
import { ForgotPage } from "./ui/forgot/ForgotPage";
import { HomePage } from "./ui/home/HomePage";
import { JoinPage } from "./ui/JoinPage";
import { LinkPage } from "./ui/link/LinkPage";
import { LoginGate, type Login } from "./ui/login/LoginGate";
import { MeetingPage } from "./ui/meeting/MeetingPage";
import { RecordingsPage } from "./ui/meeting/RecordingsPage";
import { TranscriptPage } from "./ui/meeting/TranscriptPage";
import { MissingView } from "./ui/missing/MissingView";
import { ToastProvider } from "./ui/parts/Toast";
import { PasswordPage } from "./ui/password/PasswordPage";
import { RegisterPage } from "./ui/register/RegisterPage";
import { ServerPage } from "./ui/services/ServerPage";
import { SettingsPage } from "./ui/settings/SettingsPage";

/** Where an invite was, once it is taken out of the address. */
const join = "/join";

/** What was in the address and is for this tab only. The pages for registering and for a new password keep more. */
type Kept = {
  invite?: string;
  /** Of a password link. */
  token?: string;
  /** Of a link for registering. */
  link?: string;
  /** The meeting on this page has just been made. */
  created?: true;
};

/**
 * Takes out of the address what is not for others. Whoever sees an invite, or the secret of a link for a password or
 * for registering, can use it, and the address bar is in every shared screen. The browser keeps the history state for
 * this tab, also when it is reloaded.
 */
function takeFromAddress(): Kept {
  const { pathname, hash } = window.location;
  const keep = (kept: Kept, address = pathname) => window.history.replaceState(kept, "", address);
  const invite = /^\/join\/([^/]+)\/?$/.exec(pathname)?.[1];
  if (invite) keep({ invite: decode(invite) }, join);
  else if (pathname === pages.password && hash) keep({ token: hash.slice(1) });
  else if (pathname === pages.register && hash) keep({ link: hash.slice(1) });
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
    // Somebody has opened another link of the same page here, such as a second password link, or goes back to a page
    // before `goTo`. The browser alone would only change the address.
    const openAnew = () => window.location.reload();
    const { pathname } = window.location;
    const goBack = () => {
      // The end of a call has steps of its own, see Ended.tsx.
      if (pathname !== join || window.location.pathname !== join) openAnew();
    };
    window.addEventListener("hashchange", openAnew);
    window.addEventListener("popstate", goBack);
    return () => {
      window.removeEventListener("hashchange", openAnew);
      window.removeEventListener("popstate", goBack);
    };
  }, []);
  return <ToastProvider>{page(kept)}</ToastProvider>;
}

/** The server knows the same addresses, see crates/server/src/web.rs. */
function page(kept: Kept): ReactNode {
  const { invite, token, created } = kept;
  const { pathname, search, hash } = window.location;
  const withLogin = (show: (login: Login) => ReactNode) => <LoginGate>{show}</LoginGate>;

  switch (pathname) {
    case pages.home:
      return search === "?link" ? <LinkPage /> : withLogin((login) => <HomePage login={login} />);
    case pages.create:
      return withLogin((login) => <CreatePage login={login} />);
    case pages.settings:
      return withLogin((login) => <SettingsPage login={login} />);
    case pages.accounts:
      return withLogin((login) => <AccountsPage login={login} />);
    case pages.server:
      return withLogin((login) => <ServerPage login={login} />);
    case pages.password:
      return <PasswordPage token={token ?? null} />;
    case pages.register:
      return <RegisterPage start={readProof(kept)} />;
    case pages.forgot:
      return <ForgotPage start={readProof(kept)} />;
    case pages.appLogin: {
      const request = readAppLogin(hash);
      if (!request) return <AppLoginView kind="broken" />;
      return withLogin((login) => <AppLoginPage login={login} request={request} />);
    }
    case join:
      return invite ? <JoinPage invite={invite} /> : <MissingView />;
  }

  const [, id, recordings, recording] = /^\/meetings\/([^/]+)(\/recordings(?:\/([^/]+))?)?$/.exec(pathname) ?? [];
  if (!id) return <MissingView />;
  const room = decode(id);
  if (recording) {
    return withLogin((login) => <TranscriptPage login={login} room={room} recording={decode(recording)} />);
  }
  if (recordings) return withLogin((login) => <RecordingsPage login={login} room={room} />);
  return withLogin((login) => <MeetingPage login={login} room={room} created={created === true} />);
}
