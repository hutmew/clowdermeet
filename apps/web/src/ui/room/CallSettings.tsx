import { useEffect, useRef } from "react";
import type { GuestEntry, RecordingAccess, RoomId } from "../../generated/protocol";
import { useMeeting } from "../meeting/useMeeting";
import { SettingsDialog } from "./SettingsDialog";

type Props = {
  roomId: RoomId;
  /** What the call says about these two. Somebody else may have changed them. */
  guestEntry: GuestEntry;
  access: RecordingAccess;
  onClose: () => void;
};

/** The settings of the meeting during its call. Loaded each time they are opened, and whenever the call has news. */
export function CallSettings({ roomId, guestEntry, access, onClose }: Props) {
  const state = useMeeting(roomId, { news: `${guestEntry} ${access}` });
  const isForbidden = state.kind === "forbidden";
  const latest = useRef(onClose);
  latest.current = onClose;
  // The mark for co-hosts is gone. The room says so too, a moment later.
  useEffect(() => {
    if (isForbidden) latest.current();
  }, [isForbidden]);

  return state.kind !== "forbidden" && <SettingsDialog content={state} onClose={onClose} />;
}
