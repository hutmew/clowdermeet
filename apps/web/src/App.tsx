import { useState } from "react";
import { CreateRoomPage } from "./ui/CreateRoomPage";
import { JoinPage } from "./ui/JoinPage";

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
  if (window.location.pathname === "/") return <CreateRoomPage />;
  if (invite) return <JoinPage invite={invite} />;
  return (
    <main className="page">
      <h1>招待が含まれていません</h1>
      <p>このアドレスには招待が含まれていません。ミーティングに参加するには、受け取った招待リンクを使ってください。</p>
      <p>
        <a href="/">ミーティングを作成する</a>
      </p>
    </main>
  );
}
