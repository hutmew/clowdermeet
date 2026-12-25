import { useState } from "react";
import { CreatePage } from "./ui/create/CreatePage";
import { JoinPage } from "./ui/JoinPage";
import { LinkPage } from "./ui/link/LinkPage";
import { MissingView } from "./ui/missing/MissingView";
import { ToastProvider } from "./ui/parts/Toast";

/**
 * Takes the invite out of the address. Whoever sees it can take its role, and the address bar is in
 * every shared screen. The browser keeps the history state for this tab, also when it is reloaded.
 */
function takeInvite(): string | null {
  const invite = /^\/join\/([^/]+)\/?$/.exec(window.location.pathname)?.[1];
  if (invite) window.history.replaceState({ invite: decode(invite) }, "", "/join");
  return (window.history.state as { invite?: string } | null)?.invite ?? null;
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
  const [invite] = useState(takeInvite);
  return <ToastProvider>{page(invite)}</ToastProvider>;
}

function page(invite: string | null) {
  const { pathname, search } = window.location;
  if (pathname === "/") return search === "?link" ? <LinkPage /> : <CreatePage />;
  if (invite) return <JoinPage invite={invite} />;
  return <MissingView />;
}
