import { useEffect, useRef, useState } from "react";
import { onLoginElsewhere } from "../../account";
import { rejoinRoom, toApiFailure } from "../../api";
import type { JoinResponse } from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";

/** Logging in without leaving the call, here or in another tab. */
export function useCallLogin(join: JoinResponse, tell: (problem: string | null) => void) {
  const [loggedInAs, setLoggedInAs] = useState(join.logged_in_as);
  /** `stranger` is logged in and not invited. */
  const [dialog, setDialog] = useState<{ stranger: string | null } | null>(null);

  /**
   * Tells the server that this participant has the login of this browser now. The call goes on as it is, so nobody needs
   * the new way into the media room. Whoever gets another role hears of it through the room, like everybody there.
   */
  async function identify() {
    const { role, logged_in_as } = await rejoinRoom(join.room_id, join.session_token);
    setLoggedInAs(logged_in_as);
    return role === "guest" ? { stranger: logged_in_as } : null;
  }

  // Also for whoever is no guest: their login may have ended with the change, and the room does not say so yet.
  const followOthers = useRef(() => {});
  followOthers.current = () => {
    identify().then(
      (next) => setDialog((open) => open && next),
      // Whoever is still a guest can press ログイン.
      () => {},
    );
  };
  useEffect(() => onLoginElsewhere(() => followOthers.current()), []);

  /** Whoever is logged in already needs no form. */
  async function show() {
    tell(null);
    try {
      setDialog(await identify());
    } catch (e) {
      setDialog(null);
      tell(apiMessage(toApiFailure(e)));
    }
  }

  return { loggedInAs, dialog, open: () => void show(), onLoggedIn: () => void show(), close: () => setDialog(null) };
}
