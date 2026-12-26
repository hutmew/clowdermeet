import { useEffect } from "react";
import type { RoomId } from "../../generated/protocol";
import type { Login } from "../login/LoginGate";
import { PageState } from "../parts/PageState";
import { MeetingView } from "./MeetingView";
import { useMeeting } from "./useMeeting";

type Props = {
  login: Login;
  room: RoomId;
  /** It has just been made on this page. */
  created: boolean;
};

/** The settings of a meeting on a page of their own, for the host and the co-hosts. */
export function MeetingPage({ login, room, created }: Props) {
  const state = useMeeting(room, { toFailure: login.toFailure });
  const isSaid = created && state.kind === "settings";
  useEffect(() => {
    // Not said again after a reload.
    if (isSaid) window.history.replaceState({ ...window.history.state, created: undefined }, "");
  }, [isSaid]);
  if (state.kind !== "settings") return <PageState {...state} />;
  return <MeetingView {...state} account={login.menu} created={created} />;
}
